//! The state-machine tests against a fake fleet — the 992 move,
//! engine edition: the families live in FILES beside the code they
//! guard, and the module path does not change (`crate::engine::tests`
//! is exactly the mod that used to sit inline at the bottom of
//! engine.rs — product spine above the seam is untouched).

use super::*;
use crate::store::Store;
use crate::workflow::{Join, SourceRef, VerifyStep, Workflow};
use remote_agents_shared::AutonomousTask;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// Fleet double: tasks in a mutex map, dispatch/exec counters, scripted verify.
#[derive(Default)]
struct FakeFleet {
    tasks: Mutex<BTreeMap<(String, String), AutonomousTask>>,
    dispatched: Mutex<Vec<(String, String)>>, // (agent, prompt)
    execs: Mutex<Vec<(String, String)>>,      // (agent, command)
    /// Each exec call pops its result; empty → exit 0.
    exec_results: Mutex<VecDeque<i32>>,
    cancelled: Mutex<Vec<(String, String)>>, // (agent, task_id)
    /// The exec NEVER answers (a frozen verify host) when set.
    hang_exec: bool,
    /// The exec answers only after this stall — a REAL verify command
    /// runs for seconds while the inline tick holds it (ms in tests).
    exec_stall_ms: u64,
}

use std::collections::VecDeque;

// === the tick cadence (BACKLOG #58) ====================================

/// The README's headless promise holds in arithmetic: `~10 s` between
/// fleet re-scans is DECLARED_RESCAN_TICKS × BOARD_TICK_SECS. The two
/// constants decoupled (wave 1190 moved the tick 5→2) — this pin holds
/// their PRODUCT at the promise, so a future cadence change retells the
/// scan word or the test names the drift.
#[test]
fn the_headless_rescan_keeps_the_readme_promise() {
    assert_eq!(
        DECLARED_RESCAN_TICKS * BOARD_TICK_SECS,
        10,
        "the README promises ~10 s between headless fleet re-scans"
    );
}

// === resume-task tracking (BACKLOG #29) ================================

/// A fleet whose task_get ALWAYS errors — the unreachable host (link
/// down / frozen peer) the probe must bound and the step must forgive.
struct DeadProbeFleet;
impl Fleet for DeadProbeFleet {
    async fn task_get(&self, _a: &str, _t: &str) -> Result<Option<AutonomousTask>> {
        Err(anyhow::anyhow!("not connected"))
    }
    // The list road (the short-token resolution) rides the same dead link —
    // the witness word stays "not connected" (the 969 pin).
    async fn task_list(&self, _a: &str) -> Result<Vec<AutonomousTask>> {
        Err(anyhow::anyhow!("not connected"))
    }
    async fn dispatch(&self, _a: &str, _p: &str, _i: Option<String>) -> Result<String> {
        Err(anyhow::anyhow!("nothing dispatches here"))
    }
    async fn exec(&self, _a: &str, _c: &str, _t: u64) -> Result<ExecOut> {
        Err(anyhow::anyhow!("nothing runs here"))
    }
    async fn task_cancel(&self, _a: &str, _t: &str) -> Result<()> {
        Err(anyhow::anyhow!("nothing cancels here"))
    }
}

/// The REAL peer's not-found: an ERROR carrying its session id and the
/// exact words `no autonomous task '<id>'` (a store-backed peer never
/// answers Ok(None) — found live, wave 824: the vanished path was
/// unreachable against real peers and a vanished task's workflow sat
/// `fired` forever begging "unreachable").
struct PeerNotFoundFleet;
impl Fleet for PeerNotFoundFleet {
    async fn task_get(&self, _a: &str, t: &str) -> Result<Option<AutonomousTask>> {
        Err(anyhow::anyhow!(
            "9477dcc9-d505-4645-95b8-af8fdd0f683c: no autonomous task '{t}'"
        ))
    }
    // The REAL peer's list answers even when the named task is gone —
    // the short-token road sees an empty list, the not-found witness.
    async fn task_list(&self, _a: &str) -> Result<Vec<AutonomousTask>> {
        Ok(Vec::new())
    }
    async fn dispatch(&self, _a: &str, _p: &str, _i: Option<String>) -> Result<String> {
        Err(anyhow::anyhow!("nothing dispatches here"))
    }
    async fn exec(&self, _a: &str, _c: &str, _t: u64) -> Result<ExecOut> {
        Err(anyhow::anyhow!("nothing runs here"))
    }
    async fn task_cancel(&self, _a: &str, _t: &str) -> Result<()> {
        Err(anyhow::anyhow!("nothing cancels here"))
    }
}

/// The wave-898 race, held in a hand: the dispatch WAITS on a gate, so
/// the test can withdraw the envelope while the attempt stands in the
/// wire (live, the window is up to PROBE_TIMEOUT against a slow host).
struct GatedDispatchFleet {
    gate: std::sync::Arc<tokio::sync::Notify>,
    started: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// What the dispatch resolves to when the gate opens.
    accept: bool,
}

impl GatedDispatchFleet {
    fn new(accept: bool) -> Self {
        Self {
            gate: std::sync::Arc::new(tokio::sync::Notify::new()),
            started: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            accept,
        }
    }
}

impl Fleet for GatedDispatchFleet {
    async fn task_get(&self, _a: &str, _t: &str) -> Result<Option<AutonomousTask>> {
        Ok(None)
    }
    async fn dispatch(&self, _a: &str, _p: &str, _i: Option<String>) -> Result<String> {
        self.started
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.gate.notified().await;
        if self.accept {
            Ok("8a2f11cc-0000-4000-8000-000000000001".to_string())
        } else {
            Err(anyhow::anyhow!("the host went away"))
        }
    }
    async fn exec(&self, _a: &str, _c: &str, _t: u64) -> Result<ExecOut> {
        Err(anyhow::anyhow!("nothing runs here"))
    }
    async fn task_cancel(&self, _a: &str, _t: &str) -> Result<()> {
        Err(anyhow::anyhow!("nothing cancels here"))
    }
}

/// The reply-side twin of [`GatedDispatchFleet`] (the wave-964 race):    /// the dispatch succeeds at once, but the probe WAITS on a gate — the
/// collection round trip stands in the wire while the test withdraws
/// the letter. When the gate opens, the task is DONE (the answer the
/// operator just refused by withdrawing).
struct GatedProbeFleet {
    gate: std::sync::Arc<tokio::sync::Notify>,
    probing: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl GatedProbeFleet {
    fn new() -> Self {
        Self {
            gate: std::sync::Arc::new(tokio::sync::Notify::new()),
            probing: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }
}

impl Fleet for GatedProbeFleet {
    async fn task_get(&self, _a: &str, _t: &str) -> Result<Option<AutonomousTask>> {
        self.probing
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.gate.notified().await;
        Ok(Some(task("the late answer", TaskStatus::Done)))
    }
    async fn dispatch(&self, _a: &str, _p: &str, _i: Option<String>) -> Result<String> {
        Ok("8a2f11cc-0000-4000-8000-000000000002".to_string())
    }
    async fn exec(&self, _a: &str, _c: &str, _t: u64) -> Result<ExecOut> {
        Err(anyhow::anyhow!("nothing runs here"))
    }
    async fn task_cancel(&self, _a: &str, _t: &str) -> Result<()> {
        Err(anyhow::anyhow!("nothing cancels here"))
    }
}

/// The collect-side silence window, held in a hand (the wave-968
/// twin of [`GatedProbeFleet`]): the reply probe WAITS on a gate, so
/// the test can withdraw the letter while the probe stands in the
/// wire. When the gate opens, the probe fails UNREACHABLE — the
/// verdict already stands, and the silence must not speak after it.
struct GatedLostProbeFleet {
    gate: std::sync::Arc<tokio::sync::Notify>,
    probing: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl GatedLostProbeFleet {
    fn new() -> Self {
        Self {
            gate: std::sync::Arc::new(tokio::sync::Notify::new()),
            probing: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }
}

impl Fleet for GatedLostProbeFleet {
    async fn task_get(&self, _a: &str, _t: &str) -> Result<Option<AutonomousTask>> {
        self.probing
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.gate.notified().await;
        Err(anyhow::anyhow!("the host went away mid-flight"))
    }
    async fn dispatch(&self, _a: &str, _p: &str, _i: Option<String>) -> Result<String> {
        Ok("8a2f11cc-0000-4000-8000-000000000004".to_string())
    }
    async fn exec(&self, _a: &str, _c: &str, _t: u64) -> Result<ExecOut> {
        Err(anyhow::anyhow!("nothing runs here"))
    }
    async fn task_cancel(&self, _a: &str, _t: &str) -> Result<()> {
        Err(anyhow::anyhow!("nothing cancels here"))
    }
}

/// The stray-dispatch race, held in a hand (the 966 wave): the fire's
/// dispatch WAITS on a gate, so the test can end the workflow while
/// the dispatch stands in the wire. `task_cancel` records what it was
/// asked to stop — the stray's stop is the fix's whole point.
struct GatedFireFleet {
    gate: std::sync::Arc<tokio::sync::Notify>,
    in_dispatch: std::sync::Arc<std::sync::atomic::AtomicBool>,
    cancelled: std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>>,
}

impl GatedFireFleet {
    fn new() -> Self {
        Self {
            gate: std::sync::Arc::new(tokio::sync::Notify::new()),
            in_dispatch: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            cancelled: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
        }
    }
}

impl Fleet for GatedFireFleet {
    async fn task_get(&self, _a: &str, _t: &str) -> Result<Option<AutonomousTask>> {
        Ok(None)
    }
    async fn dispatch(&self, _a: &str, _p: &str, _i: Option<String>) -> Result<String> {
        self.in_dispatch
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.gate.notified().await;
        Ok("8a2f11cc-0000-4000-8000-000000000003".to_string())
    }
    async fn exec(&self, _a: &str, _c: &str, _t: u64) -> Result<ExecOut> {
        Err(anyhow::anyhow!("nothing runs here"))
    }
    async fn task_cancel(&self, agent: &str, task_id: &str) -> Result<()> {
        self.cancelled
            .lock()
            .unwrap()
            .push((agent.to_string(), task_id.to_string()));
        Ok(())
    }
}

#[tokio::test]
async fn resume_task_speaks_start_then_end_in_the_journal() {
    let s = tmp_store("resume-done");
    s.track_resume_task("local", "Echo w767-alive", "task-aaaa1111-…")
        .unwrap();
    let fleet = FakeFleet::with_task("local", "task-aaaa1111-…", TaskStatus::Done, "alive-again");
    // First tick: the START line (the toast's words) and, same pass,
    // the END — a fast task speaks both at once.
    let ev = tick(&s, &fleet, "drover").await;
    let lines: Vec<_> = ev.iter().map(|n| n.line.as_str()).collect();
    assert!(
        lines.contains(&"resumed \"Echo w767-alive\" on local → task task-aaa"),
        "the start rides verbatim: {lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains("task task-aaa") && l.contains("ended done")),
        "the end speaks the status: {lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("alive-again")),
        "the output tail rides: {lines:?}"
    );
    // The row left the poll list — a finished resume never burns a
    // wire call, and the second tick is silent (no re-announce).
    assert!(s.live_resume_tasks().unwrap().is_empty());
    // The FULL output is the receipt: run evidence under the task's own
    // id — `drover log <task-id>` reads what the work actually said.
    let ev = s.events("task-aaaa1111-…").expect("evidence read");
    assert_eq!(ev.len(), 1, "one end = one evidence row");
    assert_eq!(ev[0].kind, "resume-ended");
    assert!(
        ev[0]
            .detail
            .starts_with("resumed \"Echo w767-alive\" on local — done\n"),
        "the receipt names the dialog, the host and the verdict: {:?}",
        ev[0].detail
    );
    assert!(
        ev[0].detail.contains("alive-again"),
        "the output rides: {:?}",
        ev[0].detail
    );
    let ev2 = tick(&s, &fleet, "drover").await;
    assert!(ev2.is_empty(), "history is not re-spoken: {ev2:?}");
    assert_eq!(
        s.events("task-aaaa1111-…").unwrap().len(),
        1,
        "no double-record: the ended row is off the poll list"
    );
}

#[tokio::test]
async fn a_resume_that_never_transitions_stalls_out_of_the_poll_list() {
    // The 1022 live find behind the ceiling: the peer's resume runner hung
    // `opencode run` on a never-EOF stdin — the task said `running` forever
    // and the poll burned a probe every tick. The fired task's stall
    // honesty reaches the resume leg: no status-word movement for the
    // budget ends the row `stalled`, the journal says so, and the next
    // tick spends no probe on a row that cannot move.
    let s = tmp_store("resume-stall");
    s.track_resume_task("local", "Echo w1022-hung", "task-cccc3333-…")
        .unwrap();
    let fleet = FakeFleet::with_task("local", "task-cccc3333-…", TaskStatus::Running, "");
    let created = s.all_resume_tasks().unwrap()[0].created_at;
    let mut cooldown = DeliveryCooldown::default();
    let ev = tick_at(
        &s,
        &fleet,
        "drover",
        created + 7 * 60 * 60 * 1000,
        6 * 60 * 60 * 1000,
        &mut cooldown,
    )
    .await;
    let lines: Vec<_> = ev.iter().map(|n| n.line.as_str()).collect();
    assert!(
        lines.contains(&"resumed \"Echo w1022-hung\" on local → task task-ccc"),
        "the start rides once, then the ceiling: {lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains("task task-ccc") && l.contains("stalled")),
        "the ceiling speaks the orchestrator's word: {lines:?}"
    );
    let rows = s.all_resume_tasks().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].status, "stalled",
        "the row left the poll list: {rows:?}"
    );
    let receipt = s.events("task-cccc3333-…").expect("receipt read");
    assert_eq!(receipt.len(), 1, "one stall = one receipt row");
    assert!(
        receipt[0].detail.contains("— stalled (no change for"),
        "the receipt carries the age: {:?}",
        receipt[0].detail
    );
    // The next tick probes nothing: the poll list is empty, the peer is
    // never asked about a row it cannot move again.
    let ev2 = tick_at(
        &s,
        &fleet,
        "drover",
        created + 7 * 60 * 60 * 1000 + 1000,
        6 * 60 * 60 * 1000,
        &mut cooldown,
    )
    .await;
    assert!(ev2.is_empty(), "the stalled row is history: {ev2:?}");
}

#[tokio::test]
async fn a_fresh_resume_probes_and_lives() {
    // The ceiling is age-gated, not unconditional: a young row probes, the
    // host's word moves into the store, the row stays live. The stall fires
    // only on a row that has sat unchanged past the budget.
    let s = tmp_store("resume-young");
    s.track_resume_task("local", "Echo young", "task-dddd4444-…")
        .unwrap();
    let fleet = FakeFleet::with_task("local", "task-dddd4444-…", TaskStatus::Running, "");
    let created = s.all_resume_tasks().unwrap()[0].created_at;
    let mut cooldown = DeliveryCooldown::default();
    let ev = tick_at(
        &s,
        &fleet,
        "drover",
        created + 1000,
        6 * 60 * 60 * 1000,
        &mut cooldown,
    )
    .await;
    let lines: Vec<_> = ev.iter().map(|n| n.line.as_str()).collect();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("task task-ddd") && l.contains("running on local")),
        "the middle speaks on change: {lines:?}"
    );
    let rows = s.all_resume_tasks().unwrap();
    assert_eq!(
        rows[0].status, "live",
        "a young row keeps polling: {rows:?}"
    );
    assert_eq!(rows[0].status_word.as_deref(), Some("running"));
    assert!(
        rows[0].status_word_at >= created,
        "the clock moved with the word: {rows:?}"
    );
}

#[tokio::test]
async fn resume_task_announces_once_and_waits_out_a_running_task() {
    let s = tmp_store("resume-running");
    s.track_resume_task("local", "Echo", "task-bbbb2222")
        .unwrap();
    let fleet = FakeFleet::with_task("local", "task-bbbb2222", TaskStatus::Running, "");
    // First tick: the start and the host's FIRST word (running) — the
    // acceptance is news at once.
    let ev = tick(&s, &fleet, "drover").await;
    assert_eq!(ev.len(), 2, "start + first word: {ev:?}");
    assert!(ev[0].line.starts_with("resumed "), "{:?}", ev[0].line);
    assert_eq!(
        ev[1].line, "task task-bbb running on local",
        "{:?}",
        ev[1].line
    );
    assert!(s.live_resume_tasks().unwrap()[0].announced);
    // Still running: silence — neither the start nor the word repeats.
    let ev2 = tick(&s, &fleet, "drover").await;
    assert!(ev2.is_empty(), "the middle is not news twice: {ev2:?}");
    // The host finishes between ticks: the end line lands, alone.
    let mut fleet = fleet;
    fleet.finish("local", "task-bbbb2222", TaskStatus::Done);
    let ev3 = tick(&s, &fleet, "drover").await;
    assert_eq!(ev3.len(), 1, "the end only: {ev3:?}");
    assert!(ev3[0].line.contains("ended done"), "{:?}", ev3[0].line);
    assert!(s.live_resume_tasks().unwrap().is_empty());
}

#[tokio::test]
async fn resume_task_middle_words_speak_on_change_only() {
    let s = tmp_store("resume-words");
    s.track_resume_task("local", "Echo", "task-eeee5555")
        .unwrap();
    let mut fleet = FakeFleet::with_task("local", "task-eeee5555", TaskStatus::Running, "");
    // First tick: the start AND the first word (running) — the host
    // accepted the work; both are news at once.
    let ev = tick(&s, &fleet, "drover").await;
    let lines: Vec<_> = ev.iter().map(|n| n.line.as_str()).collect();
    assert_eq!(lines.len(), 2, "start + first word: {lines:?}");
    assert_eq!(lines[1], "task task-eee running on local", "{lines:?}");
    assert_eq!(
        s.live_resume_tasks().unwrap()[0].status_word.as_deref(),
        Some("running")
    );
    // Still running: silence — the same word is not news twice.
    let ev2 = tick(&s, &fleet, "drover").await;
    assert!(ev2.is_empty(), "no repeated word: {ev2:?}");
    // The host flips it QUEUED (the serialization flip): the word moves,
    // the journal hears it once.
    fleet.finish("local", "task-eeee5555", TaskStatus::Queued);
    let ev3 = tick(&s, &fleet, "drover").await;
    assert_eq!(
        ev3.iter().map(|n| n.line.as_str()).collect::<Vec<_>>(),
        vec!["task task-eee queued on local"],
        "the flip is spoken: {ev3:?}"
    );
    // Then the end: the verdict lands, the middle words stop.
    fleet.finish("local", "task-eeee5555", TaskStatus::Done);
    let ev4 = tick(&s, &fleet, "drover").await;
    assert_eq!(ev4.len(), 1, "only the end: {ev4:?}");
    assert!(ev4[0].line.contains("ended done"), "{:?}", ev4[0].line);
    assert!(s.live_resume_tasks().unwrap().is_empty());
}

#[tokio::test]
async fn resume_task_vanished_says_so() {
    let s = tmp_store("resume-vanished");
    s.track_resume_task("local", "Echo", "task-cccc3333")
        .unwrap();
    // The empty fleet answers `Ok(None)` — the host lost the task.
    let fleet = FakeFleet::default();
    let ev = tick(&s, &fleet, "drover").await;
    assert!(
        ev.iter()
            .any(|n| n.line == "task task-ccc vanished on local"),
        "the vanish rides honestly: {:?}",
        ev.iter().map(|n| n.line.clone()).collect::<Vec<_>>()
    );
    assert!(
        s.live_resume_tasks().unwrap().is_empty(),
        "ended, not polled forever"
    );
}

#[tokio::test]
async fn the_peer_s_not_found_answer_speaks_missing() {
    // The real peer answers an unknown task with an ERROR carrying its
    // session and the exact words `no autonomous task '<id>'` — a
    // definitive answer from a LIVE peer. The probe must file it as
    // Missing (the vanished path), not Unreachable (retry forever):
    // found live, wave 824 — the workflow sat `fired` for 15 minutes
    // while the note begged "dst local unreachable" for a peer that
    // answered every probe.
    let s = tmp_store("peer-not-found");
    let mut wf = wf_all(&[]);
    wf.name = "vanish-real".into();
    s.insert(&wf).unwrap();
    let task = "b202e9d5-21a1-431e-8ddf-82e0e7d60633";
    assert!(s.set_fired(&wf.id, task, 1).unwrap());
    let fleet = PeerNotFoundFleet;
    tick(&s, &fleet, "drover").await;
    assert_eq!(
        state(&s, &wf.id).await,
        WfState::Ended {
            ending: Ending::Failed
        },
        "the vanished path fires on the peer's words"
    );
    let stored = s.get(&wf.id).unwrap().unwrap();
    let note = stored.note.expect("the vanished note");
    let short = short_id(task);
    assert!(
        note.contains(&format!(
            "follow-up task {short} vanished on {}",
            wf.dst_agent
        )),
        "the note speaks the handle: {note}"
    );
    assert!(!note.contains(task), "no full uuid in the note: {note}");
}

#[tokio::test]
async fn a_vanished_follow_up_speaks_the_task_s_id8() {
    // The vanished end-note rides the board row AND `drover log` — a
    // human surface in both lives. It names the task the short way
    // (the 811 class; found live, wave 823): the id8 opens the
    // evidence doors, the full uuid stays in fired_task.
    let s = tmp_store("fired-vanished");
    let mut wf = wf_all(&[]); // no sources, no gate
    wf.name = "vanishme".into();
    s.insert(&wf).unwrap();
    // A mid-flight fired row whose task is longer than the handle:
    // the empty fleet answers Ok(None) — the host lost the task.
    let task = "ft-cccc3333-full-uuid";
    assert!(s.set_fired(&wf.id, task, 1).unwrap());
    let fleet = FakeFleet::default();
    tick(&s, &fleet, "drover").await;
    assert_eq!(
        state(&s, &wf.id).await,
        WfState::Ended {
            ending: Ending::Failed
        }
    );
    let stored = s.get(&wf.id).unwrap().unwrap();
    let note = stored.note.expect("the vanished note");
    let short = short_id(task);
    assert!(
        note == format!("follow-up task {short} vanished on {}", wf.dst_agent),
        "the note speaks the handle: {note}"
    );
    assert!(!note.contains(task), "no full uuid in the note: {note}");
}

#[tokio::test]
async fn resume_task_unreachable_host_is_a_silent_retry() {
    let s = tmp_store("resume-unreachable");
    s.track_resume_task("local", "Echo", "task-dddd4444")
        .unwrap();
    let fleet = DeadProbeFleet;
    let ev = tick(&s, &fleet, "drover").await;
    // The start spoke (the row exists — that is news), the probe failed
    // bounded: no invented end, the row stays live for the next tick.
    assert_eq!(ev.len(), 1, "only the start: {ev:?}");
    assert!(ev[0].line.starts_with("resumed "), "{:?}", ev[0].line);
    assert_eq!(s.live_resume_tasks().unwrap().len(), 1, "still live");
}

#[test]
fn resume_lines_speak_the_toasts_words_and_never_wrap() {
    // The start is the toast's very words (one durable place, one shape).
    assert_eq!(
        resume_start_line("Echo w767-alive", "local", "task-aaaa1111-…"),
        "resumed \"Echo w767-alive\" on local → task task-aaa"
    );
    // A long title cuts char-safe on ONE line — a journal row never
    // wraps (truncate's newline shape is for notes, not rows).
    let long = resume_start_line(&"ж".repeat(60), "local", "task-x");
    assert_eq!(long.lines().count(), 1, "{long}");
    assert!(long.contains('…'), "a cut title says so: {long}");
    // ANSI garbage never travels.
    assert_eq!(
        resume_start_line("\x1b[31mEcho\x1b[0m", "local", "task-x"),
        "resumed \"Echo\" on local → task task-x"
    );
    // The end: status + gist; an empty gist, no dangling dash.
    assert_eq!(
        resume_end_line("task-aaaa1111-…", TaskStatus::Done, "alive-again"),
        "task task-aaa ended done — alive-again"
    );
    // The middle word rides verbatim (queued / running on the host).
    assert_eq!(
        resume_status_line("task-aaaa1111-…", "queued", "local"),
        "task task-aaa queued on local"
    );
    // The orchestrator's own stall word (the workflow sibling's grammar —
    // short, host-named, no dangling age in the row: the receipt carries it).
    assert_eq!(
        resume_stall_line("task-aaaa1111-…", "local"),
        "task task-aaa on local stalled"
    );
    assert_eq!(
        resume_end_line(
            "task-aaaa1111-…",
            TaskStatus::Failed,
            "\x1b[31mboom\x1b[0m\nstack"
        ),
        "task task-aaa ended failed — boom stack",
        "ANSI stripped, newlines collapsed"
    );
    assert_eq!(
        resume_end_line("task-aaaa1111-…", TaskStatus::Done, "   \n  "),
        "task task-aaa ended done",
        "no dash with nothing after it"
    );
    let long = resume_end_line("task-x", TaskStatus::Done, &"word ".repeat(80));
    assert_eq!(long.lines().count(), 1, "{long}");
}

/// A fleet whose dispatch always fails — the dead-dst scenario the
/// wave-71 dogfood found live (the companion left the room; the armed
/// workflow ticked into "No matching agents found" SILENTLY).
struct DeadDstFleet {
    attempts: std::sync::Mutex<Vec<String>>,
}
impl DeadDstFleet {
    fn new() -> Self {
        Self {
            attempts: std::sync::Mutex::new(Vec::new()),
        }
    }
}
impl Default for DeadDstFleet {
    fn default() -> Self {
        Self::new()
    }
}
impl Fleet for DeadDstFleet {
    async fn task_get(&self, _a: &str, _t: &str) -> Result<Option<AutonomousTask>> {
        Ok(None)
    }
    async fn dispatch(&self, agent: &str, _p: &str, _i: Option<String>) -> Result<String> {
        self.attempts.lock().unwrap().push(agent.into());
        Err(anyhow::anyhow!("{agent}: No matching agents found"))
    }
    async fn exec(&self, _a: &str, _c: &str, _t: u64) -> Result<ExecOut> {
        Err(anyhow::anyhow!("nothing runs on a dead host"))
    }

    async fn task_cancel(&self, _a: &str, _t: &str) -> Result<()> {
        Err(anyhow::anyhow!("a dead host takes no cancels"))
    }
}

impl Fleet for FakeFleet {
    async fn task_get(&self, agent: &str, task_id: &str) -> Result<Option<AutonomousTask>> {
        Ok(self
            .tasks
            .lock()
            .unwrap()
            .get(&(agent.to_string(), task_id.to_string()))
            .cloned())
    }
    async fn task_list(&self, agent: &str) -> Result<Vec<AutonomousTask>> {
        // The wire's tasks carry their TRUE ids — here, the map key (the
        // `task()` helper stamps `.id` with a constant; the key is the
        // identity the tests mean).
        Ok(self
            .tasks
            .lock()
            .unwrap()
            .iter()
            .filter(|((a, _), _)| a == agent)
            .map(|((_, id), t)| {
                let mut t = t.clone();
                t.id = id.clone();
                t
            })
            .collect())
    }
    async fn dispatch(&self, agent: &str, prompt: &str, _i: Option<String>) -> Result<String> {
        let id = format!("ft-{}", self.dispatched.lock().unwrap().len() + 1);
        self.dispatched
            .lock()
            .unwrap()
            .push((agent.into(), prompt.into()));
        // The new follow-up starts Running.
        self.tasks.lock().unwrap().insert(
            (agent.to_string(), id.clone()),
            task("p", TaskStatus::Running),
        );
        Ok(id)
    }
    async fn exec(&self, agent: &str, command: &str, _t: u64) -> Result<ExecOut> {
        self.execs
            .lock()
            .unwrap()
            .push((agent.into(), command.into()));
        if self.hang_exec {
            std::future::pending::<()>().await;
            unreachable!()
        }
        if self.exec_stall_ms > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(self.exec_stall_ms)).await;
        }
        let code = self.exec_results.lock().unwrap().pop_front().unwrap_or(0);
        Ok(ExecOut {
            exit_code: code,
            stdout: format!("exit {code}"),
            stderr: String::new(),
        })
    }

    async fn task_cancel(&self, agent: &str, task_id: &str) -> Result<()> {
        self.cancelled
            .lock()
            .unwrap()
            .push((agent.into(), task_id.into()));
        Ok(())
    }
}

impl FakeFleet {
    fn with_task(agent: &str, id: &str, status: TaskStatus, result: &str) -> Self {
        let f = Self::default();
        f.tasks
            .lock()
            .unwrap()
            .insert((agent.into(), id.into()), task(result, status));
        f
    }

    /// The verify exec NEVER answers (a frozen verify host).
    fn with_hanging_exec(mut self) -> Self {
        self.hang_exec = true;
        self
    }
    /// The verify exec answers only after a stall (a real command runs
    /// while the inline tick holds it — the 1040 display window).
    fn with_stalled_exec(mut self, ms: u64) -> Self {
        self.exec_stall_ms = ms;
        self
    }
    /// Complete a follow-up task (simulate the host finishing). Any
    /// status — also the mid-flight flip the serialized companion
    /// does (running → queued behind another dialog).
    fn finish(&mut self, agent: &str, id: &str, status: TaskStatus) {
        self.tasks
            .lock()
            .unwrap()
            .insert((agent.into(), id.into()), task("done work", status));
    }
}

fn task(result: &str, status: TaskStatus) -> AutonomousTask {
    AutonomousTask {
        id: "t".into(),
        initiator: None,
        prompt: "p".into(),
        status,
        result: (status == TaskStatus::Done).then(|| result.to_string()),
        error: (status == TaskStatus::Failed).then(|| result.to_string()),
        created_at: 1,
        started_at: None,
        finished_at: None,
        exit_code: None,
    }
}

/// The board note and the verify context speak the task's truth: a
/// non-empty result wins, but an EMPTY result must not shadow a real
/// error (live 637: `(no output; exit 1)` on the board while the
/// transcript carried `Error: User not found.`).
#[test]
fn task_output_prefers_a_nonempty_result() {
    let mut t = task("", TaskStatus::Failed);
    t.result = Some("stdout text".into());
    t.error = Some("Error: boom".into());
    assert_eq!(task_output(&t), "stdout text");
}

#[test]
fn task_output_empty_result_no_longer_shadows_the_error() {
    let mut t = task("", TaskStatus::Failed);
    t.result = Some(String::new());
    t.error = Some("Error: User not found.".into());
    t.exit_code = Some(1);
    assert_eq!(task_output(&t), "Error: User not found.");
}

#[test]
fn task_output_whitespace_result_also_yields_the_error() {
    let mut t = task("", TaskStatus::Failed);
    t.result = Some("   \n".into());
    t.error = Some("panic: nope".into());
    assert_eq!(task_output(&t), "panic: nope");
}

#[test]
fn task_output_both_empty_falls_back_to_exit_or_status() {
    let mut t = task("", TaskStatus::Failed);
    t.result = Some(String::new());
    t.error = None;
    t.exit_code = Some(1);
    assert_eq!(task_output(&t), "(no output; exit 1)");
    t.exit_code = None;
    assert_eq!(task_output(&t), "(no output; task failed)");
}

#[test]
fn task_output_strips_ansi_from_the_error_side_too() {
    // §5: board notes carry no ANSI garbage — the error side now rides
    // the same strip as the result side.
    let mut t = task("", TaskStatus::Failed);
    t.result = Some(String::new());
    t.error = Some("\x1b[91mError:\x1b[0m dead".into());
    assert_eq!(task_output(&t), "Error: dead");
}

fn tmp_store(_tag: &str) -> Store {
    // In-memory (see store.rs tests, wave 1220): the same load path, no
    // disk, no fsync-per-row on bulk seeds. The tests whose subject is the
    // file build their own dirs below.
    Store::load(":memory:".into())
}

/// BACKLOG #16: console requests are served by a serial task OFF the
/// engine loop (so tick/publish never stand on a request's wire call).
/// Without a live peer — before the first connect, or after a link
/// drops — a request must fail OFFLINE instantly (the old
/// `!peer.alive()` behavior, unchanged), never park waiting for a peer.
#[tokio::test]
async fn serve_forever_fails_requests_offline_without_a_live_peer() {
    let board = crate::board::shared();
    let store = std::sync::Arc::new(tmp_store("serve"));
    let (req_tx, req_rx) = mpsc::channel::<UiRequest>(4);
    let (peer_tx, peer_rx) = tokio::sync::watch::channel::<Option<crate::peer::Peer>>(None);
    tokio::spawn(serve_forever(board, store, req_rx, peer_rx));
    // No peer yet…
    let (msg, reply) = UiRequest::cmd("a1", Command::PaneList);
    req_tx.send(msg).await.unwrap();
    let r = tokio::time::timeout(Duration::from_secs(2), reply)
        .await
        .expect("no peer: answered, not parked")
        .expect("oneshot reply arrived");
    let e = r.expect_err("no peer must fail the request");
    assert!(e.contains("offline"), "names offline, got {e}");
    // …and after a link drops (watch → None): same honesty.
    peer_tx.send_replace(None);
    let (msg2, reply2) = UiRequest::cmd("a1", Command::PaneList);
    req_tx.send(msg2).await.unwrap();
    let r2 = tokio::time::timeout(Duration::from_secs(2), reply2)
        .await
        .expect("after the drop: answered, not parked")
        .expect("oneshot reply arrived");
    let e2 = r2.expect_err("a dropped link must fail the request");
    assert!(e2.contains("offline"), "names offline, got {e2}");
}

// === offline board honesty ==========================================

/// The board reads the store while offline: an arm and a letter are
/// LOCAL writes and must be visible without the room. The helper moves
/// only the store-backed sections — the roster and the journal are the
/// room's words (offline they keep their last state) and `connected`
/// stays the honest offline marker.
#[tokio::test]
async fn an_offline_board_still_reads_the_store() {
    let store = tmp_store("offline-board");
    store.insert(&wf_all(&[])).unwrap();
    store
        .queue_envelope("local", "w908", "written without the room", "drover")
        .unwrap();
    let board: crate::board::SharedBoard =
        Arc::new(tokio::sync::RwLock::new(crate::board::Board::default()));
    {
        let mut b = board.write().await;
        b.connected = false;
        b.journal.push(crate::board::JournalLine {
            t: 1,
            agent: None,
            line: "relay link lost — reconnecting".into(),
        });
    }
    refresh_store_sections(&board, &store).await;
    let b = board.read().await;
    assert_eq!(b.workflows.len(), 1, "the armed row is visible offline");
    assert_eq!(
        b.workflows[0].state, "armed",
        "the machine judges online — the row shows the store truth"
    );
    assert_eq!(b.envelopes.len(), 1, "the queued letter is visible offline");
    assert!(!b.connected, "the offline marker stays honest");
    assert_eq!(b.journal.len(), 1, "the journal is the room's — untouched");
}

/// The full arc the offline operator lives: armed offline (visible via
/// the offline refresh), the room returns, the first online tick judges
/// the join and parks the gate — and the SAME board carries the new
/// truth. The badge is the store's, not the wire's.
#[tokio::test]
async fn an_offline_armed_gate_parks_when_the_room_returns() {
    let store = tmp_store("offline-park");
    let mut wf = wf_all(&[]);
    wf.require_gate = true;
    wf.name = "offline-gate".into();
    store.insert(&wf).unwrap();
    let board: crate::board::SharedBoard =
        Arc::new(tokio::sync::RwLock::new(crate::board::Board::default()));
    // Offline: visible, still armed — the machine stays online-only.
    refresh_store_sections(&board, &store).await;
    assert_eq!(board.read().await.workflows[0].state, "armed");
    // The link returns: the online tick judges the join — parked.
    let events = tick(&store, &FakeFleet::default(), "drover").await;
    assert!(
        matches!(state(&store, "w1").await, WfState::NeedsHuman { .. }),
        "the gate parks on the first online tick"
    );
    // The same board reads the parked truth — the badge can appear.
    refresh_store_sections(&board, &store).await;
    assert!(
        board.read().await.workflows[0]
            .state
            .starts_with("needs_human"),
        "the offline board carries the parked truth"
    );
    assert!(
        events.iter().any(|e| e.line.contains("parked")),
        "the park speaks: got {:?}",
        events.iter().map(|e| e.line.clone()).collect::<Vec<_>>()
    );
}

/// Wave-24 leftover: lanes are PER AGENT — one agent's stalled/full lane
/// drops that agent's overflow at the door (`Err` back, instant) and
/// must NEVER park the router or starve another agent's lane.
#[test]
fn lane_router_a_full_lane_drops_without_starving_other_agents() {
    let mut router = LaneRouter::new();
    // Lanes are plain channels with a receiver nobody drains — the
    // stand-in for a lane parked on a stalled wire call (cap 1: the
    // first request occupies the only slot).
    let parked = std::cell::RefCell::new(Vec::new());
    let new_lane = || {
        let (tx, rx) = mpsc::channel::<UiRequest>(1);
        parked.borrow_mut().push(rx);
        tx
    };
    let (a1, _a1rx) = UiRequest::cmd("a1", Command::PaneList);
    assert!(router.route(a1, new_lane), "first call queues");
    let (a2, mut a2reply) = UiRequest::cmd("a1", Command::PaneList);
    let t0 = std::time::Instant::now();
    assert!(!router.route(a2, new_lane), "a full lane drops, not queues");
    assert!(
        t0.elapsed() < std::time::Duration::from_millis(200),
        "route parked {:?} on a full lane",
        t0.elapsed()
    );
    match a2reply.try_recv().expect("the drop answered the caller") {
        Err(text) => assert!(text.contains("busy"), "names the stall: {text}"),
        Ok(_) => panic!("a dropped call must not succeed"),
    }
    // THE point: a different agent's request is NOT stuck behind a1's
    // stall — it lands in its own fresh lane immediately.
    let (b1, _b1reply) = UiRequest::cmd("b1", Command::PaneList);
    assert!(
        router.route(b1, new_lane),
        "the other agent's lane is fresh — it queues"
    );
    // THE point: b1 landed in its OWN lane while a1's lane is parked full.
    let mut lanes = parked.borrow_mut();
    let got = lanes[1].try_recv().expect("b1 queued in its own lane");
    assert_eq!(got.agent(), "b1");
    // And the dropped a2 was never queued behind the stall: lane a1
    // still holds exactly a1.
    let held = lanes[0].blocking_recv().expect("a1 is in lane a1");
    assert_eq!(held.agent(), "a1");
    assert!(
        lanes[0].try_recv().is_err(),
        "the dropped call was never queued"
    );
}

#[test]
fn lane_router_preserves_per_agent_order() {
    // Direct-mode keys ride one lane per agent: first in, first served.
    let mut router = LaneRouter::new();
    let parked = std::cell::RefCell::new(Vec::new());
    let new_lane = || {
        let (tx, rx) = mpsc::channel::<UiRequest>(8);
        parked.borrow_mut().push(rx);
        tx
    };
    let (r1, _) = UiRequest::cmd("a1", Command::PaneList);
    let (r2, _) = UiRequest::cmd("a1", Command::PaneList);
    let (r3, _) = UiRequest::cmd("a1", Command::PaneList);
    for r in [r1, r2, r3] {
        assert!(router.route(r, new_lane), "queued");
    }
    let mut lanes = parked.borrow_mut();
    let mut order = Vec::new();
    while let Ok(req) = lanes[0].try_recv() {
        order.push(req.agent().to_string());
    }
    assert_eq!(order, vec!["a1"; 3], "same lane, arrival order kept");
}

/// SEND-ONLY gate for the manual re-scan (wave 28 lead): a send-only
/// roster entry fails the rescan instantly with an honest text; a
/// command-accepting host and an unknown host keep the old path.
#[test]
fn rescan_gate_fails_a_send_only_peer_and_passes_the_rest() {
    let mut silent = silent_roster_agent("a1", "silent");
    silent.accepts_commands = true;
    let mut drover = silent_roster_agent("d1", "drover");
    drover.accepts_commands = false;
    let roster = vec![silent, drover];
    assert!(rescan_gate(&roster, "a1").is_ok(), "command-capable scans");
    // The gate matches by id AND by name — both hit the send-only entry.
    let by_id = rescan_gate(&roster, "d1").unwrap_err();
    assert!(
        by_id.contains("send-only"),
        "the id matches the send-only entry too: {by_id}"
    );
    let e = rescan_gate(&roster, "drover").unwrap_err();
    assert!(
        e.contains("send-only") && e.contains("drover"),
        "names the peer honestly: {e}"
    );
    assert!(
        rescan_gate(&roster, "ghost").is_ok(),
        "unknown hosts keep the old scan path"
    );
    // An AMBIGUOUS name is not a proven send-only (one of the twins may
    // accept the scan): the gate passes it through and the wire names
    // the ambiguity — never a refusal off the first match. The silent
    // twin joins FIRST here: the old find() refused this address.
    let mut twin1 = silent_roster_agent("t1", "twin");
    twin1.accepts_commands = true;
    let mut twin2 = silent_roster_agent("t2", "twin");
    twin2.accepts_commands = false;
    let twins = vec![twin2, twin1];
    assert!(
        rescan_gate(&twins, "twin").is_ok(),
        "an ambiguous name rides — the wire judges"
    );
}

/// The scan's address is the ONE truth (wave 913, the 909 tail): a
/// unique name resolves to the id the readers read; an exact id and an
/// unknown string pass through; an AMBIGUOUS name rides (the pinned
/// 909 rule — the wire judges it instantly with the resolver's words).
/// Neutralize scan_target to `agent.to_string()` and the unique-name
/// leg fails — the name-keyed scan write is exactly the corner this
/// pins shut.
#[test]
fn a_rescan_address_resolves_to_the_hosts_id() {
    let roster = vec![
        silent_roster_agent("t1", "twin"),
        silent_roster_agent("t2", "twin"),
        silent_roster_agent("u1", "uniq"),
    ];
    assert_eq!(scan_target(&roster, "t1"), "t1", "an exact id passes");
    assert_eq!(
        scan_target(&roster, "uniq"),
        "u1",
        "a unique name resolves to the id the readers read"
    );
    assert_eq!(
        scan_target(&roster, "ghost"),
        "ghost",
        "an unknown string rides — the relay names the miss"
    );
    assert_eq!(
        scan_target(&roster, "twin"),
        "twin",
        "an ambiguous name rides — the pinned 909 rule, the wire judges"
    );
}

/// The letter path's send-only verdict (pure core of
/// `delivery_refusal`): a UNIQUE send-only name (or an exact id) dies
/// with the roster's words BEFORE the wire; an AMBIGUOUS name is not
/// proven — one of the twins may run — the letter stays queued and the
/// dispatch speaks the ambiguity words; an unknown host is the wire's
/// honest miss, not a refusal.
#[test]
fn send_only_words_never_refuse_off_an_ambiguous_first_match() {
    let mut drivable = silent_roster_agent("c1", "companion");
    drivable.accepts_commands = true;
    let mut silent = silent_roster_agent("s1", "drover");
    silent.accepts_commands = false;
    // A unique send-only name (and an exact id) refuses.
    let roster = vec![drivable.clone(), silent];
    let e = send_only_words(&roster, "drover").expect("unique send-only refuses");
    assert!(e.contains("send-only") && e.contains("drover"), "{e}");
    assert!(send_only_words(&roster, "s1").is_some(), "id refuses too");
    assert!(
        send_only_words(&roster, "companion").is_none(),
        "a command-capable host runs"
    );
    assert!(
        send_only_words(&roster, "ghost").is_none(),
        "unknown = wire's miss"
    );
    // A name shared by a send-only twin and a drivable twin: the old
    // first-match refused by roster order (the silent twin joined
    // first here) — now nothing is proven and the address itself is
    // the failure.
    let mut twin_run = silent_roster_agent("t1", "twin");
    twin_run.accepts_commands = true;
    let mut twin_silent = silent_roster_agent("t2", "twin");
    twin_silent.accepts_commands = false;
    let twins = vec![twin_silent, twin_run];
    assert!(
        send_only_words(&twins, "twin").is_none(),
        "an ambiguous name is not a proven send-only"
    );
}

/// The arm's EARLY roster words (wave 1041): the contract that cannot
/// complete says so at the arm, not after a follow-up burned. A
/// send-only dst speaks the fire word ALONE (the refusal makes every
/// later step moot); a capable dst with a send-only verifier speaks the
/// verify word (the 1007 boundary's own grammar); capable/unknown ride
/// silent — the roster proves presence, never absence, and the wire
/// stays the judge (the workflow arms either way).
#[test]
fn arm_roster_words_say_the_contract_cannot_complete_before_the_wire_does() {
    let mut drivable = silent_roster_agent("c1", "companion");
    drivable.accepts_commands = true;
    let mut silent = silent_roster_agent("s1", "drover");
    silent.accepts_commands = false;
    let roster = vec![drivable, silent];

    // The happy contract: no words (an arm receipt is not a lecture).
    let v = VerifyStep {
        agent: "companion".into(),
        command: "test".into(),
    };
    assert!(arm_roster_words(&roster, "companion", Some(&v)).is_empty());

    // Send-only VERIFIER on a capable dst: the verify boundary's words.
    let v = VerifyStep {
        agent: "drover".into(),
        command: "echo ok".into(),
    };
    let words = arm_roster_words(&roster, "companion", Some(&v));
    assert_eq!(words.len(), 1, "{words:?}");
    assert!(
        words[0].contains("drover is send-only")
            && words[0].contains("the verify will refuse there"),
        "{}",
        words[0]
    );

    // Send-only DST: the fire word ALONE — even with a send-only
    // verifier behind it, the fire refusal moots the verify (one
    // warning, not a lecture about steps that never run).
    let v = VerifyStep {
        agent: "drover".into(),
        command: "echo ok".into(),
    };
    let words = arm_roster_words(&roster, "drover", Some(&v));
    assert_eq!(words.len(), 1, "{words:?}");
    assert!(
        words[0].contains("the fire will refuse there"),
        "{}",
        words[0]
    );

    // An unknown verifier name is NOT a proven send-only: no word, the
    // wire stays the judge (the same rule the refusal gates ride).
    let v = VerifyStep {
        agent: "ghost".into(),
        command: "echo ok".into(),
    };
    assert!(arm_roster_words(&roster, "companion", Some(&v)).is_empty());
    // No verify step at all: dst-only contract, capable dst — silent.
    assert!(arm_roster_words(&roster, "companion", None).is_empty());
}

/// The per-field halves (wave 1042): the SAME words the submit carries,
/// split onto the fields they warn about. `dst_roster_words` speaks the
/// fire word for a proven send-only dst; `verify_roster_words` speaks
/// the verify word (with the advice) for a proven send-only verifier on
/// a capable dst — and stays SILENT when the dst itself is send-only
/// (the fire refusal moots the verify — the composer's else-grammar
/// lives in the field half, not in the caller). The composer's words
/// are the chain of the two halves: one detector, two fronts.
#[test]
fn the_per_field_roster_words_split_the_early_grammar_onto_the_fields() {
    let mut drivable = silent_roster_agent("c1", "companion");
    drivable.accepts_commands = true;
    let mut silent = silent_roster_agent("s1", "drover");
    silent.accepts_commands = false;
    let roster = vec![drivable, silent];

    // The dst half: the fire word for a proven send-only destination,
    // silence for capable and unknown (presence, never absence).
    let w = dst_roster_words(&roster, "drover").expect("proven send-only dst speaks");
    assert!(
        w.contains("drover is send-only") && w.contains("the fire will refuse there"),
        "{w}"
    );
    assert!(dst_roster_words(&roster, "companion").is_none());
    assert!(dst_roster_words(&roster, "ghost").is_none());

    // The verify half: the verify word on a capable dst.
    let v = VerifyStep {
        agent: "drover".into(),
        command: "echo ok".into(),
    };
    let w = verify_roster_words(&roster, "companion", Some(&v))
        .expect("proven send-only verifier speaks");
    assert!(
        w.contains("drover is send-only")
            && w.contains("the verify will refuse there")
            && w.contains("pick a command-capable verifier"),
        "{w}"
    );

    // The moot rule lives IN the half: a send-only dst mutes the verify
    // word (the fire refusal makes every later step moot) — the caller
    // cannot miss the priority by forgetting the dst check.
    let w = verify_roster_words(&roster, "drover", Some(&v));
    assert!(w.is_none(), "the fire word mutes the verify word: {w:?}");

    // No verify step: the half has nothing to judge.
    assert!(verify_roster_words(&roster, "companion", None).is_none());

    // The composer = the chain of the two halves, byte-for-byte: the
    // submit toast (1041) and the form rows (1042) say the same words.
    let v = VerifyStep {
        agent: "drover".into(),
        command: "echo ok".into(),
    };
    assert_eq!(
        arm_roster_words(&roster, "companion", Some(&v)),
        dst_roster_words(&roster, "companion")
            .into_iter()
            .chain(verify_roster_words(&roster, "companion", Some(&v)))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        arm_roster_words(&roster, "drover", Some(&v)),
        dst_roster_words(&roster, "drover")
            .into_iter()
            .collect::<Vec<_>>(),
        "the send-only dst speaks alone (the verify word is moot)"
    );
}

/// Minimal roster entry for gate tests.
fn silent_roster_agent(id: &str, name: &str) -> remote_agents_shared::AgentInfo {
    remote_agents_shared::AgentInfo {
        id: id.into(),
        name: name.into(),
        mode: remote_agents_shared::AgentMode::Bypass,
        os: "linux".into(),
        arch: "x86_64".into(),
        hostname: "h".into(),
        tags: Vec::new(),
        platform: Default::default(),
        version: "0.3.1".into(),
        autonomous: false,
        accepts_commands: true,
        connected_at: 0,
        connections: None,
        session_id: None,
        update_available: None,
    }
}

fn wf_all(srcs: &[(&str, &str)]) -> Workflow {
    Workflow {
        id: "w1".into(),
        name: "test".into(),
        sources: srcs
            .iter()
            .map(|(a, t)| SourceRef {
                agent: (*a).to_string(),
                task: (*t).to_string(),
            })
            .collect(),
        join: Join::All,
        dst_agent: "dst".into(),
        prompt: "do it".into(),
        verify: None,
        max_iterations: 1,
        require_gate: false,
        state: "armed".into(),
        iterations: 0,
        fired_task: None,
        note: None,
        created_at: crate::now_ms(),
        state_changed_at: crate::now_ms(),
        wake_at: None,
        fired_task_status: None,
    }
}

async fn state(store: &Store, id: &str) -> WfState {
    store.get(id).unwrap().unwrap().state_of().unwrap()
}

// === ends this console did not cause (wave 1016) =========================

/// The CLI's cancel (and another console's x→y) lands in the store while
/// this engine is between ticks: the press's own console spoke at the
/// press (1015), but every OTHER reader of the F3 journal heard nothing —
/// the diff announces the verdict once, the engine's own ending words,
/// the operator's own column (agent None, the stall line's rule).
#[test]
fn a_foreign_end_speaks_once_and_only_once() {
    let dir = std::env::temp_dir().join(format!(
        "drover-foreign-end-once-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let s = Store::load(dir.join("w.db"));
    let mut wf = wf_all(&[]);
    wf.name = "w1016".into();
    s.insert(&wf).unwrap();
    s.cancel(&wf.id).unwrap();
    let mut seen: EndsSeen = std::collections::HashMap::new();
    let notes = foreign_end_notes(&s, &mut seen, &[]);
    assert_eq!(notes.len(), 1, "the verdict speaks once: {notes:?}");
    assert_eq!(notes[0].line, "workflow w1016 ended cancelled");
    assert!(notes[0].agent.is_none(), "the operator's own column");
    // The next pass has the memory: the same verdict is not re-announced.
    assert!(foreign_end_notes(&s, &mut seen, &[]).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A boot never re-announces: rows already ended when this engine starts
/// are history (the 983 rule) — the seed marks them, the first diff is
/// silent about them.
#[test]
fn boot_history_is_not_news_for_ends() {
    let dir = std::env::temp_dir().join(format!(
        "drover-foreign-end-boot-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let s = Store::load(dir.join("w.db"));
    let mut wf = wf_all(&[]);
    wf.name = "w1016b".into();
    s.insert(&wf).unwrap();
    s.cancel(&wf.id).unwrap();
    let mut seen: EndsSeen = std::collections::HashMap::new();
    seed_seen_ends(&s, &mut seen);
    assert!(foreign_end_notes(&s, &mut seen, &[]).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The words decide, because the journal's identity `(t, agent, line)`
/// differs on every pass: a verdict this console already holds — the
/// tick's own `events` or the board journal's 1015 press-row — is not
/// re-announced with a fresh `t`.
#[test]
fn the_already_spoken_verdict_is_not_re_announced() {
    let dir = std::env::temp_dir().join(format!(
        "drover-foreign-end-spoken-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let s = Store::load(dir.join("w.db"));
    let mut wf = wf_all(&[]);
    wf.name = "w1016c".into();
    s.insert(&wf).unwrap();
    s.cancel(&wf.id).unwrap();
    let mut seen: EndsSeen = std::collections::HashMap::new();
    let spoken = vec![super::end_line("w1016c", "cancelled")];
    assert!(
        foreign_end_notes(&s, &mut seen, &spoken).is_empty(),
        "the twin words stand: no second row"
    );
    // ...and the memory still records the sighting, so the NEXT pass
    // without the spoken-list stays silent too.
    assert!(foreign_end_notes(&s, &mut seen, &[]).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A life born and ended BETWEEN two passes (arm gated + CLI cancel inside
/// one tick window) never had a between-tick sighting: the row itself is
/// news — its end speaks (the 983 born-dead rule, the mail's own precedent).
#[test]
fn a_life_born_and_ended_between_passes_speaks_its_end() {
    let dir = std::env::temp_dir().join(format!(
        "drover-foreign-end-born-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let s = Store::load(dir.join("w.db"));
    let mut wf = wf_all(&[]);
    wf.name = "w1016d".into();
    wf.require_gate = true;
    wf.state = "needs_human:no sources — the join is vacuously met".into();
    s.insert(&wf).unwrap();
    s.cancel(&wf.id).unwrap();
    let mut seen: EndsSeen = std::collections::HashMap::new();
    let notes = foreign_end_notes(&s, &mut seen, &[]);
    assert_eq!(
        notes.len(),
        1,
        "the verdict is the row's only voice: {notes:?}"
    );
    assert_eq!(notes[0].line, "workflow w1016d ended cancelled");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn all_join_waits_for_every_source() {
    let s = tmp_store("alljoin");
    s.insert(&wf_all(&[("a", "t1"), ("b", "t2")])).unwrap();
    let fleet = FakeFleet::with_task("a", "t1", TaskStatus::Done, "src-a ok");

    // Only t1 terminal → stays armed with a progress note.
    tick(&s, &fleet, "drover").await;
    assert_eq!(state(&s, "w1").await, WfState::Armed);
    assert!(s
        .get("w1")
        .unwrap()
        .unwrap()
        .note
        .unwrap()
        .contains("waiting: 1/2"));

    // A running second source is still not terminal.
    let mut fleet = fleet;
    fleet.finish("b", "t2", TaskStatus::Running);
    tick(&s, &fleet, "drover").await;
    assert_eq!(state(&s, "w1").await, WfState::Armed);

    // Both done → fires exactly once.
    fleet.finish("b", "t2", TaskStatus::Done);
    tick(&s, &fleet, "drover").await;
    assert_eq!(state(&s, "w1").await, WfState::Fired);
    assert_eq!(fleet.dispatched.lock().unwrap().len(), 1);
    let fired = s.get("w1").unwrap().unwrap().fired_task.clone().unwrap();
    // The prompt carries BOTH sources' context.
    let prompt = fleet.dispatched.lock().unwrap()[0].1.clone();
    assert!(prompt.contains("a#t1 finished: done"));
    assert!(prompt.contains("b#t2 finished: done"));

    // No double fire on the next tick (task still running).
    tick(&s, &fleet, "drover").await;
    assert_eq!(fleet.dispatched.lock().unwrap().len(), 1);
    let _ = fired;
}

#[tokio::test]
async fn all_join_blocks_when_a_source_fails() {
    let s = tmp_store("blocked");
    s.insert(&wf_all(&[("a", "t1"), ("b", "t2")])).unwrap();
    let fleet = FakeFleet::with_task("a", "t1", TaskStatus::Done, "ok");
    let mut fleet = fleet;
    fleet.finish("b", "t2", TaskStatus::Failed);
    let events = tick(&s, &fleet, "drover").await;
    assert_eq!(
        state(&s, "w1").await,
        WfState::Ended {
            ending: Ending::Blocked
        }
    );
    assert_eq!(fleet.dispatched.lock().unwrap().len(), 0, "must not fire");
    // Wave 884 (the 879 rule, found live): `blocked` was the ONE
    // ending the F3 journal never heard — the verdict landed only in
    // tracing while the help promised every workflow's lifecycle. The
    // end-line is the orchestrator's own word (agent: None, like the
    // stall line).
    assert_eq!(events.len(), 1, "the ending speaks exactly once");
    assert_eq!(events[0].agent, None);
    assert_eq!(events[0].line, "workflow test ended blocked");
}

/// §5: the join's barrier-break note rides the fired path's law — the
/// host's raw stderr (a colored panic rides the wire unstripped) must
/// never reach the board as ANSI garbage.
#[tokio::test]
async fn a_failed_source_note_carries_no_ansi_garbage() {
    let s = tmp_store("blocked-ansi");
    s.insert(&wf_all(&[("a", "t1"), ("b", "t2")])).unwrap();
    let fleet = FakeFleet::with_task("a", "t1", TaskStatus::Done, "ok");
    let mut t = task("", TaskStatus::Failed);
    t.error = Some("\x1b[91mError:\x1b[0m dead".into());
    t.exit_code = Some(1);
    fleet
        .tasks
        .lock()
        .unwrap()
        .insert(("b".into(), "t2".into()), t);
    tick(&s, &fleet, "drover").await;
    assert_eq!(
        state(&s, "w1").await,
        WfState::Ended {
            ending: Ending::Blocked
        }
    );
    let note = s.get("w1").unwrap().unwrap().note.unwrap();
    assert_eq!(note, "source b#t2 failed: Error: dead");
}

/// §5: never a dangling "failed: " — the wire allows `error: null`, and
/// the exit code speaks when the host delivered neither side.
#[tokio::test]
async fn a_failed_source_with_no_error_still_speaks_its_exit() {
    let s = tmp_store("blocked-empty");
    s.insert(&wf_all(&[("a", "t1"), ("b", "t2")])).unwrap();
    let fleet = FakeFleet::with_task("a", "t1", TaskStatus::Done, "ok");
    let mut t = task("", TaskStatus::Failed);
    t.result = Some(String::new());
    t.error = None;
    t.exit_code = Some(7);
    fleet
        .tasks
        .lock()
        .unwrap()
        .insert(("b".into(), "t2".into()), t);
    tick(&s, &fleet, "drover").await;
    let note = s.get("w1").unwrap().unwrap().note.unwrap();
    assert_eq!(note, "source b#t2 failed: (no output; exit 7)");
}

#[tokio::test]
async fn any_join_fires_on_first_terminal_with_race_context() {
    let s = tmp_store("anyjoin");
    let mut wf = wf_all(&[("a", "t1"), ("b", "t2")]);
    wf.join = Join::Any; // the test is about ANY semantics
    s.insert(&wf).unwrap();
    // t1 FAILED, t2 missing → the failed source wins the race, rides as ctx.
    let fleet = FakeFleet::with_task("a", "t1", TaskStatus::Failed, "boom");
    tick(&s, &fleet, "drover").await;
    assert_eq!(state(&s, "w1").await, WfState::Fired);
    let prompt = fleet.dispatched.lock().unwrap()[0].1.clone();
    assert!(prompt.contains("a#t1 finished: failed"));
}

#[tokio::test]
async fn no_verify_dst_done_ends_done_dst_failed_ends_failed() {
    for (status, ending) in [
        (TaskStatus::Done, Ending::Done),
        (TaskStatus::Failed, Ending::Failed),
    ] {
        let s = tmp_store(&format!("noverify-{status:?}"));
        let mut wf = wf_all(&[("a", "t1")]);
        wf.dst_agent = "dst".into();
        s.insert(&wf).unwrap();
        let fleet = FakeFleet::with_task("a", "t1", TaskStatus::Done, "src ok");
        tick(&s, &fleet, "drover").await; // join → fired
        let mut fleet = fleet;
        let ft = s.get("w1").unwrap().unwrap().fired_task.clone().unwrap();
        fleet.finish("dst", &ft, status);
        tick(&s, &fleet, "drover").await;
        assert_eq!(
            state(&s, "w1").await,
            WfState::Ended { ending },
            "dst {status:?} without verify"
        );
    }
}

#[tokio::test]
async fn verify_pass_ends_done_same_tick() {
    let s = tmp_store("verifypass");
    let mut wf = wf_all(&[("a", "t1")]);
    wf.verify = Some(VerifyStep {
        agent: "dst".into(),
        command: "cargo test".into(),
    });
    s.insert(&wf).unwrap();
    let fleet = FakeFleet::with_task("a", "t1", TaskStatus::Done, "src ok");
    tick(&s, &fleet, "drover").await; // → fired
    let mut fleet = fleet;
    let ft = s.get("w1").unwrap().unwrap().fired_task.clone().unwrap();
    fleet.finish("dst", &ft, TaskStatus::Done);
    fleet.exec_results.lock().unwrap().push_back(0); // verify passes
    tick(&s, &fleet, "drover").await; // fired → verifying → done in ONE tick
    assert_eq!(
        state(&s, "w1").await,
        WfState::Ended {
            ending: Ending::Done
        }
    );
    assert_eq!(fleet.execs.lock().unwrap().len(), 1);
}

/// Wave 1040: the verifying state is VISIBLE while the verify exec still
/// runs. The tick is serial and the exec rides inline (bounded by the
/// wire budget, not a blink) — a publish only after the pass hides
/// `verifying` for the whole exec, and the board kept saying
/// `fired → local` until the row was already done (the live find: the
/// board jumped `fired → done` across the entire verify window). With
/// the publish-on-cadence pass the board reads the store's truth while
/// the tick is in flight.
#[tokio::test]
async fn the_board_paints_verifying_while_the_verify_exec_still_runs() {
    let s = tmp_store("tick-published");
    let mut wf = wf_all(&[("a", "t1")]);
    wf.dst_agent = "dst".into();
    wf.verify = Some(VerifyStep {
        agent: "dst".into(),
        command: "a real check takes seconds".into(),
    });
    s.insert(&wf).unwrap();
    let fleet = FakeFleet::with_task("a", "t1", TaskStatus::Done, "src ok");
    tick(&s, &fleet, "drover").await; // join → fired
    let ft = s.get("w1").unwrap().unwrap().fired_task.clone().unwrap();
    let mut fleet = fleet;
    fleet.finish("dst", &ft, TaskStatus::Done);
    fleet.exec_results.lock().unwrap().push_back(0);
    let fleet = fleet.with_stalled_exec(150); // the exec outlives several paints

    // The board + a painter that records what it saw: the runtime's real
    // publish needs a peer — the store-only painter is the offline path's
    // own product code and moves the same workflows section the board
    // carries. The stall (150 ms) vs the cadence (20 ms) makes at least
    // one paint land BETWEEN the store's `verifying` transition and the
    // exec's answer — deterministic, no timing luck.
    let board = crate::board::shared();
    let paints = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen: std::sync::Arc<Mutex<Vec<String>>> = std::sync::Arc::new(Mutex::new(Vec::new()));
    let events = {
        let paints = paints.clone();
        let seen = seen.clone();
        tick_published(
            &s,
            &fleet,
            "drover",
            STALL_AFTER_MS,
            &mut DeliveryCooldown::default(),
            std::time::Duration::from_millis(20),
            || {
                let board = board.clone();
                let paints = paints.clone();
                let seen = seen.clone();
                let s = &s;
                async move {
                    super::refresh_store_sections(&board, s).await;
                    paints.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if let Some(w) = board.read().await.workflows.first() {
                        seen.lock().unwrap().push(w.state.clone());
                    }
                }
            },
        )
        .await
    };
    let _ = events;
    assert!(
        paints.load(std::sync::atomic::Ordering::Relaxed) >= 1,
        "the cadence paints fired while the tick was pending"
    );
    assert!(
        seen.lock().unwrap().iter().any(|st| st == "verifying"),
        "the board carried verifying DURING the exec: {:?}",
        seen.lock().unwrap()
    );
    // The pass itself completed — the state machine is untouched.
    assert_eq!(
        state(&s, "w1").await,
        WfState::Ended {
            ending: Ending::Done
        }
    );
}

#[tokio::test]
async fn verify_pass_after_a_failed_followup_says_so() {
    // The 833 live find: verify is the arbiter (a failed follow-up can
    // still end `done`), but the note carried only `verified: exit 0` —
    // the follow-up's failure was invisible on the happy path. The note
    // must say both facts, with the follow-up's own output as the gist.
    let s = tmp_store("verifyfailpass");
    let mut wf = wf_all(&[("a", "t1")]);
    wf.verify = Some(VerifyStep {
        agent: "dst".into(),
        command: "grep ok".into(),
    });
    s.insert(&wf).unwrap();
    let mut fleet = FakeFleet::with_task("a", "t1", TaskStatus::Done, "src ok");
    tick(&s, &fleet, "drover").await; // → fired
    let ft = s.get("w1").unwrap().unwrap().fired_task.clone().unwrap();
    fleet.finish("dst", &ft, TaskStatus::Failed); // follow-up DIES…
    fleet.exec_results.lock().unwrap().push_back(0); // …verify passes
    tick(&s, &fleet, "drover").await;
    assert_eq!(
        state(&s, "w1").await,
        WfState::Ended {
            ending: Ending::Done
        },
        "verify is the arbiter — a passed verify still ends done"
    );
    let note = s.get("w1").unwrap().unwrap().note.expect("the end note");
    assert!(
        note.contains("verified: exit 0"),
        "the verify verdict leads: {note}"
    );
    assert!(
        note.contains("follow-up failed:") && note.contains("done work"),
        "the follow-up's failure and its gist ride the note: {note}"
    );
}

#[tokio::test]
async fn verify_fail_loops_then_exhausts() {
    let s = tmp_store("exhaust");
    let mut wf = wf_all(&[("a", "t1")]);
    wf.verify = Some(VerifyStep {
        agent: "dst".into(),
        command: "cargo test".into(),
    });
    wf.max_iterations = 2;
    s.insert(&wf).unwrap();
    let mut fleet = FakeFleet::with_task("a", "t1", TaskStatus::Done, "src ok");
    fleet.exec_results.lock().unwrap().push_back(1); // iter 1 verify fails
    fleet.exec_results.lock().unwrap().push_back(1); // iter 2 verify fails

    tick(&s, &fleet, "drover").await; // → fired (iter 1)
    let ft1 = s.get("w1").unwrap().unwrap().fired_task.clone().unwrap();
    fleet.finish("dst", &ft1, TaskStatus::Done);
    tick(&s, &fleet, "drover").await; // verifying fails → loop → fired (iter 2)
    assert_eq!(
        state(&s, "w1").await,
        WfState::Fired,
        "second iteration dispatched"
    );
    assert_eq!(fleet.dispatched.lock().unwrap().len(), 2);
    // The retry prompt carries the FULL payment (the 327-line promise): the
    // new iteration header, the verify evidence, and the previous follow-up
    // output — the retry task must KNOW what happened before it.
    let p2 = fleet.dispatched.lock().unwrap()[1].1.clone();
    assert!(
        p2.contains("iteration 2/2"),
        "retry names its iteration: {p2}"
    );
    assert!(p2.contains("previous iteration failed verify"));
    assert!(
        p2.contains("verify exit 1"),
        "the verify evidence rides: {p2}"
    );
    assert!(
        p2.contains("previous follow-up output:\ndone work"),
        "the failed iteration's output feeds the retry: {p2}"
    );
    assert!(
        !p2.contains("src ok"),
        "sources rode along once (iteration 1) — not re-attached"
    );
    // The iteration-1 prompt is the counter-proof: no fail block there.
    let p1 = fleet.dispatched.lock().unwrap()[0].1.clone();
    assert!(p1.contains("iteration 1/2"));
    assert!(!p1.contains("previous iteration failed verify"));

    let ft2 = s.get("w1").unwrap().unwrap().fired_task.clone().unwrap();
    fleet.finish("dst", &ft2, TaskStatus::Done);
    tick(&s, &fleet, "drover").await; // verifying fails at max → exhausted
    assert_eq!(
        state(&s, "w1").await,
        WfState::Ended {
            ending: Ending::Exhausted
        }
    );
    assert_eq!(
        fleet.dispatched.lock().unwrap().len(),
        2,
        "budget respected"
    );
    let note = s.get("w1").unwrap().unwrap().note.unwrap_or_default();
    assert!(
        note.contains("verify failed after 2 iteration(s)"),
        "exhausted speaks its count: {note}"
    );
}

#[tokio::test]
async fn gate_parks_until_approved_then_fires() {
    let s = tmp_store("gate");
    let mut wf = wf_all(&[("a", "t1")]);
    wf.require_gate = true;
    s.insert(&wf).unwrap();
    let fleet = FakeFleet::with_task("a", "t1", TaskStatus::Done, "src ok");

    tick(&s, &fleet, "drover").await; // join met → park
    assert!(matches!(state(&s, "w1").await, WfState::NeedsHuman { .. }));
    assert_eq!(fleet.dispatched.lock().unwrap().len(), 0);

    tick(&s, &fleet, "drover").await; // parked → no-op tick
    assert_eq!(fleet.dispatched.lock().unwrap().len(), 0, "gate holds");

    assert!(s.approve("w1").unwrap()); // human approves
    tick(&s, &fleet, "drover").await; // approved → fired
    assert_eq!(state(&s, "w1").await, WfState::Fired);
    assert_eq!(fleet.dispatched.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn the_park_speaks_in_the_journal_and_so_does_the_re_park() {
    // Wave 879: the park was the one lifecycle event the F3 journal
    // never heard (tracing only) — the help promised the workflow's
    // lifecycle and the loudest decision was missing. The park line
    // carries the NAME (the journal row the ⏎ door parses), and the
    // changed-world re-park speaks with the same voice.
    let s = tmp_store("parknote");
    let mut wf = wf_all(&[("a", "t1")]);
    wf.require_gate = true;
    s.insert(&wf).unwrap();
    let fleet = FakeFleet::with_task("a", "t1", TaskStatus::Done, "src ok");

    let notes = tick(&s, &fleet, "drover").await; // join met → park
    assert_eq!(
        notes.len(),
        1,
        "one note: the park (the join-met wording rides)"
    );
    assert_eq!(
        notes[0].line,
        "workflow test parked at gate: join met (1 source): approve to dispatch"
    );
    assert!(
        notes[0].agent.is_none(),
        "the park is the orchestrator's word"
    );

    // The changed-world re-park speaks too: the operator approves, a
    // source has VANISHED (the fleet holds nothing), the tick must not
    // fire blind — the re-park is the note the operator re-checks by.
    let mut gone = wf_all(&[("ghost", "t9")]);
    gone.name = "test-gone".into();
    gone.require_gate = true;
    gone.state = "needs_human:join met (1 source): approve to dispatch".into();
    s.insert(&gone).unwrap();
    let empty = FakeFleet::default(); // the source is GONE (Missing)
    assert!(s.approve("w1").unwrap());
    let notes = tick(&s, &empty, "drover").await;
    assert!(
        matches!(state(&s, "w1").await, WfState::NeedsHuman { .. }),
        "re-parked, never fired blind"
    );
    assert_eq!(notes.len(), 1, "one note: the re-park");
    assert_eq!(
        notes[0].line,
        "workflow test parked at gate: sources changed while gated — re-check and re-approve"
    );
    assert_eq!(
        fleet.dispatched.lock().unwrap().len(),
        0,
        "never fired blind"
    );
}

#[tokio::test]
async fn approving_with_changed_sources_re_parks_never_fires_blind() {
    // The park freezes the picture; the world moves on. If a source
    // changed shape (vanished, host dropped) while we sat at the
    // gate, the approval must NOT fire blind — the workflow re-parks
    // with the honest note for the human to re-check.
    let s = tmp_store("repark");
    let mut wf = wf_all(&[("ghost", "t9")]);
    wf.require_gate = true;
    // Park directly: the state as the operator left it.
    wf.state = "needs_human:join met (1 source): approve to dispatch".into();
    s.insert(&wf).unwrap();
    let fleet = FakeFleet::default(); // the source is GONE (Missing)

    assert!(s.approve("w1").unwrap()); // the human approves
    tick(&s, &fleet, "drover").await;
    assert!(
        matches!(state(&s, "w1").await, WfState::NeedsHuman { .. }),
        "re-parked, never fired blind"
    );
    assert_eq!(fleet.dispatched.lock().unwrap().len(), 0);
    let row = s.get("w1").unwrap().expect("the row exists");
    assert!(
        row.state
            .contains("sources changed while gated — re-check and re-approve"),
        "the gate holds with the honest reason: {}",
        row.state
    );
}

#[tokio::test]
async fn approved_with_pending_sources_fires_at_the_wake_deadline() {
    // The sanctioned escape (the sibling of the re-park): the human
    // approved, the deadline passed, the sources never went terminal —
    // the workflow fires with explicit `timeout` rows, and the journal
    // records the wake (mirroring step_armed).
    let s = tmp_store("approved-wake");
    let mut wf = wf_all(&[("ghost", "t9")]);
    wf.require_gate = true;
    wf.state = "needs_human:join met (1 source): approve to dispatch".into();
    wf.wake_at = Some(crate::now_ms() - 500); // the deadline ALREADY passed
    s.insert(&wf).unwrap();
    let fleet = FakeFleet::default(); // the source stays pending

    assert!(s.approve("w1").unwrap()); // the human approves
    tick(&s, &fleet, "drover").await;
    assert_eq!(state(&s, "w1").await, WfState::Fired);
    assert_eq!(fleet.dispatched.lock().unwrap().len(), 1, "fires once");
    let prompt = fleet.dispatched.lock().unwrap()[0].1.clone();
    assert!(
        prompt.contains("ghost#t9 finished: timeout"),
        "the pending source rides explicitly: {prompt}"
    );
    let kinds: Vec<String> = s
        .events("w1")
        .unwrap()
        .into_iter()
        .map(|e| e.kind.clone())
        .collect();
    assert!(
        kinds.iter().any(|k| k == "wake") && kinds.iter().any(|k| k == "approved"),
        "the journal carries the approve AND the wake: {kinds:?}"
    );
}

// === the outage defers the approval, not the world (BACKLOG #46) ==========

#[tokio::test]
async fn an_outage_defers_the_approval_the_approval_survives() {
    // BACKLOG #46: the wire's silence is not the world's change. The old
    // road rode a dead probe into "sources changed while gated" — an
    // outage re-parked the gate, annulled the approval and claimed the
    // world moved (the operator re-approved a world that never changed,
    // and the board screamed a needs-you that held nothing). The
    // deferral: the state STAYS approved, the row speaks the
    // waiting-for-wire words, nothing fires.
    let s = tmp_store("outage-defer");
    let mut wf = wf_all(&[("a", "t1")]);
    wf.require_gate = true;
    wf.state = "needs_human:join met (1 source): approve to dispatch".into();
    s.insert(&wf).unwrap();
    let fleet = DeadProbeFleet; // every probe errs: the wire is down
    assert!(s.approve("w1").unwrap()); // the human approves

    let notes = tick(&s, &fleet, "drover").await;
    assert!(
        matches!(state(&s, "w1").await, WfState::Approved),
        "the outage defers: the approval survives, never re-parks"
    );
    let row = s.get("w1").unwrap().expect("the row exists");
    let note = row.note.unwrap_or_default();
    assert!(
        note.contains("waiting for the wire — the room judges when it returns"),
        "the row says what holds the next step: {note}"
    );
    assert!(
        note.contains("unreachable: not connected"),
        "the witness names the dead probe: {note}"
    );
    assert_eq!(
        notes.len(),
        1,
        "the deferral speaks once per new reason (the tick-error carrier): {notes:?}"
    );

    // The next silent tick does not re-speak (the dedup rides wf.note)
    // and does not move the state.
    let notes = tick(&s, &fleet, "drover").await;
    assert!(notes.is_empty(), "no flood on the same reason: {notes:?}");
    assert!(
        matches!(state(&s, "w1").await, WfState::Approved),
        "still approved, still deferred"
    );
}

#[tokio::test]
async fn the_wire_returns_and_the_original_approval_fires() {
    // The other half of #46: when the wire comes back and the world is
    // UNCHANGED, the ORIGINAL approval fires — no re-approve is asked,
    // and the fire erases the outage note (a clean row again).
    let s = tmp_store("outage-recover");
    let mut wf = wf_all(&[("a", "t1")]);
    wf.require_gate = true;
    wf.state = "needs_human:join met (1 source): approve to dispatch".into();
    s.insert(&wf).unwrap();
    assert!(s.approve("w1").unwrap());

    // Outage first: the deferral holds the row.
    tick(&s, &DeadProbeFleet, "drover").await;
    assert!(
        matches!(state(&s, "w1").await, WfState::Approved),
        "the outage deferred"
    );

    // The wire returns; the source is Done — the world never moved.
    let fleet = FakeFleet::with_task("a", "t1", TaskStatus::Done, "src ok");
    let notes = tick(&s, &fleet, "drover").await;
    assert_eq!(
        state(&s, "w1").await,
        WfState::Fired,
        "the original approval fires on recovery"
    );
    assert!(
        notes.iter().any(|n| n.line.contains("fired")),
        "the fire speaks: {notes:?}"
    );
    let row = s.get("w1").unwrap().unwrap();
    assert!(
        row.note.is_none(),
        "the fire erases the outage note: {:?}",
        row.note
    );
}

#[tokio::test]
async fn a_proven_change_still_re_parks_past_a_silence() {
    // The 879 rule is NOT weakened by the deferral: one source PROVEN
    // gone (the host ANSWERED: missing) re-parks even when a second
    // probe is silent — the world moved, and the operator must re-check.
    let s = tmp_store("outage-mixed");
    let mut wf = wf_all(&[("gone", "t9"), ("dead", "t2")]);
    wf.require_gate = true;
    wf.state = "needs_human:join met (2 sources): approve to dispatch".into();
    s.insert(&wf).unwrap();
    assert!(s.approve("w1").unwrap());

    struct MixedFleet;
    impl Fleet for MixedFleet {
        async fn task_get(&self, a: &str, _t: &str) -> Result<Option<AutonomousTask>> {
            if a == "dead" {
                Err(anyhow::anyhow!("not connected"))
            } else {
                Ok(None) // the host answered: proven missing
            }
        }
        async fn task_list(&self, a: &str) -> Result<Vec<AutonomousTask>> {
            if a == "dead" {
                Err(anyhow::anyhow!("not connected"))
            } else {
                Ok(Vec::new()) // the short-token road: proven missing
            }
        }
        async fn dispatch(&self, _a: &str, _p: &str, _i: Option<String>) -> Result<String> {
            Err(anyhow::anyhow!("nothing dispatches here"))
        }
        async fn exec(&self, _a: &str, _c: &str, _t: u64) -> Result<ExecOut> {
            Err(anyhow::anyhow!("nothing runs here"))
        }
        async fn task_cancel(&self, _a: &str, _t: &str) -> Result<()> {
            Err(anyhow::anyhow!("nothing cancels here"))
        }
    }

    tick(&s, &MixedFleet, "drover").await;
    assert!(
        matches!(state(&s, "w1").await, WfState::NeedsHuman { .. }),
        "a proven change re-parks past a silence: {:?}",
        state(&s, "w1").await
    );
    let row = s.get("w1").unwrap().unwrap();
    assert!(
        row.state
            .contains("sources changed while gated — re-check and re-approve"),
        "the 879 words stand: {}",
        row.state
    );
}

#[tokio::test]
async fn cancel_kills_from_gate_and_approved() {
    for tag in ["cancel-gate", "cancel-approved"] {
        let s = tmp_store(tag);
        let mut wf = wf_all(&[("a", "t1")]);
        wf.require_gate = true;
        s.insert(&wf).unwrap();
        let fleet = FakeFleet::with_task("a", "t1", TaskStatus::Done, "src ok");
        tick(&s, &fleet, "drover").await; // → needs_human
        if tag == "cancel-approved" {
            assert!(s.approve("w1").unwrap()); // → approved first
        }
        assert!(s.cancel("w1").unwrap());
        tick(&s, &fleet, "drover").await; // ended → no-op
        assert_eq!(
            state(&s, "w1").await,
            WfState::Ended {
                ending: Ending::Cancelled
            }
        );
        assert_eq!(fleet.dispatched.lock().unwrap().len(), 0);
    }
}

#[tokio::test]
async fn unreachable_source_is_patience_not_failure() {
    let s = tmp_store("unreachable");
    s.insert(&wf_all(&[("ghost", "t9")])).unwrap();
    let fleet = FakeFleet::default(); // no tasks → Missing counts as pending
    tick(&s, &fleet, "drover").await;
    assert_eq!(state(&s, "w1").await, WfState::Armed);
}

#[tokio::test]
async fn empty_sources_dispatch_immediately_or_park_when_gated() {
    let s = tmp_store("empty-ungated");
    s.insert(&wf_all(&[])).unwrap();
    let fleet = FakeFleet::default();
    tick(&s, &fleet, "drover").await;
    assert_eq!(state(&s, "w1").await, WfState::Fired);

    let s2 = tmp_store("empty-gated");
    let mut wf = wf_all(&[]);
    wf.require_gate = true;
    s2.insert(&wf).unwrap();
    tick(&s2, &fleet, "drover").await;
    assert!(matches!(state(&s2, "w1").await, WfState::NeedsHuman { .. }));
    // The park reason is HONEST about the empty join (wave 152's
    // cosmetic: the old `.max(1)` clamp claimed "1 source" on a
    // zero-source arm, and the plural read "1 sources").
    let row = s2.get("w1").unwrap().expect("the row exists");
    assert!(
        row.state.contains("no sources — the join is vacuously met"),
        "the reason tells the truth: {}",
        row.state
    );
}

#[tokio::test]
async fn the_park_reason_counts_sources_and_pluralizes() {
    // One source: "1 source" (no stray plural); the honest count.
    let s = tmp_store("park-one");
    let mut wf = wf_all(&[("a", "t1")]);
    wf.require_gate = true;
    s.insert(&wf).unwrap();
    let fleet = FakeFleet::with_task("a", "t1", TaskStatus::Done, "done already");
    tick(&s, &fleet, "drover").await;
    let row = s.get("w1").unwrap().expect("the row exists");
    assert!(
        row.state
            .contains("join met (1 source): approve to dispatch"),
        "one source, honest singular: {}",
        row.state
    );
}

#[tokio::test]
async fn fired_without_task_id_recovers_by_redispatch() {
    let s = tmp_store("recover");
    let mut wf = wf_all(&[("a", "t1")]);
    wf.state = "fired".into(); // corrupt: fired, no task
    s.insert(&wf).unwrap();
    let fleet = FakeFleet::default();
    tick(&s, &fleet, "drover").await;
    assert_eq!(state(&s, "w1").await, WfState::Fired);
    assert_eq!(fleet.dispatched.lock().unwrap().len(), 1, "re-dispatched");
}

#[tokio::test]
async fn waiting_states_stall_after_the_budget() {
    let s = tmp_store("stall");
    s.insert(&wf_all(&[("ghost", "t9")])).unwrap();
    let fleet = FakeFleet::default(); // ghost host has no tasks → stays armed
                                      // Clock anchored to the row's own timestamps (insert stamps real now).
    let now = crate::now_ms();
    let hour = 60 * 60 * 1000;

    // Fresh workflow ticks normally (age 0 < budget).
    tick_at(
        &s,
        &fleet,
        "drover",
        now,
        6 * hour,
        &mut DeliveryCooldown::default(),
    )
    .await;
    assert_eq!(state(&s, "w1").await, WfState::Armed);

    // Same state 7h later → ended:stalled, with the age in the note.
    tick_at(
        &s,
        &fleet,
        "drover",
        now + 7 * hour,
        6 * hour,
        &mut DeliveryCooldown::default(),
    )
    .await;
    assert_eq!(
        state(&s, "w1").await,
        WfState::Ended {
            ending: Ending::Stalled
        }
    );
    let wf = s.get("w1").unwrap().unwrap();
    assert!(wf.note.unwrap().contains("7h"), "note carries the age");
    // And a stalled row leaves the working set.
    assert!(s.list_active().unwrap().is_empty());
}

#[tokio::test]
async fn needs_human_never_auto_stalls() {
    let s = tmp_store("gate-stall");
    let mut wf = wf_all(&[("a", "t1")]);
    wf.require_gate = true;
    s.insert(&wf).unwrap();
    let fleet = FakeFleet::with_task("a", "t1", TaskStatus::Done, "src ok");
    let now = crate::now_ms();

    tick_at(
        &s,
        &fleet,
        "drover",
        now,
        6 * 60 * 60 * 1000,
        &mut DeliveryCooldown::default(),
    )
    .await; // parks
    assert!(matches!(state(&s, "w1").await, WfState::NeedsHuman { .. }));

    // A year at the gate: still parked — a HUMAN holds this state.
    tick_at(
        &s,
        &fleet,
        "drover",
        now + 365 * 24 * 60 * 60 * 1000,
        6 * 60 * 60 * 1000,
        &mut DeliveryCooldown::default(),
    )
    .await;
    assert!(
        matches!(state(&s, "w1").await, WfState::NeedsHuman { .. }),
        "the gate is human-controlled; no auto-stall"
    );
    // Approving still works after all that time.
    assert!(s.approve("w1").unwrap());
}

#[test]
fn age_formats_human_units() {
    assert_eq!(fmt_age(45 * 60_000), "45m");
    assert_eq!(fmt_age(7 * 60 * 60 * 1000 + 12 * 60_000), "7h 12m");
    assert_eq!(fmt_age((2 * 24 + 3) * 60 * 60 * 1000), "2d 3h");
    // Sub-minute: seconds, not a meaningless "0m" (wave-73 live find).
    assert_eq!(fmt_age(15_000), "15s");
    assert_eq!(fmt_age(0), "0s");
    assert_eq!(fmt_age(59_999), "59s");
    assert_eq!(fmt_age(60_000), "1m", "the minute boundary stays minute");
    // The days word saturates at the cell boundary (the 812 lesson,
    // wave 819): an unclamped branch rendered `213503982334d 14h` and
    // tore every pad it sat in. "99d+" is honest about "more"; the
    // numeric branches stay within 7 columns.
    assert_eq!(fmt_age(100 * 86_400_000), "99d+");
    assert_eq!(fmt_age(u64::MAX), "99d+");
    assert_eq!(
        fmt_age(23 * 60 * 60 * 1000 + 59 * 60_000),
        "23h 59m",
        "the widest numeric word is exactly 7 columns"
    );
}

#[tokio::test]
async fn wake_deadline_fires_with_pending_as_timeout_rows() {
    let s = tmp_store("wake");
    let mut wf = wf_all(&[("a", "t1"), ("ghost", "t9")]);
    let now = crate::now_ms();
    wf.wake_at = Some(now + 1000); // fires 1s after arming
    s.insert(&wf).unwrap();
    let fleet = FakeFleet::with_task("a", "t1", TaskStatus::Done, "src-a ok");

    // Before the deadline: one of two sources terminal → still armed.
    tick_at(
        &s,
        &fleet,
        "drover",
        now,
        6 * 60 * 60 * 1000,
        &mut DeliveryCooldown::default(),
    )
    .await;
    assert_eq!(state(&s, "w1").await, WfState::Armed);

    // After the deadline: fires anyway; the pending source rides as a
    // `timeout` row, the done one keeps its output.
    tick_at(
        &s,
        &fleet,
        "drover",
        now + 2000,
        6 * 60 * 60 * 1000,
        &mut DeliveryCooldown::default(),
    )
    .await;
    assert_eq!(state(&s, "w1").await, WfState::Fired);
    let prompt = fleet.dispatched.lock().unwrap()[0].1.clone();
    assert!(prompt.contains("a#t1 finished: done"));
    assert!(prompt.contains("src-a ok"));
    assert!(
        prompt.contains("ghost#t9 finished: timeout"),
        "pending sources are explicit"
    );
    assert!(prompt.contains("not terminal at wake"));
    // And the wake is recorded in the run journal.
    let kinds: Vec<String> = s
        .events("w1")
        .unwrap()
        .into_iter()
        .map(|e| e.kind.clone())
        .collect();
    assert!(kinds.iter().any(|k| k == "wake"));
}

#[tokio::test]
async fn the_pure_timer_waits_verbosely_and_speaks_the_wake_when_it_fires() {
    // Wave 830: an UNGATED arm with NO sources is a pure timer — the
    // wake IS the contract. While it waited the workflow sat silent
    // (no note), and when the deadline fired it the journal showed an
    // ordinary fire: the third wake path never said its word (the two
    // woken paths with sources record the same line). The timer now
    // carries a countdown note while it waits and records the wake
    // when it fires.
    let s = tmp_store("wake-timer");
    let mut wf = wf_all(&[]); // no sources, ungated
    let now = crate::now_ms();
    wf.wake_at = Some(now + 120_000); // two minutes out
    s.insert(&wf).unwrap();
    let fleet = FakeFleet::default();

    // Before the deadline: still armed, waiting out loud, nothing
    // dispatched — the host holds nothing.
    tick_at(
        &s,
        &fleet,
        "drover",
        now,
        6 * 60 * 60 * 1000,
        &mut DeliveryCooldown::default(),
    )
    .await;
    assert_eq!(state(&s, "w1").await, WfState::Armed);
    assert!(
        fleet.dispatched.lock().unwrap().is_empty(),
        "a waiting timer dispatches nothing"
    );
    let note = s.get("w1").unwrap().unwrap().note.unwrap_or_default();
    assert!(
        note.starts_with("waiting for the wake deadline — fires in "),
        "the wait is spoken: {note}"
    );
    assert!(note.ends_with("2m"), "the countdown rides the note: {note}");

    // At the deadline: the timer fires, and the journal says WHY.
    tick_at(
        &s,
        &fleet,
        "drover",
        now + 121_000,
        6 * 60 * 60 * 1000,
        &mut DeliveryCooldown::default(),
    )
    .await;
    assert_eq!(state(&s, "w1").await, WfState::Fired);
    assert_eq!(fleet.dispatched.lock().unwrap().len(), 1);
    let kinds: Vec<String> = s
        .events("w1")
        .unwrap()
        .into_iter()
        .map(|e| e.kind.clone())
        .collect();
    let wakes: Vec<&String> = kinds.iter().filter(|k| **k == "wake").collect();
    assert_eq!(
        wakes.len(),
        1,
        "the wake is spoken exactly once for the pure timer: {kinds:?}"
    );
    let lines = s.events("w1").unwrap();
    let wake = lines.iter().find(|e| e.kind == "wake").unwrap();
    assert!(
        wake.detail.contains("deadline passed"),
        "the wake line speaks the deadline: {}",
        wake.detail
    );
}

/// The roster's verdict in a hand (wave 1005): the dst is a send-only
/// peer — the roster PROVES it can never receive work. The dispatch
/// must never be reached: the refusal rides before the wire.
struct SendOnlyDstFleet {
    why: &'static str,
}

impl Fleet for SendOnlyDstFleet {
    async fn task_get(&self, _a: &str, _t: &str) -> Result<Option<AutonomousTask>> {
        Ok(None)
    }
    async fn delivery_refusal(&self, agent: &str) -> Option<String> {
        (agent == "drover").then(|| self.why.to_string())
    }
    async fn dispatch(&self, _a: &str, _p: &str, _i: Option<String>) -> Result<String> {
        Err(anyhow::anyhow!(
            "the wire must never be reached past a proven refusal"
        ))
    }
    async fn exec(&self, _a: &str, _c: &str, _t: u64) -> Result<ExecOut> {
        Err(anyhow::anyhow!("nothing runs here"))
    }
    async fn task_cancel(&self, _a: &str, _t: &str) -> Result<()> {
        Err(anyhow::anyhow!("nothing cancels here"))
    }
}

#[tokio::test]
async fn a_proven_send_only_dst_ends_the_fire_at_once_with_the_roster_s_words() {
    // Wave 1005, the letters' two-layer honesty at its second carrier:
    // a CLI arm can name a send-only dst (the arm is store-only — the
    // roster-blind border; the form cannot, its picker excludes
    // send-only peers). The ENGINE is the layer that knows the roster:
    // at the fire moment a PROVEN refusal ends the workflow failed with
    // the roster's words — no per-tick re-errors down to the 6 h
    // stalled backstop. The wake loophole does not override physics:
    // the timer may bring the fire moment, the roster refuses it
    // honestly. Before the deadline the wait still belongs to the
    // timer (the roster may change before it fires).
    let s = tmp_store("fire-refusal");
    let mut wf = wf_all(&[]); // no sources, ungated — the pure timer
    wf.dst_agent = "drover".into();
    let now = crate::now_ms();
    wf.wake_at = Some(now + 60_000);
    s.insert(&wf).unwrap();
    let fleet = SendOnlyDstFleet {
        why: "drover is send-only (it runs nothing)",
    };

    // Before the deadline: armed, waiting — nothing refused yet.
    tick_at(
        &s,
        &fleet,
        "drover",
        now,
        6 * 60 * 60 * 1000,
        &mut DeliveryCooldown::default(),
    )
    .await;
    assert_eq!(
        state(&s, "w1").await,
        WfState::Armed,
        "the wait belongs to the timer, not the refusal"
    );

    // At the deadline: the fire moment — the roster refuses, the row
    // ends failed ONCE with the words, the wire is never reached.
    let notes = tick_at(
        &s,
        &fleet,
        "drover",
        now + 61_000,
        6 * 60 * 60 * 1000,
        &mut DeliveryCooldown::default(),
    )
    .await;
    assert_eq!(
        state(&s, "w1").await,
        WfState::Ended {
            ending: Ending::Failed
        },
        "a provable impossibility is an ending, not a retry loop"
    );
    let row = s.get("w1").unwrap().unwrap();
    let note = row.note.unwrap_or_default();
    assert!(
        note.contains("drover is send-only (it runs nothing)"),
        "the roster's words ride the row: {note}"
    );
    assert!(
        note.contains("pick a command-capable dst"),
        "the remedy rides: {note}"
    );
    let events = s.events("w1").unwrap();
    let kinds: Vec<&str> = events.iter().map(|e| e.kind.as_str()).collect();
    assert!(
        kinds.contains(&"wake"),
        "the timer spoke its deadline first: {kinds:?}"
    );
    let refused = events
        .iter()
        .find(|e| e.kind == "fire-refused")
        .expect("the refusal is journaled");
    assert!(
        refused.detail.contains("send-only"),
        "the journal carries the roster's words: {}",
        refused.detail
    );
    assert!(
        notes
            .iter()
            .any(|n| n.line == fire_refusal_line(&wf_all(&[]).name, fleet.why)),
        "the journal line rides the tick's notes: {notes:?}"
    );
    assert_eq!(
        fire_refusal_line("w9x", "local is send-only (it runs nothing)"),
        "workflow w9x fire refused — local is send-only (it runs nothing)",
        "the line speaks the name and the roster's words"
    );
}

#[tokio::test]
async fn an_unknown_dst_stays_the_wire_s_judge_the_fire_retries() {
    // The contrast that keeps the gate honest: an UNKNOWN host is not
    // provable absence (it may join before the next tick — the
    // letters' own rule, wave 1002). The refusal must not over-reach:
    // the wire stays the judge, the fire fails into the tick error and
    // retries, the row stays armed.
    let s = tmp_store("fire-unknown");
    let mut wf = wf_all(&[]);
    wf.dst_agent = "ghost1005".into();
    let now = crate::now_ms();
    wf.wake_at = Some(now); // the deadline passes at once
    s.insert(&wf).unwrap();
    let fleet = DeadProbeFleet; // refusal: None; dispatch: Err

    tick_at(
        &s,
        &fleet,
        "drover",
        now + 1_000,
        6 * 60 * 60 * 1000,
        &mut DeliveryCooldown::default(),
    )
    .await;
    assert_eq!(
        state(&s, "w1").await,
        WfState::Armed,
        "absence is not provable — the wire judges, the fire retries"
    );
    let note = s.get("w1").unwrap().unwrap().note.unwrap_or_default();
    assert!(
        note.contains("tick error"),
        "the failure rides the note honestly: {note}"
    );
}

#[tokio::test]
async fn the_approved_gate_hits_the_same_refusal_gate() {
    // One choke point covers every entry into the fire: the gated path
    // (a human approved) lands in step_dispatch too — the same proven
    // refusal ends it there, the approval never dispatches a task the
    // dst can never run.
    let s = tmp_store("fire-refusal-gate");
    let mut wf = wf_all(&[]);
    wf.dst_agent = "drover".into();
    wf.require_gate = true;
    let now = crate::now_ms();
    s.insert(&wf).unwrap();
    let fleet = SendOnlyDstFleet {
        why: "drover is send-only (it runs nothing)",
    };

    tick_at(
        &s,
        &fleet,
        "drover",
        now,
        6 * 60 * 60 * 1000,
        &mut DeliveryCooldown::default(),
    )
    .await;
    assert_eq!(
        state(&s, "w1").await,
        WfState::NeedsHuman {
            reason: "no sources — the join is vacuously met: approve to dispatch".into()
        },
        "the gate parks first — the human holds the next step"
    );
    assert!(s.approve("w1").unwrap(), "the gate releases");

    tick_at(
        &s,
        &fleet,
        "drover",
        now + 1_000,
        6 * 60 * 60 * 1000,
        &mut DeliveryCooldown::default(),
    )
    .await;
    assert_eq!(
        state(&s, "w1").await,
        WfState::Ended {
            ending: Ending::Failed
        },
        "the approval cannot dispatch into a proven impossibility"
    );
    assert!(
        s.events("w1")
            .unwrap()
            .iter()
            .any(|e| e.kind == "fire-refused"),
        "the refusal is journaled on the approved path too"
    );
}

/// The refusal fleet for the RETRY carriers (wave 1007): the roster
/// refuses `drover`, the verify exec answers (a capable verifier can
/// run the check), the task poll answers — and dispatch/exec record the
/// crime of being reached past a proven refusal.
struct RefusedRetryFleet {
    why: &'static str,
    dispatched: Mutex<Vec<String>>,
    execs: Mutex<Vec<String>>,
    exec_exit: i32,
}

impl RefusedRetryFleet {
    fn refusing_exec(exec_exit: i32) -> Self {
        Self {
            why: "drover is send-only (it runs nothing)",
            dispatched: Mutex::new(Vec::new()),
            execs: Mutex::new(Vec::new()),
            exec_exit,
        }
    }
}

impl Fleet for RefusedRetryFleet {
    async fn task_get(&self, _a: &str, _t: &str) -> Result<Option<AutonomousTask>> {
        Ok(Some(task("boom", TaskStatus::Done)))
    }
    async fn delivery_refusal(&self, agent: &str) -> Option<String> {
        (agent == "drover").then(|| self.why.to_string())
    }
    async fn dispatch(&self, agent: &str, _p: &str, _i: Option<String>) -> Result<String> {
        self.dispatched.lock().unwrap().push(agent.into());
        Err(anyhow::anyhow!(
            "the wire must never be reached past a proven refusal"
        ))
    }
    async fn exec(&self, agent: &str, _c: &str, _t: u64) -> Result<ExecOut> {
        self.execs.lock().unwrap().push(agent.into());
        Ok(ExecOut {
            exit_code: self.exec_exit,
            stdout: "nope".into(),
            stderr: String::new(),
        })
    }
    async fn task_cancel(&self, _a: &str, _t: &str) -> Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn the_verify_loop_s_re_fire_hits_the_refusal_gate_the_1005_claim_becomes_true() {
    // Wave 1005 claimed its fire gate covers "the verify re-fire" — the
    // gate lived only in `step_dispatch`; the retry kept dispatching
    // into a proven impossibility every tick down to the 6 h stalled
    // backstop. The re-fire learns the letters' honesty: a CAPABLE
    // verifier runs the check (exit 1), the loop wants to retry — and
    // the send-only dst refuses the retry at once, with the roster's
    // words. `dispatch` is never reached.
    let s = tmp_store("refire-refusal");
    let mut wf = wf_all(&[]);
    wf.dst_agent = "drover".into();
    wf.state = "fired".into();
    wf.iterations = 1;
    wf.max_iterations = 3;
    wf.fired_task = Some("t1".into());
    wf.verify = Some(crate::workflow::VerifyStep {
        agent: "verifier".into(), // a command-capable verifier
        command: "check".into(),
    });
    s.insert(&wf).unwrap();
    let fleet = RefusedRetryFleet::refusing_exec(1);

    let notes = tick_at(
        &s,
        &fleet,
        "drover",
        crate::now_ms(),
        6 * 60 * 60 * 1000,
        &mut DeliveryCooldown::default(),
    )
    .await;
    assert_eq!(
        state(&s, "w1").await,
        WfState::Ended {
            ending: Ending::Failed
        },
        "a provable impossibility is an ending, not a retry loop"
    );
    let note = s.get("w1").unwrap().unwrap().note.unwrap_or_default();
    assert!(
        note.contains("drover is send-only (it runs nothing)"),
        "the roster's words ride the row: {note}"
    );
    assert!(
        note.contains("the retry can never fire there"),
        "the re-fire's remedy rides: {note}"
    );
    let events = s.events("w1").unwrap();
    assert!(
        events.iter().any(|e| e.kind == "verify"),
        "the capable verifier's evidence is journaled first: {events:?}"
    );
    assert!(
        events.iter().any(|e| e.kind == "fire-refused"),
        "the re-fire refusal is journaled with the family's kind: {events:?}"
    );
    assert!(
        notes
            .iter()
            .any(|n| n.line == fire_refusal_line(&wf.name, fleet.why)),
        "the refusal line rides the tick's notes: {notes:?}"
    );
    assert!(
        fleet.dispatched.lock().unwrap().is_empty(),
        "the wire is never reached past a proven refusal"
    );
}

#[tokio::test]
async fn the_corrupt_row_s_recovery_re_fire_hits_the_same_gate() {
    // The second caller of `step_redispatch`: a `fired` row that lost
    // its task id recovers by re-dispatching — into the same refusal
    // gate. One choke point covers both entries into the re-fire.
    let s = tmp_store("recovery-refusal");
    let mut wf = wf_all(&[]);
    wf.dst_agent = "drover".into();
    wf.state = "fired".into();
    wf.fired_task = None;
    s.insert(&wf).unwrap();
    let fleet = RefusedRetryFleet::refusing_exec(0);

    tick_at(
        &s,
        &fleet,
        "drover",
        crate::now_ms(),
        6 * 60 * 60 * 1000,
        &mut DeliveryCooldown::default(),
    )
    .await;
    assert_eq!(
        state(&s, "w1").await,
        WfState::Ended {
            ending: Ending::Failed
        },
        "the recovery cannot dispatch into a proven impossibility"
    );
    let note = s.get("w1").unwrap().unwrap().note.unwrap_or_default();
    assert!(
        note.contains("the retry can never fire there"),
        "the recovery's refusal speaks the same remedy: {note}"
    );
    assert!(
        fleet.dispatched.lock().unwrap().is_empty(),
        "the wire is never reached"
    );
}

#[tokio::test]
async fn a_proven_send_only_verifier_ends_the_verify_at_once_with_the_roster_s_words() {
    // The verify exec is a command too (wave 1007): a send-only
    // verifier can never run it — the workflow ends failed with the
    // roster's words instead of re-erroring every tick. Neither the
    // exec nor any dispatch is reached.
    let s = tmp_store("verify-refusal");
    let mut wf = wf_all(&[]);
    wf.state = "verifying".into();
    wf.fired_task = Some("t1".into());
    wf.verify = Some(crate::workflow::VerifyStep {
        agent: "drover".into(), // the send-only peer IS the verifier
        command: "check".into(),
    });
    s.insert(&wf).unwrap();
    let fleet = RefusedRetryFleet::refusing_exec(0);

    let notes = tick_at(
        &s,
        &fleet,
        "drover",
        crate::now_ms(),
        6 * 60 * 60 * 1000,
        &mut DeliveryCooldown::default(),
    )
    .await;
    assert_eq!(
        state(&s, "w1").await,
        WfState::Ended {
            ending: Ending::Failed
        },
        "a verify that can never run is an ending, not a retry loop"
    );
    let note = s.get("w1").unwrap().unwrap().note.unwrap_or_default();
    assert!(
        note.contains("drover is send-only (it runs nothing)"),
        "the roster's words ride the row: {note}"
    );
    assert!(
        note.contains("pick a command-capable verifier"),
        "the verify's own remedy rides: {note}"
    );
    let events = s.events("w1").unwrap();
    assert!(
        events.iter().any(|e| e.kind == "verify-refused"),
        "the verify refusal is journaled: {events:?}"
    );
    assert!(
        notes
            .iter()
            .any(|n| n.line == verify_refusal_line(&wf.name, fleet.why)),
        "the refusal line rides the tick's notes: {notes:?}"
    );
    assert_eq!(
        verify_refusal_line("w9x", "drover is send-only (it runs nothing)"),
        "workflow w9x verify refused — drover is send-only (it runs nothing)",
        "the line speaks the name and the roster's words"
    );
    assert!(
        fleet.execs.lock().unwrap().is_empty(),
        "the exec is never reached past a proven refusal"
    );
    assert!(
        fleet.dispatched.lock().unwrap().is_empty(),
        "no dispatch rides a refused verify"
    );
}

#[tokio::test]
async fn an_unknown_dst_stays_the_re_fire_s_judge_the_retry_retries() {
    // The contrast that keeps the re-fire gate honest: an UNKNOWN host
    // is not provable absence (it may rejoin before the next tick —
    // the letters' own rule). The wire stays the judge: the re-fire
    // fails into the tick error and retries, the row stays fired.
    let s = tmp_store("refire-unknown");
    let mut wf = wf_all(&[]);
    wf.dst_agent = "ghost1007".into();
    wf.state = "fired".into();
    wf.fired_task = None;
    s.insert(&wf).unwrap();
    let fleet = DeadProbeFleet; // refusal: None; dispatch: Err

    tick_at(
        &s,
        &fleet,
        "drover",
        crate::now_ms(),
        6 * 60 * 60 * 1000,
        &mut DeliveryCooldown::default(),
    )
    .await;
    assert_eq!(
        state(&s, "w1").await,
        WfState::Fired,
        "absence is not provable — the wire judges, the retry retries"
    );
    let note = s.get("w1").unwrap().unwrap().note.unwrap_or_default();
    assert!(
        note.contains("tick error"),
        "the failure rides the note honestly: {note}"
    );
}

#[tokio::test]
async fn a_woken_gate_parks_saying_the_deadline_not_a_met_join() {
    // Found live (wave 820): a gated workflow waiting on sources whose
    // wake deadline passed parked with the reason "join met (1
    // source)" ONE journal line after the wake had counted that very
    // source pending — the two lines contradicted each other, and the
    // contract echoed the lie at NEEDS YOU. The wake expired the
    // JOIN wait; the words must say the deadline, not a met join.
    let s = tmp_store("wake-gate");
    let mut wf = wf_all(&[("ghost", "t9")]);
    wf.require_gate = true;
    wf.wake_at = Some(crate::now_ms() - 500); // the deadline already passed
    s.insert(&wf).unwrap();
    let fleet = FakeFleet::default(); // the source never existed

    tick(&s, &fleet, "drover").await;
    match state(&s, "w1").await {
        WfState::NeedsHuman { reason } => {
            assert!(
                reason.contains("wake passed with 1/1 source(s) pending"),
                "the park reason names the deadline: {reason}"
            );
            assert!(
                !reason.contains("join met"),
                "the join is NOT met — the old wording lied: {reason}"
            );
        }
        other => panic!("expected needs_human, got {other:?}"),
    }
    // The gate holds: no dispatch happened.
    assert!(fleet.dispatched.lock().unwrap().is_empty(), "gate holds");
    // The journal is coherent: the wake names the hold, not "firing".
    let lines = s.events("w1").unwrap();
    let wake_line = lines
        .iter()
        .find(|e| e.kind == "wake")
        .map(|e| e.detail.clone())
        .expect("the wake is recorded");
    assert!(
        wake_line.contains("the gate holds"),
        "the gated wake says the gate holds: {wake_line}"
    );
    assert!(!wake_line.contains("firing"), "nothing fired: {wake_line}");
}

#[tokio::test]
async fn a_fired_task_running_on_a_dead_host_stalls() {
    // The commonest real-world death: fired, the dst host vanished,
    // the task stuck RUNNING forever. The stall arm covers Fired —
    // 7h without a transition → ended:stalled (the vanish-to-failed
    // case is different: a MISSING task is already the failure).
    let hour = 60 * 60 * 1000;
    let s = tmp_store("stall-fired");
    let mut wf = wf_all(&[("a", "t1")]);
    wf.state = "fired:waiting for the host".into();
    wf.dst_agent = "local".into();
    wf.fired_task = Some("t-9".into());
    s.insert(&wf).unwrap();
    let fleet = FakeFleet::with_task("local", "t-9", TaskStatus::Running, "");
    let now = crate::now_ms();

    tick_at(
        &s,
        &fleet,
        "drover",
        now,
        6 * hour,
        &mut DeliveryCooldown::default(),
    )
    .await;
    assert_eq!(
        state(&s, "w1").await,
        WfState::Fired,
        "the task runs: the workflow waits"
    );

    tick_at(
        &s,
        &fleet,
        "drover",
        now + 7 * hour,
        6 * hour,
        &mut DeliveryCooldown::default(),
    )
    .await;
    assert_eq!(
        state(&s, "w1").await,
        WfState::Ended {
            ending: Ending::Stalled
        },
        "7h without a transition → stalled"
    );
}

// --- the offline stall sweep (BACKLOG #46's remainder) ---------------
//
// The run loop's offline branch calls `sweep_stalled` every pass: the
// deadline is a wall-clock fact, not a wire fact, so a stale row ends
// while the link is down instead of lying `armed` until the relay
// returns. The online tick calls the SAME function (one implementation,
// two callers — the fired-row test above still pins the tick's path).

#[tokio::test]
async fn the_offline_sweep_ends_a_stale_row_with_the_ticks_own_words() {
    let hour = 60 * 60 * 1000;
    let s = tmp_store("offline-sweep");
    let mut wf = wf_all(&[]); // state_changed_at = now: fresh within the budget
    wf.name = "swept".into();
    s.insert(&wf).unwrap();
    let now = crate::now_ms();

    // Fresh within the budget: untouched, no journal line.
    let notes = sweep_stalled(&s, now, 6 * hour);
    assert!(notes.is_empty(), "nothing to sweep yet: {notes:?}");
    assert_eq!(state(&s, "w1").await, WfState::Armed);

    // Past the budget: ended with the tick's own words — the note on the
    // row, the journal line `workflow w1 stalled`, no agent (the store's
    // own verdict, not a host's).
    let notes = sweep_stalled(&s, now + 7 * hour, 6 * hour);
    assert_eq!(notes.len(), 1, "one stale row = one note: {notes:?}");
    assert_eq!(notes[0].agent, None, "the store's verdict, not a host's");
    assert_eq!(notes[0].line, stall_line("swept"));
    let row = s.get("w1").unwrap().unwrap();
    assert_eq!(
        row.state_of(),
        Some(WfState::Ended {
            ending: Ending::Stalled
        })
    );
    let note = row.note.unwrap_or_default();
    assert!(
        note.contains("no progress in 'armed'") && note.contains("— stalled"),
        "the tick's own words: {note}"
    );

    // Idempotent: the row is ended — the sweep never re-speaks it.
    let again = sweep_stalled(&s, now + 8 * hour, 6 * hour);
    assert!(again.is_empty(), "history is not news: {again:?}");
}

#[tokio::test]
async fn the_offline_sweep_never_stalls_a_human_or_a_row_it_cannot_parse() {
    // The invariant, offline too: needs_human waits on a PERSON, not on
    // the fleet — no age makes it stalled. And an unreadable state row
    // is not stallable either — the tick's own note speaks for it, the
    // sweep never guesses.
    let hour = 60 * 60 * 1000;
    let s = tmp_store("offline-sweep-human");
    let mut human = wf_all(&[]);
    human.id = "w-human".into();
    human.name = "human".into();
    human.state = "needs_human:join met (1 source): approve to dispatch".into();
    human.state_changed_at = crate::now_ms() - 30 * hour;
    s.insert(&human).unwrap();
    let mut bogus = wf_all(&[]);
    bogus.id = "w-bogus".into();
    bogus.name = "bogus".into();
    bogus.state = "unreadable-garbage".into();
    bogus.state_changed_at = crate::now_ms() - 30 * hour;
    s.insert(&bogus).unwrap();

    let notes = sweep_stalled(&s, crate::now_ms() + hour, 6 * hour);
    assert!(
        notes.is_empty(),
        "a human and garbage are never swept: {notes:?}"
    );
    assert!(
        matches!(human.state_of().unwrap(), WfState::NeedsHuman { .. }),
        "needs_human stands"
    );
    assert_eq!(
        s.get("w-human").unwrap().unwrap().note,
        None,
        "the sweep wrote nothing"
    );
    assert_eq!(s.get("w-bogus").unwrap().unwrap().note, None);
}

#[tokio::test]
async fn the_offline_sweep_speaks_in_the_journal_of_the_board() {
    // The offline caller's journal merge: the verdict is a STORE word, so
    // F3 hears it while the room is silent — same merge, same dedup key
    // as the online path.
    let hour = 60 * 60 * 1000;
    let board = crate::board::Board::default();
    let shared = std::sync::Arc::new(tokio::sync::RwLock::new(board));
    let s = tmp_store("offline-sweep-journal");
    let mut wf = wf_all(&[]);
    wf.name = "w1228".into();
    wf.state_changed_at = crate::now_ms() - 7 * hour;
    s.insert(&wf).unwrap();

    let stalls = sweep_stalled(&s, crate::now_ms() + hour, 6 * hour);
    assert_eq!(stalls.len(), 1);
    let t = crate::now_ms();
    let lines: Vec<crate::board::JournalLine> = stalls
        .into_iter()
        .map(|n| crate::board::JournalLine {
            t,
            agent: n.agent,
            line: n.line,
        })
        .collect();
    {
        let mut b = shared.write().await;
        b.journal =
            crate::board::merge_journal(&b.journal, &lines, crate::board::JOURNAL_BOARD_CAP);
    }
    let b = shared.read().await;
    assert!(
        b.journal.iter().any(|l| l.line == stall_line("w1228")),
        "the stall speaks in F3: {:?}",
        b.journal
    );
}

#[tokio::test]
async fn the_offline_stall_is_not_re_announced_when_the_link_returns() {
    // The rejoin seam, lived at wave 1230: the offline branch speaks the
    // stall into the journal (`workflow w stalled`) — and at rejoin the
    // edge detector saw an unremembered end and spoke it AGAIN under the
    // verdict grammar (`workflow w ended stalled`), against ONE store
    // transition. The sweep's own verdict rides its own carrier, so the
    // once-only law (983/1016) must cover it: remember the stall and the
    // detector stays silent — across a rejoin AND in the online pass
    // itself (same disease: the tick's events carry `stall_line`, the
    // detector speaks `end_line`, the twin-guard compares words and
    // misses).
    let hour = 60 * 60 * 1000;
    let s = tmp_store("stall-once");
    let mut wf = wf_all(&[]);
    wf.name = "once".into();
    wf.state_changed_at = crate::now_ms() - 7 * hour;
    s.insert(&wf).unwrap();

    let mut ends_seen = EndsSeen::new();

    // Offline leg: the sweep speaks (the carrier), then the offline
    // branch remembers its own verdict.
    let stalls = sweep_stalled(&s, crate::now_ms() + hour, 6 * hour);
    assert_eq!(stalls.len(), 1, "the sweep speaks the stall: {stalls:?}");
    remember_own_stalls(&s, &mut ends_seen);

    // Rejoin leg: the edge detector's pass over the same store — the
    // verdict is history now, not news.
    let spoken = vec![stall_line("once")];
    let rejoin = foreign_end_notes(&s, &mut ends_seen, &spoken);
    assert!(
        rejoin.is_empty(),
        "a stall the sweep already spoke is not re-announced: {rejoin:?}"
    );

    // Online leg, same disease at the same root: the tick's events carry
    // the stall line, then the pass remembers before the detector looks.
    let mut wf2 = wf_all(&[]);
    wf2.id = "w2".into();
    wf2.name = "online-once".into();
    wf2.state_changed_at = crate::now_ms() - 7 * hour;
    s.insert(&wf2).unwrap();
    let events = sweep_stalled(&s, crate::now_ms() + 2 * hour, 6 * hour);
    assert_eq!(events.len(), 1, "the online sweep speaks too: {events:?}");
    let mut spoken: Vec<String> = events.iter().map(|e| e.line.clone()).collect();
    spoken.extend(std::iter::once(stall_line("once")));
    remember_own_stalls(&s, &mut ends_seen);
    let notes = foreign_end_notes(&s, &mut ends_seen, &spoken);
    assert!(
        notes.is_empty(),
        "an online stall speaks once — through its own event: {notes:?}"
    );

    // The filter stays honest: a FOREIGN end (an operator's cancel while
    // we were between passes) is not a stall — it still speaks (1016).
    let mut wf3 = wf_all(&[]);
    wf3.id = "w3".into();
    wf3.name = "cancelled".into();
    wf3.state = "ended:cancelled".into();
    wf3.state_changed_at = crate::now_ms();
    s.insert(&wf3).unwrap();
    let foreign = foreign_end_notes(&s, &mut ends_seen, &spoken);
    assert_eq!(foreign.len(), 1, "the foreign verdict speaks: {foreign:?}");
    assert_eq!(
        foreign[0].line,
        end_line("cancelled", "cancelled"),
        "the verdict grammar for ends this console did not cause"
    );
}

// --- the offline park (BACKLOG #46, option б slice) ------------------
//
// A gated arm with NO sources is vacuously met — a store fact, not a
// wire fact. The offline branch parks it with the online park's own
// words: the `!! 1 needs you` badge speaks without the network.

#[tokio::test]
async fn the_offline_park_parks_a_vacuous_gate_with_the_online_words() {
    let s = tmp_store("offline-park");
    let mut wf = wf_all(&[]);
    wf.name = "gated".into();
    wf.require_gate = true;
    wf.sources = Vec::new();
    s.insert(&wf).unwrap();

    let notes = park_vacuous_offline(&s);
    assert_eq!(notes.len(), 1, "one vacuous gate parks: {notes:?}");
    assert_eq!(notes[0].agent, None);
    let reason = "no sources — the join is vacuously met: approve to dispatch";
    assert_eq!(notes[0].line, park_line("gated", reason));
    let row = s.get("w1").unwrap().unwrap();
    assert_eq!(
        row.state_of(),
        Some(WfState::NeedsHuman {
            reason: reason.into()
        })
    );
    assert_eq!(row.note.as_deref(), Some(reason), "the park's own words");

    // Idempotent: parked rows are never re-parked (needs_human skips).
    let again = park_vacuous_offline(&s);
    assert!(again.is_empty(), "the park speaks once: {again:?}");
}

#[tokio::test]
async fn the_offline_park_never_touches_sourced_ungated_or_fired_rows() {
    // The wire's judgments stay the wire's: a join over sources waits for
    // the room's word on its sources, an ungated arm's FIRE is a
    // dispatch, and a row past its gate (fired) is not re-judged here.
    let s = tmp_store("offline-park-skip");
    let mut sourced = wf_all(&[("a", "t1")]);
    sourced.id = "w-src".into();
    sourced.require_gate = true;
    s.insert(&sourced).unwrap();
    let mut ungated = wf_all(&[]);
    ungated.id = "w-free".into();
    ungated.name = "free".into();
    ungated.require_gate = false;
    s.insert(&ungated).unwrap();
    let mut fired = wf_all(&[]);
    fired.id = "w-fired".into();
    fired.name = "gone".into();
    fired.require_gate = true;
    fired.state = "fired:x".into();
    s.insert(&fired).unwrap();

    let notes = park_vacuous_offline(&s);
    assert!(notes.is_empty(), "nothing parks: {notes:?}");
    assert_eq!(state(&s, "w-src").await, WfState::Armed);
    assert_eq!(state(&s, "w-free").await, WfState::Armed);
    assert_eq!(state(&s, "w-fired").await, WfState::Fired);
}

#[tokio::test]
async fn the_offline_park_parks_a_wake_gated_row_the_gate_still_holds() {
    // The §5 invariant, offline too: the deadline is a loophole for the
    // JOIN, never for the HUMAN — a gated vacuous arm parks even with a
    // wake deadline set (the online receipt already promised "parks now
    // (no sources) — the deadline won't fire it").
    let s = tmp_store("offline-park-wake");
    let mut wf = wf_all(&[]);
    wf.name = "wakegate".into();
    wf.require_gate = true;
    wf.wake_at = Some(crate::now_ms() + 60_000);
    s.insert(&wf).unwrap();

    let notes = park_vacuous_offline(&s);
    assert_eq!(notes.len(), 1, "the gate parks: {notes:?}");
    assert_eq!(
        state(&s, "w1").await,
        WfState::NeedsHuman {
            reason: "no sources — the join is vacuously met: approve to dispatch".into()
        },
        "the deadline never fires a human's gate"
    );
}

#[tokio::test]
async fn a_fired_row_carries_the_hosts_word_for_the_task() {
    // The wave-735 live find: the companion SERIALIZES a host's
    // dialogs — a plain `fired` read as stuck while the task sat
    // queued behind another. The poll now writes the host's own word
    // onto the row: running (the dispatch starts it), queued (the
    // serialized flip), and the next dispatch clears it.
    let s = tmp_store("firedword-engine");
    let mut wf = wf_all(&[]);
    wf.dst_agent = "local".into();
    s.insert(&wf).unwrap();
    let mut fleet = FakeFleet::default();

    // armed → fired: the dispatch starts the task Running in the fake.
    tick(&s, &fleet, "drover").await;
    assert_eq!(state(&s, "w1").await, WfState::Fired);
    let fired_id = s.get("w1").unwrap().unwrap().fired_task.clone().unwrap();

    // The first poll sees Running — the word rides the row.
    tick(&s, &fleet, "drover").await;
    assert_eq!(
        s.get("w1").unwrap().unwrap().fired_task_status.as_deref(),
        Some("running"),
        "the poll's word rides the row"
    );

    // The serialized host flips the task to queued — the word follows.
    fleet.finish("local", &fired_id, TaskStatus::Queued);
    tick(&s, &fleet, "drover").await;
    assert_eq!(
        s.get("w1").unwrap().unwrap().fired_task_status.as_deref(),
        Some("queued"),
        "queued is a state the operator must see"
    );

    // The task finishes → the workflow ends (the stale word stays on
    // the row but no renderer reads it on a terminal state).
    fleet.finish("local", &fired_id, TaskStatus::Done);
    tick(&s, &fleet, "drover").await;
    assert_eq!(
        state(&s, "w1").await,
        WfState::Ended {
            ending: Ending::Done
        }
    );
}

#[tokio::test]
async fn a_restarted_store_drives_the_tick() {
    // The restart-continues claim, engine-side: the workflow is armed
    // by process ONE, the process dies, process TWO loads the same db
    // and the very first tick carries the workflow forward (the store
    // is the source of truth, not memory).
    let dir = std::env::temp_dir().join(format!(
        "drover-restart-tick-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let path = dir.join("w.db");
    {
        let s = crate::store::Store::load(path.clone());
        let mut wf = wf_all(&[("a", "t1")]);
        wf.state = "armed".into();
        s.insert(&wf).unwrap();
    } // process ONE dies
      // Process TWO: a fresh Store on the same path, the first tick.
    let s = crate::store::Store::load(path);
    let fleet = FakeFleet::with_task("a", "t1", TaskStatus::Done, "src ok");
    tick(&s, &fleet, "drover").await;
    assert_eq!(
        state(&s, "w1").await,
        WfState::Fired,
        "the restart continues"
    );
    assert_eq!(fleet.dispatched.lock().unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn pure_timer_holds_until_the_deadline() {
    // The AGENTS.md promise: empty sources + wake_in = a PURE TIMER —
    // arm now, dispatch AT the deadline. The pre-fix code dispatched
    // instantly (the empty join is vacuously met, the wake check never
    // ran for the empty-sources early return).
    let s = tmp_store("pure-timer");
    let mut wf = wf_all(&[]);
    wf.require_gate = false;
    wf.wake_at = Some(crate::now_ms() + 60_000);
    s.insert(&wf).unwrap();
    let fleet = FakeFleet::default();
    let mut cd = DeliveryCooldown::default();

    // Before the deadline: the timer HOLDS — armed, nothing dispatched.
    tick_at(
        &s,
        &fleet,
        "drover",
        crate::now_ms(),
        6 * 60 * 60 * 1000,
        &mut cd,
    )
    .await;
    assert_eq!(state(&s, "w1").await, WfState::Armed);
    assert!(
        fleet.dispatched.lock().unwrap().is_empty(),
        "the timer must not dispatch early"
    );

    // After the deadline: the pure timer fires.
    tick_at(
        &s,
        &fleet,
        "drover",
        crate::now_ms() + 61_000,
        6 * 60 * 60 * 1000,
        &mut cd,
    )
    .await;
    assert_eq!(state(&s, "w1").await, WfState::Fired);
    assert_eq!(fleet.dispatched.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn gated_pure_timer_parks_and_the_wake_never_bypasses_the_gate() {
    // The human gate holds even against the wake deadline: a gated
    // pure timer parks and waits for the person (the stall exemption's
    // sibling — the deadline is the operator's escape hatch for the
    // JOIN, not for the HUMAN).
    let s = tmp_store("gated-timer");
    let mut wf = wf_all(&[]);
    wf.require_gate = true;
    wf.wake_at = Some(crate::now_ms() - 1000); // already past
    s.insert(&wf).unwrap();
    let fleet = FakeFleet::default();
    tick_at(
        &s,
        &fleet,
        "drover",
        crate::now_ms() + 5_000,
        6 * 60 * 60 * 1000,
        &mut DeliveryCooldown::default(),
    )
    .await;
    assert!(
        matches!(state(&s, "w1").await, WfState::NeedsHuman { .. }),
        "the gate holds: needs_human, never fired by the timer"
    );
    assert!(fleet.dispatched.lock().unwrap().is_empty());
}

#[tokio::test]
async fn envelope_delivers_and_collects_the_reply() {
    let s = tmp_store("envelope");
    let env = s
        .queue_envelope("web-2", "review", "take another look", "drover-test")
        .unwrap();
    assert_eq!(s.queued_envelopes().unwrap().len(), 1);
    assert!(s.envelopes().unwrap()[0].is_queued());

    let fleet = FakeFleet::default();
    tick(&s, &fleet, "drover").await; // delivery tick
    let delivered = s.envelopes().unwrap();
    assert_eq!(delivered[0].state, "delivered");
    let task_id = delivered[0].task_id.clone().unwrap();
    // The dispatch carries the message header + reply instruction.
    let prompt = fleet.dispatched.lock().unwrap()[0].1.clone();
    assert!(prompt.contains("[message"));
    assert!(prompt.contains("topic: review"));
    assert!(prompt.contains("take another look"));

    // The destination AI answers → the reply lands on the envelope.
    let mut fleet = fleet;
    fleet.finish("web-2", &task_id, TaskStatus::Done);
    fleet
        .tasks
        .lock()
        .unwrap()
        .get_mut(&("web-2".to_string(), task_id.clone()))
        .unwrap()
        .result = Some("looked again, LGTM".into());
    tick(&s, &fleet, "drover").await; // collect tick
    let replied = s.envelopes().unwrap();
    assert_eq!(replied[0].state, "replied");
    assert_eq!(replied[0].reply.as_deref(), Some("looked again, LGTM"));
    assert!(s.queued_envelopes().unwrap().is_empty());
    assert!(s.delivered_envelopes().unwrap().is_empty());
    // The whole exchange is in the run journal.
    let kinds: Vec<String> = s
        .events(&env.id)
        .unwrap()
        .iter()
        .map(|e| e.kind.clone())
        .collect();
    assert_eq!(kinds, vec!["message", "message", "message"]);
}

// === the wave-898 withdraw race ========================================

/// The live find, pinned: the delivery's bounded attempt stands in the
/// wire up to PROBE_TIMEOUT, and the operator withdraws the letter
/// meanwhile. A delivered stamp onto the withdrawn envelope would
/// RESURRECT the delivery under a ✗ verdict — the envelope's CURRENT
/// state judges, and the late acceptance speaks honestly instead.
#[tokio::test]
async fn a_withdrawn_envelope_takes_no_delivered_stamp() {
    let s = tmp_store("env-race-d");
    let env = s
        .queue_envelope("web-2", "race", "letter", "drover-test")
        .unwrap();
    let fleet = GatedDispatchFleet::new(true);
    let gate = fleet.gate.clone();
    let started = fleet.started.clone();
    let store = std::sync::Arc::new(s);
    let handle = {
        let store = store.clone();
        tokio::spawn(async move { tick(&store, &fleet, "drover").await })
    };
    while !started.load(std::sync::atomic::Ordering::Relaxed) {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    // The withdraw lands while the attempt is in the wire.
    store
        .set_envelope_failed(&env.id, "withdrawn by operator")
        .unwrap();
    gate.notify_one();
    handle.await.unwrap();
    let e = &store.envelopes().unwrap()[0];
    assert_eq!(e.state, "failed", "the withdraw verdict stands");
    assert_eq!(e.reply.as_deref(), Some("withdrawn by operator"));
    assert_eq!(
        e.task_id, None,
        "a withdrawn letter never grows a delivered task id"
    );
    let details: Vec<String> = store
        .events(&env.id)
        .unwrap()
        .into_iter()
        .map(|ev| ev.detail)
        .collect();
    assert!(
        details
            .iter()
            .any(|d| d.contains("the withdraw lost the race")),
        "the late acceptance speaks honestly, got {details:?}"
    );
    assert!(
        !details.iter().any(|d| d.contains("delivered → task")),
        "the trail never resurrects a delivery, got {details:?}"
    );
}

/// The other half of the race: the attempt FAILS after the withdraw —
/// the trail must not end with "delivery retry: …" (a promise nothing
/// keeps); the last word stays the withdraw.
#[tokio::test]
async fn a_withdrawn_envelope_trail_does_not_end_retrying() {
    let s = tmp_store("env-race-t");
    let env = s
        .queue_envelope("web-2", "race", "letter", "drover-test")
        .unwrap();
    let fleet = GatedDispatchFleet::new(false);
    let gate = fleet.gate.clone();
    let started = fleet.started.clone();
    let store = std::sync::Arc::new(s);
    let handle = {
        let store = store.clone();
        tokio::spawn(async move { tick(&store, &fleet, "drover").await })
    };
    while !started.load(std::sync::atomic::Ordering::Relaxed) {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    store
        .set_envelope_failed(&env.id, "withdrawn by operator")
        .unwrap();
    gate.notify_one();
    handle.await.unwrap();
    let details: Vec<String> = store
        .events(&env.id)
        .unwrap()
        .into_iter()
        .map(|ev| ev.detail)
        .collect();
    assert!(
        !details.iter().any(|d| d.contains("delivery retry")),
        "a withdrawn letter's trail never promises a retry, got {details:?}"
    );
    assert!(
        !details
            .iter()
            .any(|d| d.contains("delivery timed out — the host is slow; retrying")),
        "the timeout words are for queued letters only, got {details:?}"
    );
    assert_eq!(
        details.last().map(String::as_str),
        Some("failed: withdrawn by operator"),
        "the trail ends with the withdraw, got {details:?}"
    );
}

/// The reply-side race, pinned (the 964 wave, the dispatch-side 898
/// twin): the probe stands in the wire (up to PROBE_TIMEOUT against a
/// real host) while the operator withdraws the letter; the gate then
/// opens with a DONE task. The late answer must not flip the ✗ verdict
/// to ✓ — the withdraw verdict stands, and the answer speaks as a
/// journal EVENT (the evidence trail), not as a transition.
#[tokio::test]
async fn an_answer_in_the_wire_never_rewrites_a_withdrawn_verdict() {
    let s = tmp_store("env-race-r");
    let env = s
        .queue_envelope("web-2", "race", "letter", "drover-test")
        .unwrap();
    let fleet = GatedProbeFleet::new();
    let gate = fleet.gate.clone();
    let probing = fleet.probing.clone();
    let store = std::sync::Arc::new(s);
    let handle = {
        let store = store.clone();
        tokio::spawn(async move { tick(&store, &fleet, "drover").await })
    };
    // The first tick delivers (the dispatch returns at once) and then
    // stands in the probe's wire call.
    while !probing.load(std::sync::atomic::Ordering::Relaxed) {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    // The withdraw lands while the answer stands in the wire.
    store
        .set_envelope_failed(&env.id, "withdrawn by operator")
        .unwrap();
    gate.notify_one();
    handle.await.unwrap();
    let e = &store.envelopes().unwrap()[0];
    assert_eq!(e.state, "failed", "the withdraw verdict stands");
    assert_eq!(
        e.reply.as_deref(),
        Some("withdrawn by operator"),
        "the WHY survives the late answer"
    );
    assert_eq!(
        e.task_id.as_deref(),
        Some("8a2f11cc-0000-4000-8000-000000000002"),
        "the delivery's history stays"
    );
    let details: Vec<String> = store
        .events(&env.id)
        .unwrap()
        .into_iter()
        .map(|ev| ev.detail)
        .collect();
    assert!(
        details
            .iter()
            .any(|d| d.contains("the task answered after its verdict")
                && d.contains("the late answer")),
        "the answer speaks as an event, got {details:?}"
    );
    assert!(
        !details.iter().any(|d| d.starts_with("reply:")),
        "no transition line about a verdict that stood, got {details:?}"
    );
}

// === the wave-968 collect-side silence ==================================

/// The live find, pinned (the 732 honesty on the COLLECT side): a
/// delivered letter whose host went unreachable probed SILENTLY
/// forever — the operator could not tell "the AI is thinking" from
/// "the host is gone and the answer is never coming". Now the silence
/// speaks, once per reason (the wave-81 dedup), and the retry (the
/// poll) continues.
#[tokio::test]
async fn an_unreachable_host_holding_an_answer_speaks_once() {
    let s = tmp_store("env-silence");
    let env = s
        .queue_envelope("web-2", "ask", "what's the status?", "drover-test")
        .unwrap();
    let fleet = FakeFleet::default();
    tick(&s, &fleet, "drover").await; // delivery tick
    assert_eq!(s.envelopes().unwrap()[0].state, "delivered");

    // The host goes down: two ticks of probes — the words land ONCE.
    tick(&s, &DeadProbeFleet, "drover").await;
    tick(&s, &DeadProbeFleet, "drover").await;
    let details: Vec<String> = s
        .events(&env.id)
        .unwrap()
        .into_iter()
        .map(|ev| ev.detail)
        .collect();
    let words = details
        .iter()
        .filter(|d| d.contains("the answer did not come from web-2"))
        .count();
    assert_eq!(words, 1, "one line per reason, got {details:?}");
    assert!(
        details
            .iter()
            .any(|d| d.contains("the answer did not come from web-2: not connected")),
        "the reason travels, got {details:?}"
    );
    assert_eq!(
        s.envelopes().unwrap()[0].state,
        "delivered",
        "the silence is words, not a verdict — the poll keeps trying"
    );
}

/// A changed reason is news again: the same silence with a new text
/// speaks once more (the wave-81 rule — identical retries are noise,
/// a new reason is a fact).
#[tokio::test]
async fn a_changed_silence_reason_speaks_again() {
    let s = tmp_store("env-silence-2");
    let env = s
        .queue_envelope("web-2", "ask", "still there?", "drover-test")
        .unwrap();
    let fleet = FakeFleet::default();
    tick(&s, &fleet, "drover").await; // delivery tick
    tick(&s, &FailingProbeFleet("not connected"), "drover").await;
    tick(&s, &FailingProbeFleet("the wire froze"), "drover").await;
    tick(&s, &FailingProbeFleet("the wire froze"), "drover").await;
    let details: Vec<String> = s
        .events(&env.id)
        .unwrap()
        .into_iter()
        .map(|ev| ev.detail)
        .collect();
    let words: Vec<&String> = details
        .iter()
        .filter(|d| d.contains("the answer did not come from web-2"))
        .collect();
    assert_eq!(
        words.len(),
        2,
        "one line per NEW reason, not per tick, got {details:?}"
    );
    assert!(
        words.iter().any(|d| d.contains(": not connected")),
        "the first reason, got {details:?}"
    );
    assert!(
        words.iter().any(|d| d.contains(": the wire froze")),
        "the changed reason speaks again, got {details:?}"
    );
}

/// The arc closes: when the answer finally lands (or the task dies),
/// the trail ends with the VERDICT — the silence words stay history,
/// never the last word.
#[tokio::test]
async fn the_answer_landing_closes_the_trail() {
    let s = tmp_store("env-silence-3");
    let env = s
        .queue_envelope("web-2", "ask", "what's the status?", "drover-test")
        .unwrap();
    let mut fleet = FakeFleet::default();
    tick(&s, &fleet, "drover").await; // delivery tick
    let task_id = s.envelopes().unwrap()[0].task_id.clone().unwrap();
    tick(&s, &DeadProbeFleet, "drover").await; // the host down: one line

    // The host returns and the AI answers.
    fleet.finish("web-2", &task_id, TaskStatus::Done);
    fleet
        .tasks
        .lock()
        .unwrap()
        .get_mut(&("web-2".to_string(), task_id.clone()))
        .unwrap()
        .result = Some("looked again, LGTM".into());
    tick(&s, &fleet, "drover").await;
    let e = &s.envelopes().unwrap()[0];
    assert_eq!(e.state, "replied");
    let details: Vec<String> = s
        .events(&env.id)
        .unwrap()
        .into_iter()
        .map(|ev| ev.detail)
        .collect();
    assert_eq!(
        details.last().map(String::as_str),
        Some("reply: looked again, LGTM"),
        "the verdict is the last word, got {details:?}"
    );
    assert_eq!(
        details
            .iter()
            .filter(|d| d.contains("the answer did not come from web-2"))
            .count(),
        1,
        "the silence stays exactly once in history, got {details:?}"
    );
}

/// The guard half of the wave (the 898 rule, collect-side twin): the
/// probe stands in the wire while the operator withdraws the letter;
/// the probe then dies UNREACHABLE — and the silence must not hang
/// words after a verdict that already stands. The trail ends with the
/// withdraw, never with a promise nothing keeps.
#[tokio::test]
async fn a_letter_withdrawn_mid_probe_carries_no_words_after_the_verdict() {
    let s = tmp_store("env-silence-race");
    let env = s
        .queue_envelope("web-2", "race", "letter", "drover-test")
        .unwrap();
    let fleet = GatedLostProbeFleet::new();
    let gate = fleet.gate.clone();
    let probing = fleet.probing.clone();
    let store = std::sync::Arc::new(s);
    let handle = {
        let store = store.clone();
        tokio::spawn(async move { tick(&store, &fleet, "drover").await })
    };
    // The first tick delivers and stands in the probe's wire call.
    while !probing.load(std::sync::atomic::Ordering::Relaxed) {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    // The withdraw lands while the probe stands in the wire.
    store
        .set_envelope_failed(&env.id, "withdrawn by operator")
        .unwrap();
    gate.notify_one();
    handle.await.unwrap();
    let details: Vec<String> = store
        .events(&env.id)
        .unwrap()
        .into_iter()
        .map(|ev| ev.detail)
        .collect();
    assert_eq!(
        details.last().map(String::as_str),
        Some("failed: withdrawn by operator"),
        "the verdict is the last word, got {details:?}"
    );
    assert!(
        !details.iter().any(|d| d.contains("still waiting")),
        "no silence words after a standing verdict, got {details:?}"
    );
}

/// A probe that fails with a CHOSEN reason (the changed-reason news).
struct FailingProbeFleet(&'static str);
impl Fleet for FailingProbeFleet {
    async fn task_get(&self, _a: &str, _t: &str) -> Result<Option<AutonomousTask>> {
        Err(anyhow::anyhow!(self.0))
    }
    async fn dispatch(&self, _a: &str, _p: &str, _i: Option<String>) -> Result<String> {
        Err(anyhow::anyhow!("nothing dispatches here"))
    }
    async fn exec(&self, _a: &str, _c: &str, _t: u64) -> Result<ExecOut> {
        Err(anyhow::anyhow!("nothing runs here"))
    }
    async fn task_cancel(&self, _a: &str, _t: &str) -> Result<()> {
        Err(anyhow::anyhow!("nothing cancels here"))
    }
}

// === the wave-969 armed-row witness =====================================

/// The armed carrier of the silence family, pinned: a workflow whose
/// source host is unreachable kept the bare progress note "waiting: 0/1
/// sources terminal" for up to the SIX-HOUR stall — the operator read
/// patience where a dead host stands (the poll cannot even ask). The
/// note carries the fact now, the way the fired carrier already spoke
/// it (`dst {agent} unreachable: {e}`).
#[tokio::test]
async fn an_armed_row_on_a_dead_source_host_says_so() {
    let s = tmp_store("armed-witness");
    s.insert(&wf_all(&[("web-2", "t-1")])).unwrap();
    tick(&s, &DeadProbeFleet, "drover").await;
    let row = s.get("w1").unwrap().unwrap();
    assert_eq!(
        state(&s, "w1").await,
        WfState::Armed,
        "words, not a verdict"
    );
    assert_eq!(
        row.note.as_deref(),
        Some("waiting: 0/1 sources terminal — src web-2 unreachable: not connected"),
        "the witness rides the progress note with the TRUE label — web-2 is a \
         source host, the fired carrier's `dst` label was a format copy (wave \
         1008), got {:+?}",
        row.note
    );
}

/// The other half: the host ANSWERED "no such task" — the source is
/// authoritatively absent (never existed, or gone), and "waiting" was
/// the wrong word for that too. The handle rides the note the short
/// way (the 811 currency).
#[tokio::test]
async fn a_vanished_source_says_not_found() {
    let s = tmp_store("armed-gone");
    s.insert(&wf_all(&[("web-2", "12345678-abcd-490")]))
        .unwrap();
    tick(&s, &PeerNotFoundFleet, "drover").await;
    let row = s.get("w1").unwrap().unwrap();
    assert_eq!(state(&s, "w1").await, WfState::Armed);
    assert_eq!(
        row.note.as_deref(),
        Some("waiting: 0/1 sources terminal — src web-2#12345678 not found on the host"),
        "the not-found fact rides the note, got {:+?}",
        row.note
    );
}

/// The healthy world is byte-stable: reachable sources that are simply
/// running keep the bare progress note — the witness never leaks into
/// a world where "waiting" is the truth.
#[tokio::test]
async fn the_healthy_progress_note_stays_byte_stable() {
    let s = tmp_store("armed-healthy");
    s.insert(&wf_all(&[("web-2", "t-1")])).unwrap();
    let fleet = FakeFleet::with_task("web-2", "t-1", TaskStatus::Running, "");
    tick(&s, &fleet, "drover").await;
    let row = s.get("w1").unwrap().unwrap();
    assert_eq!(state(&s, "w1").await, WfState::Armed);
    assert_eq!(
        row.note.as_deref(),
        Some("waiting: 0/1 sources terminal"),
        "a running source needs no witness, got {:+?}",
        row.note
    );
}

// === the short-token source resolution (the wave-1038 live find) ========

/// The console's id vocabulary is the id8 — notes, `drover log`,
/// transcript titles all speak `4fbd9df1` — but the wire matches FULL ids
/// exactly, so a free-typed short source probed Missing forever on a LIVE
/// task ("not found on the host", and with no wake deadline the wait had
/// no escape). The short token now resolves against the host's list: the
/// join releases exactly as it does for the full id, and the context the
/// follow-up carries keeps the OPERATOR's token.
#[tokio::test]
async fn a_short_source_token_resolves_and_the_join_releases() {
    let s = tmp_store("short-src");
    s.insert(&wf_all(&[("local", "4fbd9df1")])).unwrap();
    let full = "4fbd9df1-c461-4c9d-bc04-6a353e374da3";
    let fleet = FakeFleet::default();
    let mut t = task("", TaskStatus::Running);
    t.id = full.into();
    fleet
        .tasks
        .lock()
        .unwrap()
        .insert(("local".into(), full.into()), t);
    tick(&s, &fleet, "drover").await;
    assert_eq!(
        state(&s, "w1").await,
        WfState::Armed,
        "a live source holds the join — under its SHORT token now"
    );

    // The task ends → the join releases → the ungated workflow fires.
    let mut done = task("done work", TaskStatus::Done);
    done.id = full.into();
    fleet
        .tasks
        .lock()
        .unwrap()
        .insert(("local".into(), full.into()), done);
    tick(&s, &fleet, "drover").await;
    assert_eq!(state(&s, "w1").await, WfState::Fired, "the join released");
    let prompt = fleet.dispatched.lock().unwrap()[0].1.clone();
    assert!(
        prompt.contains("local#4fbd9df1 finished: done"),
        "the context speaks the operator's token, not the resolved uuid: {prompt}"
    );
}

/// A short token that names SEVERAL tasks is unclear — the honest word
/// rides the note and the join holds (never a silent first-pick).
#[tokio::test]
async fn an_ambiguous_short_source_speaks_and_stays_pending() {
    let s = tmp_store("short-ambig");
    s.insert(&wf_all(&[("local", "t1")])).unwrap();
    let fleet = FakeFleet::default();
    for id in ["t1", "t10"] {
        let mut t = task("", TaskStatus::Running);
        t.id = id.into();
        fleet
            .tasks
            .lock()
            .unwrap()
            .insert(("local".into(), id.into()), t);
    }
    tick(&s, &fleet, "drover").await;
    assert_eq!(state(&s, "w1").await, WfState::Armed);
    assert_eq!(
        fleet.dispatched.lock().unwrap().len(),
        0,
        "unclear id — nothing fires"
    );
    let row = s.get("w1").unwrap().unwrap();
    assert_eq!(
        row.note.as_deref(),
        Some("waiting: 0/1 sources terminal — src local#t1 names 2 tasks — name the full id"),
        "the ambiguity rides the witness, got {:+?}",
        row.note
    );
}

/// The approve path rides the SAME lookup: a gated workflow whose short
/// source went terminal parks at the gate, the human approves — and the
/// re-check must RESOLVE the token (not re-park forever on the exact
/// probe's Missing), firing like a full-id source does.
#[tokio::test]
async fn an_approved_short_source_fires_not_re_parks() {
    let s = tmp_store("short-approve");
    let mut wf = wf_all(&[("local", "4fbd9df1")]);
    wf.require_gate = true;
    s.insert(&wf).unwrap();
    let full = "4fbd9df1-c461-4c9d-bc04-6a353e374da3";
    let fleet = FakeFleet::default();
    let mut t = task("done work", TaskStatus::Done);
    t.id = full.into();
    fleet
        .tasks
        .lock()
        .unwrap()
        .insert(("local".into(), full.into()), t);

    tick(&s, &fleet, "drover").await;
    assert!(
        matches!(state(&s, "w1").await, WfState::NeedsHuman { .. }),
        "the join is met — parked at the gate under the short token"
    );
    assert!(s.approve("w1").unwrap());
    tick(&s, &fleet, "drover").await;
    assert_eq!(
        state(&s, "w1").await,
        WfState::Fired,
        "the approval survives the short token — never re-parked"
    );
    assert_eq!(fleet.dispatched.lock().unwrap().len(), 1);
}

// === the wave-1008 refused-source witness (the letters' honesty at the
// === READ carrier: the armed wait speaks the roster's proof) ==========

/// The refusal fleet for the armed wait: the roster refuses `drover`
/// (a send-only source host), the wire records every probe it is
/// spared, and dispatch succeeds (the wake escape must still fire).
struct RefusedSourceFleet {
    dispatched: Mutex<Vec<String>>,
    task_gets: Mutex<Vec<String>>,
    task_lists: Mutex<Vec<String>>,
}

impl RefusedSourceFleet {
    fn new() -> Self {
        Self {
            dispatched: Mutex::new(Vec::new()),
            task_gets: Mutex::new(Vec::new()),
            task_lists: Mutex::new(Vec::new()),
        }
    }
}

impl Fleet for RefusedSourceFleet {
    async fn task_get(&self, agent: &str, t: &str) -> Result<Option<AutonomousTask>> {
        self.task_gets.lock().unwrap().push(format!("{agent}#{t}"));
        Ok(None)
    }
    async fn task_list(&self, agent: &str) -> Result<Vec<AutonomousTask>> {
        self.task_lists.lock().unwrap().push(agent.into());
        Ok(Vec::new())
    }
    async fn delivery_refusal(&self, agent: &str) -> Option<String> {
        (agent == "drover").then(|| "drover is send-only (it runs nothing)".to_string())
    }
    async fn dispatch(&self, agent: &str, _p: &str, _i: Option<String>) -> Result<String> {
        let id = format!("ft-{}", self.dispatched.lock().unwrap().len() + 1);
        self.dispatched.lock().unwrap().push(agent.into());
        Ok(id)
    }
    async fn exec(&self, _a: &str, _c: &str, _t: u64) -> Result<ExecOut> {
        Err(anyhow::anyhow!("nothing runs here"))
    }
    async fn task_cancel(&self, _a: &str, _t: &str) -> Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn a_send_only_source_speaks_the_roster_s_words_and_skips_the_wire() {
    // The armed READ carrier (wave 1008): a source on a send-only host
    // can never answer a probe, but the WAIT is still the truth — the
    // host may rejoin command-capable, and the wake deadline keeps its
    // escape. So this is words, not a verdict: the witness says the
    // roster's proof, and the wire is never knocked for that source.
    let s = tmp_store("refused-source");
    s.insert(&wf_all(&[("drover", "t1")])).unwrap();
    let fleet = RefusedSourceFleet::new();

    tick(&s, &fleet, "drover").await;
    assert_eq!(
        state(&s, "w1").await,
        WfState::Armed,
        "a proven refusal on a source is words, not an ending"
    );
    let row = s.get("w1").unwrap().unwrap();
    assert_eq!(
        row.note.as_deref(),
        Some(
            "waiting: 0/1 sources terminal — src drover can never answer a probe: \
             drover is send-only (it runs nothing)"
        ),
        "the roster's proof rides the witness, got {:+?}",
        row.note
    );
    assert!(
        fleet.task_gets.lock().unwrap().is_empty(),
        "the wire is skipped for a proven send-only source"
    );
    assert!(
        fleet.dispatched.lock().unwrap().is_empty(),
        "an unmet join never dispatches"
    );
}

#[tokio::test]
async fn the_wake_loophole_survives_a_send_only_source() {
    // The §5 invariant at the read carrier: the deadline is a loophole
    // for the JOIN — a send-only source must not take it away. At the
    // deadline the workflow fires with the source as an explicit
    // timeout row, exactly like any other pending source.
    let s = tmp_store("refused-source-wake");
    let mut wf = wf_all(&[("drover", "t1")]);
    let now = crate::now_ms();
    wf.wake_at = Some(now + 60_000);
    s.insert(&wf).unwrap();
    let fleet = RefusedSourceFleet::new();

    tick_at(
        &s,
        &fleet,
        "drover",
        now,
        6 * 60 * 60 * 1000,
        &mut DeliveryCooldown::default(),
    )
    .await;
    assert_eq!(state(&s, "w1").await, WfState::Armed, "the wait holds");

    tick_at(
        &s,
        &fleet,
        "drover",
        now + 61_000,
        6 * 60 * 60 * 1000,
        &mut DeliveryCooldown::default(),
    )
    .await;
    assert_eq!(
        state(&s, "w1").await,
        WfState::Fired,
        "the deadline fires pending sources — a refusal changes nothing"
    );
    assert_eq!(
        fleet.dispatched.lock().unwrap().len(),
        1,
        "the fire happened once, on the dst"
    );
    assert!(
        s.events("w1").unwrap().iter().any(|e| e.kind == "wake"
            && e.detail
                .contains("deadline passed with 1/1 sources pending")),
        "the wake is journaled with the honest count: {:?}",
        s.events("w1").unwrap()
    );
    assert!(
        fleet.task_gets.lock().unwrap().is_empty(),
        "even the fire path never knocked the send-only source"
    );
}

#[tokio::test]
async fn an_unknown_source_host_stays_the_wire_s_judge() {
    // The contrast that keeps the refused witness honest: an UNKNOWN
    // host is not provable absence — the probe runs, and its miss
    // (missing/unreachable) keeps the 969 witnesses, not the refusal
    // one.
    let s = tmp_store("refused-contrast");
    s.insert(&wf_all(&[("ghost1008", "t1")])).unwrap();
    let fleet = RefusedSourceFleet::new(); // refusal only for "drover"

    tick(&s, &fleet, "drover").await;
    assert_eq!(state(&s, "w1").await, WfState::Armed);
    let row = s.get("w1").unwrap().unwrap();
    assert_eq!(
        row.note.as_deref(),
        Some("waiting: 0/1 sources terminal — src ghost1008#t1 not found on the host"),
        "an unknown host is probed, the miss speaks the 969 way, got {:+?}",
        row.note
    );
    assert_eq!(
        fleet.task_lists.lock().unwrap().len(),
        1,
        "the wire judged the unknown host — ONE bounded list call for the \
         short token (the same single-call verdict the exact probe had; no \
         flood amplification on a typo)"
    );
}

// === the wave-1009 stop carrier (the cancel sweep's letters' honesty) =

/// The refusal fleet for the stop carrier: the roster refuses `drover`,
/// task_cancel records every knock it is spared, and its errors never
/// read as the peer's not-found words (a refused stop is not a gone
/// task).
struct RefusedStopFleet {
    cancels: Mutex<Vec<String>>,
}

impl RefusedStopFleet {
    fn new() -> Self {
        Self {
            cancels: Mutex::new(Vec::new()),
        }
    }
}

impl Fleet for RefusedStopFleet {
    async fn task_get(&self, _a: &str, _t: &str) -> Result<Option<AutonomousTask>> {
        Ok(None)
    }
    async fn delivery_refusal(&self, agent: &str) -> Option<String> {
        (agent == "drover").then(|| "drover is send-only (it runs nothing)".to_string())
    }
    async fn dispatch(&self, _a: &str, _p: &str, _i: Option<String>) -> Result<String> {
        Err(anyhow::anyhow!("nothing dispatches here"))
    }
    async fn exec(&self, _a: &str, _c: &str, _t: u64) -> Result<ExecOut> {
        Err(anyhow::anyhow!("nothing runs here"))
    }
    async fn task_cancel(&self, agent: &str, task_id: &str) -> Result<()> {
        self.cancels
            .lock()
            .unwrap()
            .push(format!("{agent}#{task_id}"));
        Err(anyhow::anyhow!("nothing cancels here"))
    }
}

#[tokio::test]
async fn a_proven_send_only_dst_closes_the_stop_sweep_with_the_roster_s_words() {
    // The stop carrier (wave 1009): a cancelled workflow hands its STOP
    // to the dispatched task — but a roster-PROVEN send-only dst can
    // never receive it. The sweep closes its arc with the roster's
    // words (the same closure the not-found answer earns) instead of
    // knocking every tick forever; the words keep the 744 honesty —
    // the task KEEPS RUNNING there.
    let s = tmp_store("stop-refused");
    let mut wf = wf_all(&[]);
    wf.dst_agent = "drover".into();
    wf.state = "ended:cancelled".into();
    wf.fired_task = Some("cccc3333-20d8-47ba-88d3-3cdee39d8020".into());
    s.insert(&wf).unwrap();
    let fleet = RefusedStopFleet::new();

    tick(&s, &fleet, "drover").await;
    let ev = s.events(&wf.id).unwrap();
    let line = ev
        .iter()
        .find(|e| e.kind == "task-cancel")
        .expect("the sweep closed its arc")
        .detail
        .clone();
    assert!(
        line.contains("the stop can never land on drover"),
        "the closure names the dst: {line}"
    );
    assert!(
        line.contains("drover is send-only (it runs nothing)"),
        "the roster's words ride: {line}"
    );
    assert!(
        line.contains("the task keeps running there"),
        "the 744 honesty: the stop did not land, the task lives on: {line}"
    );
    assert!(
        fleet.cancels.lock().unwrap().is_empty(),
        "the wire is never knocked past a proven refusal"
    );

    // The arc is closed: the next tick adds nothing (the journal is
    // the dedup, the same marker the not-found closure uses).
    let before = s.events(&wf.id).unwrap().len();
    tick(&s, &fleet, "drover").await;
    assert_eq!(
        s.events(&wf.id).unwrap().len(),
        before,
        "a closed sweep does not knock again"
    );
}

#[tokio::test]
async fn an_unknown_dst_stays_the_stop_s_judge_the_retry_retries() {
    // The contrast that keeps the closure honest: an UNKNOWN host is
    // not provable impossibility — the stop attempt runs, its failure
    // rides the journal honestly, and the sweep keeps retrying (the
    // host may come back; the task may still be stopped).
    let s = tmp_store("stop-unknown");
    let mut wf = wf_all(&[]);
    wf.dst_agent = "ghost1009".into();
    wf.state = "ended:cancelled".into();
    wf.fired_task = Some("dddd4444-20d8-47ba-88d3-3cdee39d8020".into());
    s.insert(&wf).unwrap();
    let fleet = RefusedStopFleet::new(); // refusal only for "drover"

    tick(&s, &fleet, "drover").await;
    assert_eq!(
        fleet.cancels.lock().unwrap().len(),
        1,
        "the wire judged the unknown host"
    );
    let ev = s.events(&wf.id).unwrap();
    assert!(
        ev.iter().any(|e| e.kind == "task-cancel-failed"
            && e.detail.contains("the stop did not land on ghost1009")
            && e.detail.contains("retrying")),
        "the failure rides honestly and the retry continues: {ev:?}"
    );
    assert!(
        !ev.iter().any(|e| e.kind == "task-cancel"),
        "absence is not proof — the arc stays open"
    );
}

/// The channel discipline: the witness rides the NOTE (a status the
/// row overwrites every pass), not the journal — no event lines, no
/// flood (the 81 rule; the fired carrier speaks its unreachable the
/// same way).
#[tokio::test]
async fn the_witness_rides_the_note_not_the_journal() {
    let s = tmp_store("armed-quiet");
    s.insert(&wf_all(&[("web-2", "t-1")])).unwrap();
    tick(&s, &DeadProbeFleet, "drover").await;
    tick(&s, &DeadProbeFleet, "drover").await;
    let lines: Vec<String> = s
        .events("w1")
        .unwrap()
        .into_iter()
        .map(|ev| ev.detail)
        .collect();
    assert!(
        !lines.iter().any(|d| d.contains("unreachable")),
        "the note is the channel, the journal stays quiet, got {lines:?}"
    );
}

/// The stray-dispatch race, pinned (the 966 wave): the fire's dispatch
/// stands in the wire while the workflow is cancelled; the guarded
/// write then refuses — and the task it just created used to be
/// DROPPED (a warn, no id anywhere): it ran orphaned on the dst, its
/// spend real, unreachable by the cancel sweep (which hooks
/// `fired_task`, left NULL by the refused write). The stray gets its
/// stop at once and the journal carries both facts; no fire line is
/// spoken for a workflow whose verdict already stands.
#[tokio::test]
async fn a_fire_that_lost_the_verdict_race_kills_its_stray_task() {
    let s = tmp_store("fire-race");
    let mut wf = wf_all(&[]); // no sources: the timer IS the contract
    wf.require_gate = false;
    wf.wake_at = Some(crate::now_ms().saturating_sub(5_000)); // due now
    s.insert(&wf).unwrap();
    let fleet = GatedFireFleet::new();
    let gate = fleet.gate.clone();
    let in_dispatch = fleet.in_dispatch.clone();
    let cancelled = fleet.cancelled.clone();
    let store = std::sync::Arc::new(s);
    let handle = {
        let store = store.clone();
        tokio::spawn(async move { tick(&store, &fleet, "drover").await })
    };
    while !in_dispatch.load(std::sync::atomic::Ordering::Relaxed) {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    // The verdict lands while the dispatch stands in the wire.
    store.cancel("w1").unwrap();
    gate.notify_one();
    let notes = handle.await.unwrap();
    // The stray got its stop.
    assert_eq!(
        cancelled.lock().unwrap().as_slice(),
        [(
            "dst".to_string(),
            "8a2f11cc-0000-4000-8000-000000000003".to_string()
        )],
        "the stray task is cancelled, not dropped"
    );
    // The row keeps the operator's verdict and never grows a task id.
    let row = store.get("w1").unwrap().unwrap();
    assert_eq!(row.state, "ended:cancelled");
    assert_eq!(
        row.fired_task, None,
        "a refused fire never hooks the cancel sweep's handle"
    );
    // The journal carries the stray's both facts; the trail ends with
    // it (the last word is the honest one).
    let details: Vec<String> = store
        .events("w1")
        .unwrap()
        .into_iter()
        .map(|ev| ev.detail)
        .collect();
    assert!(
        details
            .iter()
            .any(|d| d.contains("the fire lost the verdict race")
                && d.contains("stray task 8a2f11cc")
                && d.contains("cancelled")),
        "the stray speaks its existence and its stop, got {details:?}"
    );
    assert_eq!(
        details.last().map(String::as_str),
        Some("the fire lost the verdict race — stray task 8a2f11cc on dst cancelled"),
        "the stray line closes the trail, got {details:?}"
    );
    // No fire line is spoken for a verdict that already stood.
    assert!(
        notes.iter().all(|n| !n.line.contains("fired · iter")),
        "a refused fire never announces itself: {:?}",
        notes.iter().map(|n| n.line.as_str()).collect::<Vec<_>>()
    );
}

/// The cancel sweep's words, held in a script (the 967 wave): each
/// task_cancel pops the next result — the sweep's honesty (a failed
/// stop SPEAKS) and its arc closure (a gone task never gets a second
/// knock) are the fix's whole point.
struct CancelScriptFleet {
    cancels: std::sync::Mutex<VecDeque<Result<(), anyhow::Error>>>,
    calls: std::sync::Mutex<Vec<(String, String)>>,
}

impl CancelScriptFleet {
    fn new(script: Vec<Result<(), anyhow::Error>>) -> Self {
        Self {
            cancels: std::sync::Mutex::new(script.into()),
            calls: std::sync::Mutex::new(Vec::new()),
        }
    }
}

impl Fleet for CancelScriptFleet {
    async fn task_get(&self, _a: &str, _t: &str) -> Result<Option<AutonomousTask>> {
        Ok(Some(task("p", TaskStatus::Running)))
    }
    async fn dispatch(&self, _a: &str, _p: &str, _i: Option<String>) -> Result<String> {
        Err(anyhow::anyhow!("nothing dispatches here"))
    }
    async fn exec(&self, _a: &str, _c: &str, _t: u64) -> Result<ExecOut> {
        Err(anyhow::anyhow!("nothing runs here"))
    }
    async fn task_cancel(&self, agent: &str, task_id: &str) -> Result<()> {
        self.calls
            .lock()
            .unwrap()
            .push((agent.to_string(), task_id.to_string()));
        self.cancels
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Ok(()))
    }
}

fn cancelled_fired_row(store: &Store, task: &str) {
    let mut wf = wf_all(&[]);
    wf.state = "fired".into();
    wf.fired_task = Some(task.to_string());
    store.insert(&wf).unwrap();
    store.cancel("w1").unwrap(); // the verdict stands; the handle stays
}

/// The live peer answers a stop for a MISSING task with its exact
/// not-found words (the 896 shape): the task is already gone —
/// finished or vanished — and there is nothing to stop. The arc CLOSES
/// (the kind the dedup reads): a gone task never gets a second knock.
#[tokio::test]
async fn a_stop_for_a_gone_task_closes_the_sweeps_arc() {
    let s = tmp_store("cancel-gone");
    let task = "8a2f11cc-0000-4000-8000-000000000004";
    cancelled_fired_row(&s, task);
    let fleet = CancelScriptFleet::new(vec![Err(anyhow::anyhow!(
        "a1b2c3d4-session: no autonomous task '{task}'"
    ))]);
    tick(&s, &fleet, "drover").await;
    let closure = s
        .events("w1")
        .unwrap()
        .into_iter()
        .find(|e| e.kind == "task-cancel")
        .expect("the closure journals under the dedup's kind");
    assert!(
        closure.detail.contains("nothing to stop") && closure.detail.contains("already gone"),
        "the closure speaks the fact: {:?}",
        closure.detail
    );
    // The arc is closed: the second tick makes no stop attempt at all.
    tick(&s, &fleet, "drover").await;
    assert_eq!(
        fleet.calls.lock().unwrap().len(),
        1,
        "a gone task never gets a second knock"
    );
}

/// A down host keeps the task running and the operator must hear that
/// (the 744 honesty): ONE line per NEW reason, deduped — the retry
/// continues (the failed kind is not the closure marker), and the
/// eventual success closes the trail with the success line.
#[tokio::test]
async fn a_failed_stop_speaks_once_per_reason_then_the_success_closes() {
    let s = tmp_store("cancel-retry");
    cancelled_fired_row(&s, "8a2f11cc-0000-4000-8000-000000000005");
    let fleet = CancelScriptFleet::new(vec![
        Err(anyhow::anyhow!("not connected")),
        Err(anyhow::anyhow!("not connected")), // the same reason → dedup
        Ok(()),
    ]);
    tick(&s, &fleet, "drover").await;
    tick(&s, &fleet, "drover").await;
    let failed: Vec<String> = s
        .events("w1")
        .unwrap()
        .into_iter()
        .filter(|e| e.kind == "task-cancel-failed")
        .map(|e| e.detail)
        .collect();
    assert_eq!(
        failed.len(),
        1,
        "the same reason speaks once, got {failed:?}"
    );
    assert!(
        failed[0].contains("the stop did not land on dst") && failed[0].contains("retrying"),
        "the failed stop speaks its fact: {failed:?}"
    );
    // The host heals: the stop lands and closes the trail.
    tick(&s, &fleet, "drover").await;
    let events = s.events("w1").unwrap();
    let ok = events
        .iter()
        .find(|e| e.kind == "task-cancel")
        .expect("the success journals");
    assert!(
        ok.detail.contains("cancelled task 8a2f11cc"),
        "{:?}",
        ok.detail
    );
    assert_eq!(
        events.last().unwrap().detail,
        ok.detail,
        "the trail ends with the success, got {:?}",
        events.last().unwrap().detail
    );
    assert_eq!(
        fleet.calls.lock().unwrap().len(),
        3,
        "every tick knocked while the verdict stood"
    );
}

#[tokio::test]
async fn failed_reply_fails_the_envelope_not_the_engine() {
    let s = tmp_store("envelope-fail");
    s.queue_envelope("web-2", "ask", "what's the status?", "drover-test")
        .unwrap();
    let mut fleet = FakeFleet::default();
    tick(&s, &fleet, "drover").await; // deliver
    let task_id = s.envelopes().unwrap()[0].task_id.clone().unwrap();
    fleet.finish("web-2", &task_id, TaskStatus::Failed);
    tick(&s, &fleet, "drover").await; // collect → failed
    assert_eq!(s.envelopes().unwrap()[0].state, "failed");
    // The engine itself is fine: a second queue still delivers next tick.
    s.queue_envelope("web-2", "retry", "now?", "drover-test")
        .unwrap();
    tick(&s, &fleet, "drover").await;
    // Newest first: the retry (delivered), then the failed ask.
    let states: Vec<String> = s
        .envelopes()
        .unwrap()
        .iter()
        .map(|e| e.state.clone())
        .collect();
    assert_eq!(states, vec!["delivered".to_string(), "failed".to_string()]);
}

// === P2 #9 dobór: workflow lifecycle events in the console journal =====

#[test]
fn lifecycle_line_formatters_are_human_readable() {
    assert_eq!(
        fire_line("ship", 1, 3, "abcd1234", "prod"),
        "workflow ship fired · iter 1/3 → abcd1234 on prod"
    );
    assert_eq!(
        re_fire_line("ship", 2, 3, "ef567890", "prod"),
        "workflow ship re-fired · iter 2/3 → ef567890 on prod"
    );
    assert_eq!(end_line("ship", "done"), "workflow ship ended done");
    assert_eq!(stall_line("ship"), "workflow ship stalled");
    // The park is the NEEDS YOU row (wave 879): the reason RIDES —
    // the honesty invariant ("no sources — vacuously met" is a park
    // reason an operator must be able to read).
    assert_eq!(
        park_line("ship", "no sources — vacuously met"),
        "workflow ship parked at gate: no sources — vacuously met"
    );
    assert_eq!(
        tick_error_line("ship", "boom"),
        "workflow ship tick error — boom"
    );
    // A long reason rides clipped (the journal row is ONE line).
    assert!(
        tick_error_line("ship", &"x".repeat(300)).contains("…(truncated)"),
        "a 300-char tick error clips, it does not swallow the row"
    );
    assert_eq!(short_id("0123456789abcdef"), "01234567");
    assert_eq!(short_id("short"), "short");
}

#[tokio::test]
async fn tick_reports_fire_and_end_for_a_gated_workflow() {
    let s = tmp_store("wf-journal");
    let mut wf = wf_all(&[("a", "t1")]);
    wf.name = "jr-test".into();
    wf.require_gate = true;
    s.insert(&wf).unwrap();
    let mut fleet = FakeFleet::with_task("a", "t1", TaskStatus::Done, "src ok");

    // Join met → parked at gate. The park IS a lifecycle event now
    // (wave 879: the NEEDS YOU was the one transition the journal was
    // silent about); SUBSEQUENT parked ticks stay silent — the note
    // rides the state transition (set_needs_human's bool), not the tick.
    let ev = tick(&s, &fleet, "drover").await;
    assert_eq!(ev.len(), 1, "the park speaks once");
    assert_eq!(
        ev[0].line,
        "workflow jr-test parked at gate: join met (1 source): approve to dispatch"
    );
    assert!(matches!(state(&s, "w1").await, WfState::NeedsHuman { .. }));
    let ev = tick(&s, &fleet, "drover").await;
    assert!(ev.is_empty(), "a parked RE-tick is silent");

    // Human approves → the fire event carries the task id + destination host.
    assert!(s.approve("w1").unwrap());
    let ev = tick(&s, &fleet, "drover").await;
    assert_eq!(ev.len(), 1, "approve → exactly one fire event");
    let fire = &ev[0];
    assert_eq!(fire.agent.as_deref(), Some("dst"));
    assert!(fire
        .line
        .starts_with("workflow jr-test fired · iter 1/1 → "));
    assert!(
        fire.line.ends_with(" on dst"),
        "task id names the host: {}",
        fire.line
    );

    // The follow-up finishes → the end event closes the journal row.
    let task_id = s.get("w1").unwrap().unwrap().fired_task.clone().unwrap();
    fleet.finish("dst", &task_id, TaskStatus::Done);
    let ev = tick(&s, &fleet, "drover").await;
    assert_eq!(
        ev,
        vec![WfNote {
            agent: Some("dst".into()),
            line: "workflow jr-test ended done".into(),
        }]
    );
    assert_eq!(
        state(&s, "w1").await,
        WfState::Ended {
            ending: Ending::Done
        }
    );
}

/// A tick error is not silent: the journal hears the reason ONCE per
/// new reason (the tick re-errors every pass — a line per tick would
/// flood it), and the row carries the full note. A success erases the
/// note (the store guard), so the next failure speaks from scratch.
/// A queued envelope to a dead destination retries every tick, but the
/// events journal records ONE retry (identical knocks dedupe — the
/// prune spares live references, so the flood would be unbounded).
#[tokio::test]
async fn delivery_retries_record_once_until_the_reason_changes() {
    let s = tmp_store("env-retry");
    let env = s.queue_envelope("ghost", "proof", "body", "me").unwrap();
    let fleet = DeadDstFleet::new();
    tick(&s, &fleet, "drover").await;
    tick(&s, &fleet, "drover").await;
    tick(&s, &fleet, "drover").await;
    let ev = s.events(&env.id).unwrap();
    assert_eq!(
        ev.len(),
        2,
        "queued + ONE retry across three ticks: {:?}",
        ev.iter().map(|e| e.detail.as_str()).collect::<Vec<_>>()
    );
    assert!(
        ev[1].detail.contains("delivery retry"),
        "the retry recorded"
    );
}

/// A TIMED-OUT delivery is not silent either (the wave-732 live find:
/// a letter to a slow host sat `queued` for minutes while its bounded
/// dispatches timed out, and the journal carried NOTHING — the
/// operator could not tell "queued" from "stuck"). The timeout branch
/// records ONE honest line, deduped like the Err branch; the cooldown
/// gates the knocks themselves.
#[tokio::test(start_paused = true)]
async fn a_timed_out_delivery_leaves_words() {
    use std::future::pending;
    struct SlowDst;
    impl Fleet for SlowDst {
        async fn task_get(&self, _a: &str, _t: &str) -> Result<Option<AutonomousTask>> {
            Ok(None)
        }
        async fn dispatch(&self, _a: &str, _p: &str, _i: Option<String>) -> Result<String> {
            pending::<()>().await; // the host never answers in probe time
            unreachable!()
        }
        async fn exec(&self, _a: &str, _c: &str, _t: u64) -> Result<ExecOut> {
            Err(anyhow::anyhow!("slow"))
        }
        async fn task_cancel(&self, _a: &str, _t: &str) -> Result<()> {
            Err(anyhow::anyhow!("slow"))
        }
    }

    let s = tmp_store("env-timeout");
    let env = s
        .queue_envelope("slow-host", "proof", "body", "me")
        .unwrap();
    let fleet = SlowDst;

    // Tick 1: the bounded dispatch times out (the paused clock
    // auto-advances past the probe bound) — the journal hears it.
    tick(&s, &fleet, "drover").await;
    // Tick 2 inside the cooldown: no knock at all, no second line.
    tick(&s, &fleet, "drover").await;
    let ev = s.events(&env.id).unwrap();
    assert_eq!(
        ev.len(),
        2,
        "queued + ONE timeout line: {:?}",
        ev.iter().map(|e| e.detail.as_str()).collect::<Vec<_>>()
    );
    assert!(
        ev[1].detail.contains("delivery timed out"),
        "the WHY is the words: {:?}",
        ev[1].detail
    );
    assert!(
        ev[1].detail.contains("slow"),
        "the line names the suspect (the slow host): {:?}",
        ev[1].detail
    );
}

/// A letter to a ROSTER-PROVABLE impossibility dies ONCE, before the
/// wire (the live probe: two letters to the send-only peer burned
/// 2×PROBE_TIMEOUT per 5 s tick — forever — and a 6 s wake deadline
/// fired ~17 s late; the journal said "the host is slow", a lie: the
/// host is CLOSED and the roster says so). Zero knocks, the row ✗
/// with the roster's words, and a deliverable host is untouched.
#[tokio::test]
async fn a_send_only_target_refuses_before_the_wire() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct RefusingFleet {
        knocks: AtomicUsize,
    }
    impl Fleet for RefusingFleet {
        async fn task_get(&self, _a: &str, t: &str) -> Result<Option<AutonomousTask>> {
            // The delivered letter's task answers DONE (the reply path).
            Ok((t == "task-delivered").then(|| task("the reply", TaskStatus::Done)))
        }
        async fn dispatch(&self, _a: &str, _p: &str, _i: Option<String>) -> Result<String> {
            self.knocks.fetch_add(1, Ordering::SeqCst);
            Ok("task-delivered".into())
        }
        async fn exec(&self, _a: &str, _c: &str, _t: u64) -> Result<ExecOut> {
            Err(anyhow::anyhow!("no exec"))
        }
        async fn task_cancel(&self, _a: &str, _t: &str) -> Result<()> {
            Err(anyhow::anyhow!("no cancel"))
        }
        async fn delivery_refusal(&self, agent: &str) -> Option<String> {
            (agent == "drover").then(|| "drover is send-only (it runs nothing)".to_string())
        }
    }

    let s = tmp_store("env-sendonly");
    let dead = s.queue_envelope("drover", "proof", "body", "me").unwrap();
    let live = s.queue_envelope("local", "proof", "body", "me").unwrap();
    let fleet = RefusingFleet {
        knocks: AtomicUsize::new(0),
    };
    tick(&s, &fleet, "drover").await;
    tick(&s, &fleet, "drover").await;
    assert_eq!(
        fleet.knocks.load(Ordering::SeqCst),
        1,
        "exactly one knock — the deliverable host's; the send-only target was never wired"
    );
    let envs = s.envelopes().unwrap();
    let dead_row = envs.iter().find(|e| e.id == dead.id).unwrap();
    assert_eq!(
        dead_row.state, "failed",
        "died once at the first tick, no eternal queue"
    );
    assert!(
        dead_row
            .reply
            .as_deref()
            .unwrap_or_default()
            .contains("send-only"),
        "the roster's words ride the row: {:?}",
        dead_row.reply
    );
    let live_row = envs.iter().find(|e| e.id == live.id).unwrap();
    assert_eq!(
        live_row.state, "replied",
        "a receiver runs its whole arc untouched"
    );
    assert_eq!(live_row.reply.as_deref(), Some("the reply"));
}

/// Cancelling a workflow is a STOP the dispatched task must feel:
/// the engine hands `TaskCancel` to the dst host exactly once (the
/// journal records it — the pass's dedup), so an `x`/`drover cancel`
/// never leaves an orphaned task burning the host's time.
/// The delivery cooldown: a failed destination is knocked ONCE, then
/// the envelope waits out the cooldown (the serial tick must not
/// starve behind frozen wire calls); the expiry lets the next knock
/// through.
/// A FROZEN dst cannot park the serial tick: the fire dispatch is
/// bounded by the probe timeout — the tick completes, the workflow
/// stays armed with the honest note, and the next tick retries.
#[tokio::test(start_paused = true)]
async fn a_frozen_dst_cannot_park_the_fire() {
    use std::future::pending;
    // start_paused: the dispatch below never resolves, so the runtime is
    // idle while the fire waits out PROBE_TIMEOUT — tokio auto-advances the
    // paused clock to the deadline and the bound passes in milliseconds.
    // As a plain #[tokio::test] this test paid the 10 s for real on every
    // gate run (the suite's wall time was exactly this test; found and
    // fixed wave 1221).
    struct FrozenDst;
    impl Fleet for FrozenDst {
        async fn task_get(&self, _a: &str, _t: &str) -> Result<Option<AutonomousTask>> {
            Ok(None)
        }
        async fn dispatch(&self, _a: &str, _p: &str, _i: Option<String>) -> Result<String> {
            pending::<()>().await; // never resolves — the wire is frozen
            unreachable!()
        }
        async fn exec(&self, _a: &str, _c: &str, _t: u64) -> Result<ExecOut> {
            Err(anyhow::anyhow!("frozen"))
        }
        async fn task_cancel(&self, _a: &str, _t: &str) -> Result<()> {
            Err(anyhow::anyhow!("frozen"))
        }
    }

    let s = tmp_store("fire-frozen");
    let mut wf = wf_all(&[]); // no sources, no gate → the fire at once
    wf.name = "frozen-fire".into();
    wf.dst_agent = "frozen-host".into();
    s.insert(&wf).unwrap();
    let fleet = FrozenDst;

    // The tick completes (the 10s bound auto-advances under the paused
    // clock) instead of parking forever.
    let ev = tick(&s, &fleet, "drover").await;
    let w = s.get("w1").unwrap().unwrap();
    assert_eq!(w.state, "armed", "the fire failed honestly — still armed");
    assert!(
        w.note
            .as_deref()
            .unwrap_or("")
            .contains("timed out (probe)"),
        "the note says WHY: {:?}",
        w.note
    );
    assert!(
        ev.iter().any(|n| n.line.contains("tick error")),
        "the tick error speaks once: {ev:?}"
    );
}

#[tokio::test]
async fn delivery_retries_respect_the_cooldown() {
    let s = tmp_store("env-cooldown");
    let env = s.queue_envelope("ghost", "proof", "body", "me").unwrap();
    let fleet = DeadDstFleet::new();
    let mut cd: DeliveryCooldown = DeliveryCooldown::default();

    // Tick 1: the knock happens, the failure sets the cooldown.
    tick_at(
        &s,
        &fleet,
        "drover",
        crate::now_ms(),
        STALL_AFTER_MS,
        &mut cd,
    )
    .await;
    assert_eq!(fleet.attempts.lock().unwrap().len(), 1, "the first knock");
    assert!(
        cd.contains_key(&env.id),
        "the failure arms the cooldown: {cd:?}"
    );

    // Tick 2 within the cooldown: SKIPPED — no wire call at all.
    tick_at(
        &s,
        &fleet,
        "drover",
        crate::now_ms(),
        STALL_AFTER_MS,
        &mut cd,
    )
    .await;
    assert_eq!(
        fleet.attempts.lock().unwrap().len(),
        1,
        "the cooldown silences the knock"
    );

    // The cooldown expires (the past): the next knock goes through.
    cd.insert(env.id.clone(), crate::now_ms() - 1_000);
    tick_at(
        &s,
        &fleet,
        "drover",
        crate::now_ms(),
        STALL_AFTER_MS,
        &mut cd,
    )
    .await;
    assert_eq!(
        fleet.attempts.lock().unwrap().len(),
        2,
        "the expiry lets the knock through"
    );
}

/// A FROZEN verify host cannot park the serial tick: the verify exec
/// is wire-bounded — under the paused clock the 610s bound fires
/// instantly; the workflow stays verifying with the honest note and
/// the next tick retries.
#[tokio::test(start_paused = true)]
async fn a_frozen_verify_host_cannot_park_the_tick() {
    let s = tmp_store("verify-frozen");
    let mut wf = wf_all(&[]); // fires at once
    wf.name = "frozen-verify".into();
    wf.verify = Some(crate::workflow::VerifyStep {
        agent: "frozen-verifier".into(),
        command: "cargo test".into(),
    });
    s.insert(&wf).unwrap();
    let mut fleet = FakeFleet::default().with_hanging_exec();

    // The fire happens; the follow-up finishes → the verify starts.
    tick(&s, &fleet, "drover").await;
    let task = s.get("w1").unwrap().unwrap().fired_task.clone().unwrap();
    fleet.finish("dst", &task, TaskStatus::Done);
    tick(&s, &fleet, "drover").await;
    assert!(matches!(state(&s, "w1").await, WfState::Verifying));

    // The verify exec NEVER answers — but the tick COMPLETES bounded
    // (the wire bound auto-fires under the paused clock), the state
    // stays verifying, and the note says WHY.
    tick(&s, &fleet, "drover").await;
    let w = s.get("w1").unwrap().unwrap();
    assert_eq!(w.state, "verifying", "the verify failed honestly");
    assert!(
        w.note.as_deref().unwrap_or("").contains("timed out (wire)"),
        "the note says WHY: {:?}",
        w.note
    );
}

#[tokio::test]
async fn a_cancelled_workflow_cancels_its_running_task_once() {
    let s = tmp_store("wf-task-cancel");
    let mut wf = wf_all(&[]); // no sources, no gate → fires at once
    wf.name = "stopme".into();
    s.insert(&wf).unwrap();
    // The follow-up carries a FULL uuid (the wire's currency), so the
    // journal-line pins below discriminate the handle from the id.
    let task = "cccc3333-20d8-47ba-88d3-3cdee39d8020";
    let fleet = FakeFleet::with_task(&wf.dst_agent, task, TaskStatus::Running, "working");
    assert!(s.set_fired(&wf.id, task, 1).unwrap());
    assert!(matches!(state(&s, "w1").await, WfState::Fired));

    // The human cancels the RUNNING workflow.
    assert!(s.cancel(&wf.id).unwrap());

    // The tick hands the STOP to the dispatched task.
    tick(&s, &fleet, "drover").await;
    assert_eq!(
        fleet.cancelled.lock().unwrap().as_slice(),
        &[(wf.dst_agent.clone(), task.to_string())],
        "the stop reaches the dispatched task"
    );
    let ev = s.events(&wf.id).unwrap();
    assert!(
        ev.iter().any(|e| e.kind == "task-cancel"),
        "the journal records the stop"
    );
    // The stop line speaks the handle currency (the 811 class): the
    // id8 opens `drover log <id8>`; the full uuid stays in fired_task.
    let cancel_line = ev
        .iter()
        .find(|e| e.kind == "task-cancel")
        .expect("the stop line")
        .detail
        .clone();
    assert!(
        cancel_line == format!("cancelled task {} on {}", short_id(task), wf.dst_agent),
        "the stop line speaks the handle: {cancel_line}"
    );
    assert!(
        !cancel_line.contains(task),
        "no full uuid in the stop line: {cancel_line}"
    );

    // The next tick does NOT re-cancel (the journal is the dedup).
    tick(&s, &fleet, "drover").await;
    assert_eq!(
        fleet.cancelled.lock().unwrap().len(),
        1,
        "one cancel, not a flood"
    );
}

#[tokio::test]
async fn a_tick_error_speaks_once_per_new_reason() {
    let s = tmp_store("wf-tick-error");
    let mut wf = wf_all(&[]); // no sources, no gate → dispatch at once
    wf.name = "dead-dst".into();
    wf.dst_agent = "ghost".into();
    s.insert(&wf).unwrap();
    let fleet = DeadDstFleet::new();

    // First tick: the dispatch fails — the journal hears the reason.
    let ev = tick(&s, &fleet, "drover").await;
    assert_eq!(ev.len(), 1, "the tick error speaks: {ev:?}");
    assert_eq!(ev[0].agent.as_deref(), Some("ghost"));
    assert!(
        ev[0].line.contains("tick error") && ev[0].line.contains("No matching agents"),
        "the reason rides: {}",
        ev[0].line
    );
    let w = s.get(wf.id.as_str()).unwrap().unwrap();
    assert!(
        w.note
            .as_deref()
            .unwrap_or("")
            .contains("tick error: ghost"),
        "the row carries the reason: {:?}",
        w.note
    );

    // Second tick, same reason — deduped.
    let ev = tick(&s, &fleet, "drover").await;
    assert!(ev.is_empty(), "the same reason is not repeated: {ev:?}");

    // The note changed (something wrote a different one) — the next
    // failure speaks again.
    s.set_note(wf.id.as_str(), "waiting: 0/1 sources").unwrap();
    let ev = tick(&s, &fleet, "drover").await;
    assert_eq!(ev.len(), 1, "a new reason speaks: {ev:?}");
}

#[tokio::test]
async fn tick_reports_a_stalled_workflow_without_a_host() {
    let s = tmp_store("wf-journal-stall");
    let mut wf = wf_all(&[("a", "t1")]); // waits on a source that never settles
    wf.name = "staller".into();
    wf.state_changed_at = 1; // injected clock, not wall time
    s.insert(&wf).unwrap();
    let fleet = FakeFleet::default(); // no task → stays armed

    // A tick that is well past the stall budget ends it stalled.
    let ev = tick_at(
        &s,
        &fleet,
        "drover",
        100_000_000,
        100,
        &mut DeliveryCooldown::default(),
    )
    .await;
    assert!(ev.iter().any(|n| n.line == "workflow staller stalled"));
    assert_eq!(
        state(&s, "w1").await,
        WfState::Ended {
            ending: Ending::Stalled
        }
    );
}

// ─── host diagnostics (wave 1157): the report's words ──────────────────

#[test]
fn diag_report_leads_with_the_wire_and_rides_the_body() {
    let out = ExecOut {
        exit_code: 0,
        stdout: " 09:41 up 2 days\nload average: 0.1\n".into(),
        stderr: String::new(),
    };
    let report = diag_report(&out, std::time::Duration::from_millis(41));
    assert!(
        report.starts_with("wire answered in 41 ms"),
        "the wire round-trip LEADS: {report}"
    );
    assert!(
        report.contains("load average: 0.1"),
        "the body rides: {report}"
    );
}

#[test]
fn diag_report_names_a_failing_probe_and_an_empty_answer() {
    let out = ExecOut {
        exit_code: 3,
        stdout: "   ".into(),
        stderr: String::new(),
    };
    let report = diag_report(&out, std::time::Duration::from_millis(9));
    assert!(
        report.contains("probe exited 3"),
        "a non-zero exit is named: {report}"
    );
    assert!(
        report.contains("answered with no output"),
        "an empty answer says so, never a blank modal: {report}"
    );
}

#[test]
fn the_diag_probe_reads_only_the_fleets_own_ra_session() {
    // The privacy pin (wave 1160): the tmux tail of the probe addresses the
    // fleet's dedicated `ra` session by its EXACT name (`=ra`) — never a
    // bare `tmux ls`, which on a remote companion would name the OWNER's
    // own sessions. The probe sees the socket the companion itself uses
    // for panes; the container the fleet owns is the container it shows.
    // LIST-WINDOWS, not list-panes: a pane target names the session's
    // CURRENT window only (the live find — a two-pane fleet showed one
    // line), while the agent's model is one WINDOW per pane.
    assert!(
        DIAG_SCRIPT.contains("list-windows -t =ra"),
        "the fleet-only filter rides: {DIAG_SCRIPT}"
    );
    assert!(
        !DIAG_SCRIPT.contains("tmux ls") && !DIAG_SCRIPT.contains("list-panes"),
        "a bare ls would leak the owner's sessions; a panes target lies: {DIAG_SCRIPT}"
    );
    assert!(
        DIAG_SCRIPT.contains("2>/dev/null"),
        "a host without the session leaves an honest gap, not an error"
    );
}
