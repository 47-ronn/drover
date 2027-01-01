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
pub(crate) struct FakeFleet {
    pub(crate) tasks: Mutex<BTreeMap<(String, String), AutonomousTask>>,
    pub(crate) dispatched: Mutex<Vec<(String, String)>>, // (agent, prompt)
    pub(crate) execs: Mutex<Vec<(String, String)>>,      // (agent, command)
    /// Each exec call pops its result; empty → exit 0.
    pub(crate) exec_results: Mutex<VecDeque<i32>>,
    pub(crate) cancelled: Mutex<Vec<(String, String)>>, // (agent, task_id)
    /// The exec NEVER answers (a frozen verify host) when set.
    pub(crate) hang_exec: bool,
    /// The exec answers only after this stall — a REAL verify command
    /// runs for seconds while the inline tick holds it (ms in tests).
    pub(crate) exec_stall_ms: u64,
}

use std::collections::VecDeque;

// === the tick cadence (BACKLOG #58) ====================================

/// The needs-you announce speaks the STORE's parked set as tags — the
/// pure half of the 1287 word: nothing parks, nothing is announced; one
/// parked row becomes the count plus its own id8+name row. The wire shell
/// (`announce_needs_you`) is the thin untestable half; this pin keeps the
/// vocabulary honest.
#[test]
fn the_needs_you_announce_speaks_the_parked_set() {
    let s = tmp_store("announce-needs");
    // An empty board announces nothing (absence is the proven zero).
    assert_eq!(desired_needs_tags(&s), Some(Vec::new()));
    // One parked workflow: the count tag + its own row.
    let mut wf = wf_all(&[]);
    wf.name = "needs word".into();
    s.insert(&wf).unwrap();
    s.set_needs_human(&wf.id, "gate").unwrap();
    let tags = desired_needs_tags(&s).expect("a healthy read proves the set");
    assert_eq!(
        tags,
        vec![
            "drover:needs-you=1".to_string(),
            format!("drover:parked={} needs word", wf.id),
        ],
        "id8 rides when the id is short, the name verbatim: {tags:?}"
    );
    // A second parked row raises the count — the grammar stands.
    let mut other = wf_all(&[]);
    other.name = "second".into();
    other.id = uuid::Uuid::new_v4().to_string();
    s.insert(&other).unwrap();
    s.set_needs_human(&other.id, "gate").unwrap();
    let tags = desired_needs_tags(&s).expect("a healthy read proves the set");
    assert_eq!(tags[0], "drover:needs-you=2", "the count moved: {tags:?}");
    assert_eq!(tags.len(), 3, "count + two parked rows");
}

/// The wave-1366 law: a blind read fabricates neither data nor the zero.
/// A failed listing makes `desired_needs_tags` None — the announce shell
/// announces nothing, so the ROOM keeps its last proven word instead of
/// retracting a live shout the store still holds. Red on the old form by
/// construction: the old `unwrap_or_default` fabricated the empty zero
/// and the announce cleared the room. The poison rides the 1364 face (a
/// corrupt column refuses the listing) — the two laws compose.
#[test]
fn a_blind_read_fabricates_no_zero_the_room_keeps_its_word() {
    // A FILE store: the poison rides a second connection (the store's own
    // handle stays private — the surgeon's path, not an API).
    let dir = std::env::temp_dir().join(format!("drover-blind-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let s = Store::load(dir.join("blind.db"));
    // The word is spoken while the read is healthy.
    let mut wf = wf_all(&[]);
    wf.name = "still parked".into();
    s.insert(&wf).unwrap();
    s.set_needs_human(&wf.id, "gate").unwrap();
    assert_eq!(
        desired_needs_tags(&s).expect("healthy"),
        vec![
            "drover:needs-you=1".to_string(),
            format!("drover:parked={} still parked", wf.id)
        ]
    );
    // The listing goes blind (the 1364 face: a corrupt column refuses).
    let poison = rusqlite::Connection::open(dir.join("blind.db")).unwrap();
    poison
        .execute(
            "UPDATE workflows SET sources = '[{\"agent\":' WHERE id = ?1",
            [&wf.id],
        )
        .unwrap();
    drop(poison);
    assert!(s.list().is_err(), "the listing refuses honestly");
    assert_eq!(
        desired_needs_tags(&s),
        None,
        "the blind mouth fabricates neither the set nor the zero"
    );
    // Healing returns the PROVEN set — the next diff speaks the truth.
    let heal = rusqlite::Connection::open(dir.join("blind.db")).unwrap();
    heal.execute(
        "UPDATE workflows SET sources = '[]' WHERE id = ?1",
        [&wf.id],
    )
    .unwrap();
    drop(heal);
    assert_eq!(
        desired_needs_tags(&s).expect("healed").len(),
        2,
        "the proven word rides again"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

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
pub(crate) struct DeadProbeFleet;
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

/// A silent host whose dispatch succeeds but whose task_get ALWAYS
/// errors with an unreachable word — the poll pacing's own witness:
/// delivery lands, the host freezes, and every later probe counts.
pub(crate) struct CountingSilentFleet {
    pub(crate) probes: std::sync::atomic::AtomicUsize,
}
impl CountingSilentFleet {
    pub(crate) fn new() -> Self {
        Self {
            probes: std::sync::atomic::AtomicUsize::new(0),
        }
    }
    pub(crate) fn probes(&self) -> usize {
        self.probes.load(std::sync::atomic::Ordering::SeqCst)
    }
}
impl Fleet for CountingSilentFleet {
    async fn task_get(&self, _a: &str, _t: &str) -> Result<Option<AutonomousTask>> {
        self.probes
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Err(anyhow::anyhow!(
            "fake-silent-host: the wire dropped the reply"
        ))
    }
    async fn task_list(&self, _a: &str) -> Result<Vec<AutonomousTask>> {
        Err(anyhow::anyhow!(
            "fake-silent-host: the wire dropped the reply"
        ))
    }
    async fn dispatch(&self, _a: &str, _p: &str, _i: Option<String>) -> Result<String> {
        Ok(format!("ft-{}", self.probes() + 1000))
    }
    async fn exec(&self, _a: &str, _c: &str, _t: u64) -> Result<ExecOut> {
        Err(anyhow::anyhow!("nothing runs here"))
    }
    async fn task_cancel(&self, _a: &str, _t: &str) -> Result<()> {
        Err(anyhow::anyhow!("nothing cancels here"))
    }
}

/// Two sources on two hosts (the #84 key-independence witness): the
/// `dead` host answers every probe with the wire's silence and counts;
/// the `live` host answers its task's true status and counts — until
/// the test flips it Done. `heal_dead` flips the dead host healthy
/// (the held-word's own witness: a successful probe must kill the word).
pub(crate) struct SplitHostFleet {
    dead_probes: std::sync::atomic::AtomicUsize,
    live_probes: std::sync::atomic::AtomicUsize,
    live_done: std::sync::atomic::AtomicBool,
    dead_ok: std::sync::atomic::AtomicBool,
    pub(crate) dispatched: Mutex<Vec<(String, String)>>,
}
impl SplitHostFleet {
    pub(crate) fn new() -> Self {
        Self {
            dead_probes: std::sync::atomic::AtomicUsize::new(0),
            live_probes: std::sync::atomic::AtomicUsize::new(0),
            live_done: std::sync::atomic::AtomicBool::new(false),
            dead_ok: std::sync::atomic::AtomicBool::new(false),
            dispatched: Mutex::new(Vec::new()),
        }
    }
    pub(crate) fn dead_probes(&self) -> usize {
        self.dead_probes.load(std::sync::atomic::Ordering::SeqCst)
    }
    pub(crate) fn live_probes(&self) -> usize {
        self.live_probes.load(std::sync::atomic::Ordering::SeqCst)
    }
    pub(crate) fn finish_live(&self) {
        self.live_done
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }
    pub(crate) fn heal_dead(&self) {
        self.dead_ok
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }
    /// Break the host again (the re-break witness: the word the recovery
    /// erased must ride again when the break returns).
    pub(crate) fn break_dead(&self) {
        self.dead_ok
            .store(false, std::sync::atomic::Ordering::SeqCst);
    }
}
impl Fleet for SplitHostFleet {
    async fn task_get(&self, agent: &str, _t: &str) -> Result<Option<AutonomousTask>> {
        if agent == "dead" {
            self.dead_probes
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if self.dead_ok.load(std::sync::atomic::Ordering::SeqCst) {
                return Ok(Some(task("healed output", TaskStatus::Running)));
            }
            return Err(anyhow::anyhow!(
                "fake-dead-host: the wire dropped the reply"
            ));
        }
        self.live_probes
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let status = if self.live_done.load(std::sync::atomic::Ordering::SeqCst) {
            TaskStatus::Done
        } else {
            TaskStatus::Running
        };
        Ok(Some(task("live output", status)))
    }
    async fn task_list(&self, agent: &str) -> Result<Vec<AutonomousTask>> {
        if agent == "dead" {
            return Err(anyhow::anyhow!(
                "fake-dead-host: the wire dropped the reply"
            ));
        }
        Ok(Vec::new())
    }
    async fn dispatch(&self, agent: &str, prompt: &str, _i: Option<String>) -> Result<String> {
        self.dispatched
            .lock()
            .unwrap()
            .push((agent.into(), prompt.into()));
        Ok("ft-split-0001".to_string())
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
pub(crate) struct PeerNotFoundFleet;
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
pub(crate) struct GatedDispatchFleet {
    pub(crate) gate: std::sync::Arc<tokio::sync::Notify>,
    pub(crate) started: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// What the dispatch resolves to when the gate opens.
    pub(crate) accept: bool,
}

impl GatedDispatchFleet {
    pub(crate) fn new(accept: bool) -> Self {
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
pub(crate) struct GatedProbeFleet {
    pub(crate) gate: std::sync::Arc<tokio::sync::Notify>,
    pub(crate) probing: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl GatedProbeFleet {
    pub(crate) fn new() -> Self {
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
pub(crate) struct GatedLostProbeFleet {
    pub(crate) gate: std::sync::Arc<tokio::sync::Notify>,
    pub(crate) probing: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl GatedLostProbeFleet {
    pub(crate) fn new() -> Self {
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
pub(crate) struct GatedFireFleet {
    pub(crate) gate: std::sync::Arc<tokio::sync::Notify>,
    pub(crate) in_dispatch: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub(crate) cancelled: std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>>,
}

impl GatedFireFleet {
    pub(crate) fn new() -> Self {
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
pub(crate) struct DeadDstFleet {
    pub(crate) attempts: std::sync::Mutex<Vec<String>>,
}
impl DeadDstFleet {
    pub(crate) fn new() -> Self {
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

/// Dispatch fails with a CHAINED error (outer context over the inner
/// cause) — the stand for the chain-carriage law (the 1299 class): a
/// store failure wraps its reason in context, and the tick's mouths
/// must carry the whole chain, not the bare outer word.
pub(crate) struct ChainedDispatchFleet;
impl ChainedDispatchFleet {
    pub(crate) fn new() -> Self {
        Self
    }
}
impl Fleet for ChainedDispatchFleet {
    async fn task_get(&self, _a: &str, _t: &str) -> Result<Option<AutonomousTask>> {
        Ok(None)
    }
    async fn dispatch(&self, agent: &str, _p: &str, _i: Option<String>) -> Result<String> {
        Err(anyhow::anyhow!("database is locked").context(format!("dispatch task to {agent}")))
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
    pub(crate) fn with_task(agent: &str, id: &str, status: TaskStatus, result: &str) -> Self {
        let f = Self::default();
        f.tasks
            .lock()
            .unwrap()
            .insert((agent.into(), id.into()), task(result, status));
        f
    }

    /// The verify exec NEVER answers (a frozen verify host).
    pub(crate) fn with_hanging_exec(mut self) -> Self {
        self.hang_exec = true;
        self
    }
    /// The verify exec answers only after a stall (a real command runs
    /// while the inline tick holds it — the 1040 display window).
    pub(crate) fn with_stalled_exec(mut self, ms: u64) -> Self {
        self.exec_stall_ms = ms;
        self
    }
    /// Complete a follow-up task (simulate the host finishing). Any
    /// status — also the mid-flight flip the serialized companion
    /// does (running → queued behind another dialog).
    pub(crate) fn finish(&mut self, agent: &str, id: &str, status: TaskStatus) {
        self.tasks
            .lock()
            .unwrap()
            .insert((agent.into(), id.into()), task("done work", status));
    }
}

pub(crate) fn task(result: &str, status: TaskStatus) -> AutonomousTask {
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

pub(crate) fn tmp_store(_tag: &str) -> Store {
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
    // The park-law ceiling (drover-tui freeze_tests wording): «instant»
    // means «not a multi-second park» — 3 s survives a loaded machine
    // (the 2026-12-22 compile storm) and still speaks a parked route red.
    assert!(
        t0.elapsed() < std::time::Duration::from_secs(3),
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

/// The scan's verdict words are ONE constructor for both mouths (wave
/// 1439): the journal note and the manual rescan's Ok reply read the same
/// fact, so the toast and the F3 row cannot disagree about what a scan
/// found. A failed scan is honest zero — the host answered with nothing.
#[test]
fn the_scan_verdict_words_are_one_constructor_for_both_mouths() {
    assert_eq!(
        super::scan_words(1, 200, 2),
        "scanned · 1 clis · 200 dialogs · 2 live",
        "the grammar the journal row has always spoken"
    );
    assert_eq!(
        super::scan_words(0, 0, 0),
        "scanned · 0 clis · 0 dialogs · 0 live",
        "a dead scan is honest zero, never a vanishing act"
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
pub(crate) fn silent_roster_agent(id: &str, name: &str) -> remote_agents_shared::AgentInfo {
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

pub(crate) fn wf_all(srcs: &[(&str, &str)]) -> Workflow {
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

pub(crate) async fn state(store: &Store, id: &str) -> WfState {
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
    assert_eq!(
        notes[0].line,
        "workflow w1016 ended cancelled — cancelled by operator"
    );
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
    let spoken = vec![super::end_line_why(
        "w1016c",
        "cancelled",
        "cancelled by operator",
    )];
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
    assert_eq!(
        notes[0].line,
        "workflow w1016d ended cancelled — cancelled by operator"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The birth half of the 1016 machine (the 1420 live observation): a
/// workflow armed OUTSIDE the console — the CLI's `arm`, a declared file —
/// speaks its birth once, in the board's arrow grammar, and never again.
#[test]
fn a_foreign_arm_speaks_once_and_only_once() {
    let s = tmp_store("foreign-arm-once");
    let mut wf = wf_all(&[]);
    wf.name = "w1422".into();
    s.insert(&wf).unwrap();
    let mut seen: ArmsSeen = ArmsSeen::new();
    let notes = foreign_arm_notes(&s, &mut seen);
    assert_eq!(notes.len(), 1, "the birth speaks once: {notes:?}");
    assert_eq!(notes[0].line, "workflow w1422 armed → dst");
    assert!(notes[0].agent.is_none(), "the operator's own column");
    // The next pass has the memory: the same life is not re-announced.
    assert!(foreign_arm_notes(&s, &mut seen).is_empty());
}

/// Boot history is not news for births either (the 983 rule): every row
/// alive at boot is seeded — the first pass is silent about them, while a
/// NEW arm after the boot speaks.
#[test]
fn boot_history_is_not_news_for_arms() {
    let s = tmp_store("foreign-arm-boot");
    let mut wf = wf_all(&[]);
    wf.name = "w1422b".into();
    s.insert(&wf).unwrap();
    let mut seen: ArmsSeen = ArmsSeen::new();
    seed_seen_arms(&s, &mut seen);
    assert!(foreign_arm_notes(&s, &mut seen).is_empty());
    // A later arm is still news: fresh id, fresh voice.
    let mut late = wf_all(&[]);
    late.name = "w1422b-late".into();
    late.id = "w1422b-late-id".into();
    s.insert(&late).unwrap();
    let notes = foreign_arm_notes(&s, &mut seen);
    assert_eq!(
        notes,
        vec![WfNote {
            agent: None,
            line: super::arm_line("w1422b-late", "dst"),
        }],
        "the late birth speaks: {notes:?}"
    );
}

/// Born-dead keeps its birth silent: a life armed and ended between two
/// passes never had an alive sighting — the verdict is the row's only
/// voice (the 983 born-dead rule). The end speaks, the arm does not —
/// the same store against BOTH diff halves, as the real passes read it.
#[test]
fn a_life_born_and_ended_between_passes_keeps_its_birth_silent() {
    let s = tmp_store("foreign-arm-born-dead");
    let mut wf = wf_all(&[]);
    wf.name = "w1422c".into();
    s.insert(&wf).unwrap();
    s.cancel(&wf.id).unwrap();
    let mut seen: ArmsSeen = ArmsSeen::new();
    let mut ends: EndsSeen = std::collections::HashMap::new();
    assert!(
        foreign_arm_notes(&s, &mut seen).is_empty(),
        "the birth had no alive sighting: silence"
    );
    let ends_notes = foreign_end_notes(&s, &mut ends, &[]);
    assert_eq!(
        ends_notes.len(),
        1,
        "the verdict is the row's only voice: {ends_notes:?}"
    );
    assert_eq!(
        ends_notes[0].line,
        "workflow w1422c ended cancelled — cancelled by operator"
    );
}

/// The prune's mercy, the births' half: a row gone from the store leaves
/// the memory (the retain), so a FRESH arm — a re-arm with the same name,
/// a new id — speaks its birth again. No word-guard: the same words are a
/// new life's honest voice (1418 — twins are legal), not a twin verdict.
#[test]
fn a_row_gone_from_the_store_leaves_the_memory_and_a_fresh_arm_speaks() {
    let s = tmp_store("foreign-arm-prune");
    let mut wf = wf_all(&[]);
    wf.name = "w1422d".into();
    s.insert(&wf).unwrap();
    let mut seen: ArmsSeen = ArmsSeen::new();
    assert_eq!(foreign_arm_notes(&s, &mut seen).len(), 1);
    // The life ends and the broom takes the row: the memory drops it.
    s.cancel(&wf.id).unwrap();
    s.clear_ended().unwrap();
    assert!(foreign_arm_notes(&s, &mut seen).is_empty());
    // The re-arm (same name, fresh id) speaks again — the journal's story
    // of the SECOND life starts at ITS birth.
    let mut re = wf_all(&[]);
    re.name = "w1422d".into();
    s.insert(&re).unwrap();
    let notes = foreign_arm_notes(&s, &mut seen);
    assert_eq!(notes.len(), 1, "the fresh id speaks: {notes:?}");
    assert_eq!(notes[0].line, "workflow w1422d armed → dst");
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
    assert_eq!(
        events[0].line,
        "workflow test ended blocked — source b#t2 failed: done work"
    );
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
        note.contains("verify failed after 2 iterations"),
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

// === the fire's knock pacing (BACKLOG #83, found live in 1398) ===========

/// A dst that refuses the first N dispatches with the wedged queue's own
/// word, then heals — and counts every knock that reached the wire.
pub(crate) struct WedgedThenHealedFleet {
    pub(crate) refuse_left: std::sync::atomic::AtomicUsize,
    pub(crate) knocks: std::sync::atomic::AtomicUsize,
}
impl WedgedThenHealedFleet {
    pub(crate) fn new(refuse_first: usize) -> Self {
        Self {
            refuse_left: std::sync::atomic::AtomicUsize::new(refuse_first),
            knocks: std::sync::atomic::AtomicUsize::new(0),
        }
    }
    pub(crate) fn knocks(&self) -> usize {
        self.knocks.load(std::sync::atomic::Ordering::SeqCst)
    }
}
impl Fleet for WedgedThenHealedFleet {
    async fn task_get(&self, _a: &str, _t: &str) -> Result<Option<AutonomousTask>> {
        Ok(None)
    }
    async fn task_list(&self, _a: &str) -> Result<Vec<AutonomousTask>> {
        Ok(Vec::new())
    }
    async fn dispatch(&self, _a: &str, _p: &str, _i: Option<String>) -> Result<String> {
        let n = self
            .knocks
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if self
            .refuse_left
            .fetch_sub(1, std::sync::atomic::Ordering::SeqCst)
            > 0
        {
            Err(anyhow::anyhow!(
                "fake-wedged-host: too many pending requests"
            ))
        } else {
            Ok(format!("ft-{}", n + 1))
        }
    }
    async fn exec(&self, _a: &str, _c: &str, _t: u64) -> Result<ExecOut> {
        Err(anyhow::anyhow!("nothing runs here"))
    }
    async fn task_cancel(&self, _a: &str, _t: &str) -> Result<()> {
        Err(anyhow::anyhow!("nothing cancels here"))
    }
}

/// THE pin: a failed fire knocked the host EVERY tick (~2 s) — against a
/// wedged host the retries THEMSELVES kept the queue saturated and the row
/// sat approved forever. The knock now waits the letters' own house
/// cooldown (`DELIVERY_RETRY_COOLDOWN_MS`) before it rides again: silent
/// inside the window (the row keeps the real error's note), knocking again
/// past it.
#[tokio::test]
async fn a_failed_fire_waits_the_house_cooldown_before_the_next_knock() {
    let s = tmp_store("fire-cooldown");
    let mut wf = wf_all(&[]); // vacuous join: an approved row fires at once
    wf.state = "approved".into();
    wf.dst_agent = "wedged".into();
    s.insert(&wf).unwrap();
    let fleet = WedgedThenHealedFleet::new(usize::MAX); // refuses forever
    let now = crate::now_ms();
    // ONE map across the ticks — the run loop's own shape (the pacing
    // lives in the loop, not in the tick).
    let mut cd = DeliveryCooldown::default();

    // Knock 1: the fire goes out and fails; the row stays approved with
    // the real error's words (the honest carrier, unchanged).
    tick_at(&s, &fleet, "drover", now, STALL_AFTER_MS, &mut cd).await;
    assert_eq!(fleet.knocks(), 1, "the first knock rides at once");
    assert_eq!(state(&s, "w1").await, WfState::Approved);
    let note = s.get("w1").unwrap().unwrap().note.unwrap_or_default();
    assert!(
        note.contains("too many pending requests"),
        "the row keeps the host's own error: {note}"
    );

    // Inside the window: NO knock — the wedged host gets its breath, the
    // row waits silently (the note does not flip to a pacing word).
    tick_at(&s, &fleet, "drover", now + 1_000, STALL_AFTER_MS, &mut cd).await;
    assert_eq!(
        fleet.knocks(),
        1,
        "the cooldown holds — the wedged host is not knocked again"
    );
    let note2 = s.get("w1").unwrap().unwrap().note.unwrap_or_default();
    assert_eq!(
        note2, note,
        "the silent wait does not overwrite the real error's words"
    );

    // Past the window: the knock rides again (the host may have healed).
    tick_at(
        &s,
        &fleet,
        "drover",
        now + DELIVERY_RETRY_COOLDOWN_MS + 1,
        STALL_AFTER_MS,
        &mut cd,
    )
    .await;
    assert_eq!(fleet.knocks(), 2, "past the cooldown the knock rides again");
}

/// The recovery arm: when the host answers, the fire goes through, the row
/// moves on, and the cooldown entry dies with the success — a later retry
/// (the verify loop's re-fire) never inherits a stale wait.
#[tokio::test]
async fn a_healed_host_fires_and_the_cooldown_dies_with_the_success() {
    let s = tmp_store("fire-cooldown-heal");
    let mut wf = wf_all(&[]);
    wf.state = "approved".into();
    wf.dst_agent = "wedged".into();
    s.insert(&wf).unwrap();
    let fleet = WedgedThenHealedFleet::new(1); // one refusal, then it heals
    let now = crate::now_ms();
    let mut cd = DeliveryCooldown::default();

    // Knock 1 fails — the pacing arms.
    tick_at(&s, &fleet, "drover", now, STALL_AFTER_MS, &mut cd).await;
    assert_eq!(fleet.knocks(), 1);
    assert!(cd.contains_key("w1"), "the failed fire arms the pacing");

    // The host healed: past the window the fire goes through and the row
    // moves to fired — the wait is spent, not kept.
    tick_at(
        &s,
        &fleet,
        "drover",
        now + DELIVERY_RETRY_COOLDOWN_MS + 1,
        STALL_AFTER_MS,
        &mut cd,
    )
    .await;
    assert_eq!(fleet.knocks(), 2, "the healed host took the knock");
    assert_eq!(state(&s, "w1").await, WfState::Fired);
    assert!(
        !cd.contains_key("w1"),
        "the success clears the wait — no stale pacing for the next leg"
    );
}

/// The letters' half of the pacing law (the fire's is pinned next door):
/// a failed delivery knocks the host ONCE, then waits the house
/// cooldown — silent inside the window, knocking again past it. ONE map
/// across the passes — the run loop's own shape: its only production
/// carrier holds the map for the whole process (wave 1400's find — a
/// map rebuilt per pass knocked the wedged host every ~2 s again, and
/// no tick-level pin could see it).
#[tokio::test]
async fn a_failed_letter_waits_the_house_cooldown_before_the_next_knock() {
    let s = tmp_store("letter-cooldown");
    s.queue_envelope("wedged", "w1400", "the letter's words", "drover")
        .unwrap();
    let fleet = WedgedThenHealedFleet::new(usize::MAX); // refuses forever, counts knocks
    let now = crate::now_ms();
    let mut cd = DeliveryCooldown::default();

    // Knock 1: the letter rides and fails; the envelope stays queued.
    tick_at(&s, &fleet, "drover", now, STALL_AFTER_MS, &mut cd).await;
    assert_eq!(fleet.knocks(), 1, "the first knock rides at once");
    let queued = s.queued_envelopes().unwrap();
    assert_eq!(queued.len(), 1, "a failed delivery stays queued");

    // Inside the window: no knock — the wedged host gets its breath.
    tick_at(&s, &fleet, "drover", now + 1_000, STALL_AFTER_MS, &mut cd).await;
    assert_eq!(fleet.knocks(), 1, "the cooldown holds between the passes");

    // Past the window: the knock rides again.
    tick_at(
        &s,
        &fleet,
        "drover",
        now + DELIVERY_RETRY_COOLDOWN_MS + 1,
        STALL_AFTER_MS,
        &mut cd,
    )
    .await;
    assert_eq!(
        fleet.knocks(),
        2,
        "past the cooldown the letter knocks again"
    );
}

/// The FIRED poll's half of the pacing law (the #83 family's third
/// carrier): a follow-up task on a host whose probe fails waits the
/// house window between probes — the serial tick stands in each frozen
/// probe, so a re-probe every pass slowed EVERY other row's pass. The
/// first poll rides at once; the note keeps the real error's words.
#[tokio::test]
async fn a_fired_poll_waits_the_house_window_before_the_next_probe() {
    let s = tmp_store("fired-poll-pacing");
    let mut wf = wf_all(&[]);
    wf.state = "approved".into();
    wf.dst_agent = "silent".into();
    s.insert(&wf).unwrap();
    let fleet = CountingSilentFleet::new();
    let now = crate::now_ms();
    let mut cd = DeliveryCooldown::default();

    // Tick 1: the fire rides and succeeds (the poll has nothing yet).
    tick_at(&s, &fleet, "drover", now, STALL_AFTER_MS, &mut cd).await;
    assert_eq!(state(&s, "w1").await, WfState::Fired);
    assert_eq!(fleet.probes(), 0, "the fire's success probes nothing");

    // Tick 2: the first poll rides at once and fails — the window arms.
    tick_at(&s, &fleet, "drover", now + 1_000, STALL_AFTER_MS, &mut cd).await;
    assert_eq!(fleet.probes(), 1, "the first poll rides at once");
    let note = s.get("w1").unwrap().unwrap().note.unwrap_or_default();
    assert!(
        note.contains("unreachable: fake-silent-host"),
        "the note keeps the real error's words: {note}"
    );

    // Inside the window: no probe — the frozen host is not re-asked.
    tick_at(&s, &fleet, "drover", now + 2_000, STALL_AFTER_MS, &mut cd).await;
    assert_eq!(fleet.probes(), 1, "the window holds between the passes");

    // Past the window: the poll knocks again (the host may have healed).
    // The window armed at now+1000, so the knock waits until now+6001.
    tick_at(
        &s,
        &fleet,
        "drover",
        now + DELIVERY_RETRY_COOLDOWN_MS + 1_000 + 1,
        STALL_AFTER_MS,
        &mut cd,
    )
    .await;
    assert_eq!(fleet.probes(), 2, "past the window the poll rides again");
    assert_eq!(state(&s, "w1").await, WfState::Fired, "the row still waits");
}

/// The LETTER poll's half of the same law: a delivered letter whose
/// answer poll fails waits the window between probes — the trail keeps
/// the one honest word (the 732/967 carrier), the host gets its breath,
/// and the wait is not a verdict (the letter stays delivered).
#[tokio::test]
async fn a_letter_poll_waits_the_house_window_before_the_next_probe() {
    let s = tmp_store("letter-poll-pacing");
    s.queue_envelope("silent", "w1401", "the letter's words", "drover")
        .unwrap();
    let fleet = CountingSilentFleet::new();
    let now = crate::now_ms();
    let mut cd = DeliveryCooldown::default();

    // Tick 1: the letter delivers AND its first reply poll rides in the
    // same pass (collect runs after deliver) — the probe fails, the
    // window arms at this tick's clock.
    tick_at(&s, &fleet, "drover", now, STALL_AFTER_MS, &mut cd).await;
    assert_eq!(fleet.probes(), 1, "deliver + first poll in one pass");
    assert_eq!(s.delivered_envelopes().unwrap().len(), 1, "delivered");

    // Inside the window: no probe.
    tick_at(&s, &fleet, "drover", now + 1_000, STALL_AFTER_MS, &mut cd).await;
    assert_eq!(fleet.probes(), 1, "the window holds between the passes");

    // Past the window: the poll rides again. The window armed at now,
    // so the knock waits until now+5001.
    tick_at(
        &s,
        &fleet,
        "drover",
        now + DELIVERY_RETRY_COOLDOWN_MS + 1,
        STALL_AFTER_MS,
        &mut cd,
    )
    .await;
    assert_eq!(fleet.probes(), 2, "past the window the poll rides again");
    assert_eq!(
        s.delivered_envelopes().unwrap().len(),
        1,
        "a silent host holds the letter delivered — the wait is not a verdict"
    );
}

/// The RESUME poll rides the same window: a host that failed the probe
/// is not re-asked every pass — silently (the stall ceiling owns the
/// row's words), and the row stays live for its answer.
#[tokio::test]
async fn a_resume_poll_waits_the_house_window_before_the_next_probe() {
    let s = tmp_store("resume-poll-pacing");
    s.track_resume_task("silent", "Echo pacing", "task-eeee5555")
        .unwrap();
    let fleet = CountingSilentFleet::new();
    let now = crate::now_ms();
    let mut cd = DeliveryCooldown::default();

    // Tick 1: the start speaks, the first probe rides at once and fails.
    let ev = tick_at(&s, &fleet, "drover", now, STALL_AFTER_MS, &mut cd).await;
    assert_eq!(ev.len(), 1, "only the start: {ev:?}");
    assert_eq!(fleet.probes(), 1, "the first poll rides at once");

    // Inside the window: no probe.
    tick_at(&s, &fleet, "drover", now + 1_000, STALL_AFTER_MS, &mut cd).await;
    assert_eq!(fleet.probes(), 1, "the window holds between the passes");

    // Past the window: the poll rides again; the row is still live.
    tick_at(
        &s,
        &fleet,
        "drover",
        now + DELIVERY_RETRY_COOLDOWN_MS + 1,
        STALL_AFTER_MS,
        &mut cd,
    )
    .await;
    assert_eq!(fleet.probes(), 2, "past the window the poll rides again");
    assert_eq!(s.live_resume_tasks().unwrap().len(), 1, "still live");
}

/// The SOURCE probe's half of the pacing law (BACKLOG #84, the fourth
/// poll carrier): an armed row's join probe on a host that failed the
/// wire waits the house window between knocks — each probe stands the
/// serial tick still for its whole bound, so a dead source host must
/// not be re-asked every pass. The first probe rides at once; the note
/// HOLDS its honest witness through the window (the silent law: a
/// rewrite would drop the witness for a bare "waiting").
#[tokio::test]
async fn a_source_poll_waits_the_house_window_before_the_next_probe() {
    let s = tmp_store("source-poll-pacing");
    // A FULL id (≥32 chars): the exact TaskGet road.
    let mut wf = wf_all(&[("silent", "11111111111111111111111111111111")]);
    wf.name = "w1402a".into();
    s.insert(&wf).unwrap();
    let fleet = CountingSilentFleet::new();
    let now = crate::now_ms();
    let mut cd = DeliveryCooldown::default();

    // Tick 1: the first source probe rides at once and fails — the
    // note speaks the unreachable witness, the window arms.
    tick_at(&s, &fleet, "drover", now, STALL_AFTER_MS, &mut cd).await;
    assert_eq!(fleet.probes(), 1, "the first source probe rides at once");
    let note1 = s.get("w1").unwrap().unwrap().note.clone().unwrap();
    assert!(
        note1.contains("src silent unreachable"),
        "the witness speaks: {note1}"
    );
    assert_eq!(state(&s, "w1").await, WfState::Armed, "the row still waits");

    // Inside the window: no probe — and the note KEEPS its witness.
    tick_at(&s, &fleet, "drover", now + 1_000, STALL_AFTER_MS, &mut cd).await;
    assert_eq!(fleet.probes(), 1, "the window holds between the passes");
    let note2 = s.get("w1").unwrap().unwrap().note.clone().unwrap();
    assert_eq!(
        note1, note2,
        "the silent law: the note holds its witness during the window"
    );

    // Past the window: the probe knocks again (the host may have healed).
    tick_at(
        &s,
        &fleet,
        "drover",
        now + DELIVERY_RETRY_COOLDOWN_MS + 1_000 + 1,
        STALL_AFTER_MS,
        &mut cd,
    )
    .await;
    assert_eq!(fleet.probes(), 2, "past the window the probe rides again");
    assert_eq!(state(&s, "w1").await, WfState::Armed, "the row still waits");
}

/// The key-independence law (#84): one dead source host never paces
/// ANOTHER source's detection, and pacing never delays a met join. The
/// dead host sits in its window while the live host is probed at FULL
/// cadence — and when the live task finishes, the Any join fires even
/// though the dead source's window still holds.
#[tokio::test]
async fn a_dead_source_never_paces_a_live_one_and_never_delays_the_join() {
    let s = tmp_store("source-key-independence");
    let mut wf = wf_all(&[
        ("dead", "11111111111111111111111111111111"),
        ("live", "22222222222222222222222222222222"),
    ]);
    wf.name = "w1402b".into();
    wf.join = Join::Any;
    s.insert(&wf).unwrap();
    let fleet = SplitHostFleet::new();
    let now = crate::now_ms();
    let mut cd = DeliveryCooldown::default();

    // Tick 1: both probes ride; the dead one arms only ITS OWN key.
    tick_at(&s, &fleet, "drover", now, STALL_AFTER_MS, &mut cd).await;
    assert_eq!(fleet.dead_probes(), 1, "the dead host is asked once");
    assert_eq!(fleet.live_probes(), 1, "the live host is asked once");
    assert_eq!(state(&s, "w1").await, WfState::Armed, "the live task runs");

    // Tick 2, inside the dead source's window: the dead host is not
    // asked; the live host keeps its FULL cadence.
    tick_at(&s, &fleet, "drover", now + 1_000, STALL_AFTER_MS, &mut cd).await;
    assert_eq!(fleet.dead_probes(), 1, "the dead source's window holds");
    assert_eq!(
        fleet.live_probes(),
        2,
        "the live source is never paced by its dead neighbor"
    );

    // Tick 3, still inside the dead window: the live task finishes →
    // the Any join fires — pacing never delays a met join.
    fleet.finish_live();
    tick_at(&s, &fleet, "drover", now + 2_000, STALL_AFTER_MS, &mut cd).await;
    assert_eq!(fleet.dead_probes(), 1, "the dead window still holds");
    assert_eq!(
        state(&s, "w1").await,
        WfState::Fired,
        "the met join fires despite the held window"
    );
    assert_eq!(fleet.dispatched.lock().unwrap().len(), 1, "the fire rode");
}

/// The approved carrier's re-park contract under the window (#84): the
/// first approved pass probes the dead source and speaks the bail word
/// (the approval survives the outage, the #46 law); the WINDOW's skip
/// is pacing silence — no re-park, no new word, the approval untouched;
/// past the window the probe rides again.
#[tokio::test]
async fn an_approved_sources_window_skip_never_parks_the_gate() {
    let s = tmp_store("approved-source-pacing");
    let mut wf = wf_all(&[("silent", "11111111111111111111111111111111")]);
    wf.name = "w1402c".into();
    wf.state = "approved".into();
    s.insert(&wf).unwrap();
    let fleet = CountingSilentFleet::new();
    let now = crate::now_ms();
    let mut cd = DeliveryCooldown::default();

    // Tick 1: the approved re-probe rides at once; the host is dead —
    // the bail word speaks (silence holds the step, the #46 law).
    tick_at(&s, &fleet, "drover", now, STALL_AFTER_MS, &mut cd).await;
    assert_eq!(fleet.probes(), 1, "the first approved probe rides at once");
    assert_eq!(
        state(&s, "w1").await,
        WfState::Approved,
        "the outage never annuls the approval"
    );
    let note1 = s.get("w1").unwrap().unwrap().note.clone().unwrap();
    assert!(
        note1.contains("waiting for the wire"),
        "the bail word holds: {note1}"
    );

    // Inside the window: the pacing skip is SILENT — no re-park (the
    // window must never read as "sources changed"), no event, the
    // bail word stands.
    let ev = tick_at(&s, &fleet, "drover", now + 1_000, STALL_AFTER_MS, &mut cd).await;
    assert_eq!(fleet.probes(), 1, "the window holds");
    assert_eq!(
        state(&s, "w1").await,
        WfState::Approved,
        "a pacing skip never parks the gate"
    );
    assert!(ev.is_empty(), "the skip speaks no word: {ev:?}");
    let note2 = s.get("w1").unwrap().unwrap().note.clone().unwrap();
    assert!(
        !note2.contains("sources changed"),
        "the window never voids the approval: {note2}"
    );
    assert_eq!(note1, note2, "the bail word stands untouched");

    // Past the window: the probe rides again; the same silence holds.
    tick_at(
        &s,
        &fleet,
        "drover",
        now + DELIVERY_RETRY_COOLDOWN_MS + 1_000 + 1,
        STALL_AFTER_MS,
        &mut cd,
    )
    .await;
    assert_eq!(fleet.probes(), 2, "past the window the probe rides again");
    assert_eq!(state(&s, "w1").await, WfState::Approved, "still approved");
}

/// The window's law must not orphan the WHY (the 969 honesty class, the
/// pacing's own face): in the mixed steady state — a live Running source
/// probed every pass while the dead neighbor sits in its window — the
/// armed note keeps a why on EVERY pass. Without the held word the note
/// flickered: the fresh unreachable spoke on the failing pass, then the
/// rewrite dropped it to a bare "waiting" for the window's passes — a
/// bare waiting on a dead source host is a false reassurance.
#[tokio::test]
async fn the_held_source_keeps_the_note_why_through_its_window() {
    let s = tmp_store("held-witness");
    let mut wf = wf_all(&[
        ("dead", "11111111111111111111111111111111"),
        ("live", "22222222222222222222222222222222"),
    ]);
    wf.name = "w1403a".into();
    s.insert(&wf).unwrap();
    let fleet = SplitHostFleet::new();
    let now = crate::now_ms();
    let mut cd = DeliveryCooldown::default();

    // Tick 1: both probes ride; the dead one fails — the FRESH word.
    tick_at(&s, &fleet, "drover", now, STALL_AFTER_MS, &mut cd).await;
    let note1 = s.get("w1").unwrap().unwrap().note.clone().unwrap();
    assert!(
        note1.contains("src dead unreachable: fake-dead-host"),
        "the fresh word names the error: {note1}"
    );

    // Ticks 2-3, inside the dead window: no fresh fact about the dead
    // host — the HELD word speaks instead of a bare waiting, and the
    // note is STABLE (no flicker between the why and bare).
    tick_at(&s, &fleet, "drover", now + 1_000, STALL_AFTER_MS, &mut cd).await;
    let note2 = s.get("w1").unwrap().unwrap().note.clone().unwrap();
    assert!(
        note2.contains("src dead unreachable — the last probe failed, the pacing window holds"),
        "the held word says the state: {note2}"
    );
    tick_at(&s, &fleet, "drover", now + 2_000, STALL_AFTER_MS, &mut cd).await;
    let note3 = s.get("w1").unwrap().unwrap().note.clone().unwrap();
    assert_eq!(note2, note3, "the why never flickers off between knocks");
    assert!(
        fleet.live_probes() >= 3,
        "the live source keeps its full cadence: {}",
        fleet.live_probes()
    );
}

/// A successful probe kills the held word: the stale "unreachable" must
/// never outlive its own contradicting fact (a healed host is not
/// reported dead). Until the window expires the held word stays (no
/// fresh fact — the truth is "we have not asked since the failure");
/// the first past-window probe answers Running and the word is gone.
#[tokio::test]
async fn a_successful_probe_kills_the_held_word() {
    let s = tmp_store("held-word-heals");
    let mut wf = wf_all(&[
        ("dead", "11111111111111111111111111111111"),
        ("live", "22222222222222222222222222222222"),
    ]);
    wf.name = "w1403b".into();
    s.insert(&wf).unwrap();
    let fleet = SplitHostFleet::new();
    let now = crate::now_ms();
    let mut cd = DeliveryCooldown::default();

    // Tick 1: the dead probe fails, the window arms.
    tick_at(&s, &fleet, "drover", now, STALL_AFTER_MS, &mut cd).await;
    // Tick 2, in the window: the held word speaks.
    tick_at(&s, &fleet, "drover", now + 1_000, STALL_AFTER_MS, &mut cd).await;
    let note = s.get("w1").unwrap().unwrap().note.clone().unwrap();
    assert!(
        note.contains("the pacing window holds"),
        "the held word while held: {note}"
    );

    // The host heals. Tick 3, STILL in the window: no probe has ridden —
    // the honest word is the held one (we have not asked since).
    fleet.heal_dead();
    tick_at(&s, &fleet, "drover", now + 2_000, STALL_AFTER_MS, &mut cd).await;
    let note = s.get("w1").unwrap().unwrap().note.clone().unwrap();
    assert!(
        note.contains("the pacing window holds"),
        "before the first fresh answer the held word stays: {note}"
    );

    // Tick 4, past the window: the probe rides and SUCCEEDS — the
    // unreachable word dies with it (no stale lie).
    tick_at(
        &s,
        &fleet,
        "drover",
        now + DELIVERY_RETRY_COOLDOWN_MS + 1,
        STALL_AFTER_MS,
        &mut cd,
    )
    .await;
    let note = s.get("w1").unwrap().unwrap().note.clone().unwrap();
    assert!(
        !note.contains("unreachable"),
        "the successful probe killed the stale word: {note}"
    );
}

/// Pacing never delays the wake (the 150 invariant, the window's face):
/// a row whose every source sits in the window still fires at its
/// deadline — pending sources ride as explicit timeout rows.
#[tokio::test]
async fn the_wake_fires_through_the_window() {
    let s = tmp_store("wake-through-window");
    let mut wf = wf_all(&[("silent", "11111111111111111111111111111111")]);
    wf.name = "w1403c".into();
    let now = crate::now_ms();
    wf.wake_at = Some(now + 3_000);
    s.insert(&wf).unwrap();
    let fleet = CountingSilentFleet::new();
    let mut cd = DeliveryCooldown::default();

    // Tick 1 (before the wake): the probe rides, fails, arms the window.
    tick_at(&s, &fleet, "drover", now, STALL_AFTER_MS, &mut cd).await;
    assert_eq!(state(&s, "w1").await, WfState::Armed, "still waiting");

    // Tick 2 (in the window, before the wake): the silent hold.
    tick_at(&s, &fleet, "drover", now + 2_000, STALL_AFTER_MS, &mut cd).await;
    assert_eq!(fleet.probes(), 1, "the window holds");
    assert_eq!(state(&s, "w1").await, WfState::Armed, "still waiting");

    // Tick 3 (in the window, PAST the wake): the deadline is the event —
    // the row fires with its timeout row though no probe rode.
    tick_at(&s, &fleet, "drover", now + 4_000, STALL_AFTER_MS, &mut cd).await;
    assert_eq!(fleet.probes(), 1, "the window still held");
    assert_eq!(
        state(&s, "w1").await,
        WfState::Fired,
        "the wake fires through the window"
    );
    let row = s.get("w1").unwrap().unwrap();
    assert!(row.fired_task.is_some(), "the follow-up rode");
}

/// The recovery erases the break word it survived — the fired poll's own
/// arc (the 1404 law): a probe failure lands "dst dead unreachable: …" on
/// the row; the WINDOW's skip (no fresh ask) must keep the word; the
/// healed poll answers Running — the word dies (NULL, set_fired's own
/// law: a running task is not unreachable, and nothing else would ever
/// clear it — the poll success changes no state and writes no word); the
/// break returns — the word rides again (honest again).
#[tokio::test]
async fn the_poll_word_lives_and_dies_with_the_break_itself() {
    let s = tmp_store("poll-word-arc");
    let mut wf = wf_all(&[]);
    wf.name = "w1404a".into();
    wf.state = "fired".into();
    wf.dst_agent = "dead".into();
    wf.fired_task = Some("99999999999999999999999999999999".into());
    wf.iterations = 1;
    s.insert(&wf).unwrap();
    let fleet = SplitHostFleet::new();
    let now = crate::now_ms();
    let mut cd = DeliveryCooldown::default();

    // Tick 1: the poll fails — the plain dst word lands, the window arms.
    tick_at(&s, &fleet, "drover", now, STALL_AFTER_MS, &mut cd).await;
    let note1 = s.get("w1").unwrap().unwrap().note.clone().unwrap();
    assert!(
        note1.starts_with("dst dead unreachable: fake-dead-host"),
        "the poll's word: {note1}"
    );

    // Tick 2, inside the window: no fresh ask — the word STANDS (a held
    // knock is not a recovery; the truth is "we have not asked since").
    tick_at(&s, &fleet, "drover", now + 1_000, STALL_AFTER_MS, &mut cd).await;
    let note2 = s.get("w1").unwrap().unwrap().note.clone().unwrap();
    assert_eq!(note1, note2, "the window skip keeps the word");

    // Tick 3, healed: the poll answers Running — the word dies (NULL).
    fleet.heal_dead();
    tick_at(&s, &fleet, "drover", now + 6_000, STALL_AFTER_MS, &mut cd).await;
    assert_eq!(state(&s, "w1").await, WfState::Fired, "still running");
    let row = s.get("w1").unwrap().unwrap();
    assert_eq!(row.fired_task_status.as_deref(), Some("running"));
    assert!(
        row.note.is_none(),
        "the healed poll killed the stale word: {:?}",
        row.note
    );

    // Tick 4, broken again: the word rides again — honest about the break.
    fleet.break_dead();
    tick_at(&s, &fleet, "drover", now + 7_000, STALL_AFTER_MS, &mut cd).await;
    let note4 = s.get("w1").unwrap().unwrap().note.clone().unwrap();
    assert_eq!(
        note1, note4,
        "the word lives and dies with the break itself"
    );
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
async fn a_failed_source_is_counted_and_named_while_the_barrier_waits() {
    // The wave-1356 live find (the 153/154 honesty class): the waiting
    // note counted only DONE sources — a row with a failed source read
    // "0/2 sources terminal" while one had already failed, and the wake
    // fire then said "1/2 sources pending" about the SAME row. The
    // count speaks every terminal source and the witness names the
    // failure while the all-barrier waits (before the deadline it is
    // the only place the failure is visible at all).
    let s = tmp_store("waitfailed");
    let mut wf = wf_all(&[("a", "t1"), ("ghost", "t9")]);
    wf.wake_at = Some(crate::now_ms() + 60_000); // the deadline is not the subject here
    s.insert(&wf).unwrap();
    let fleet = FakeFleet::with_task("a", "t1", TaskStatus::Failed, "boom");
    tick_at(
        &s,
        &fleet,
        "drover",
        crate::now_ms(),
        6 * 60 * 60 * 1000,
        &mut DeliveryCooldown::default(),
    )
    .await;
    assert_eq!(state(&s, "w1").await, WfState::Armed, "still waiting");
    let note = s.get("w1").unwrap().unwrap().note.unwrap();
    assert!(
        note.starts_with("waiting: 1/2 sources terminal"),
        "the failed source is counted as terminal: {note}"
    );
    assert!(
        note.contains(" — src a#t1 failed: boom"),
        "the witness names the failure over the ghost: {note}"
    );
}

#[tokio::test]
async fn the_wake_deadline_outranks_the_failed_barrier_and_both_rows_ride() {
    // The deadline is the join's own escape (the 150 law, wave-1356
    // live date): an unresolved ALL barrier with a failed source does
    // not end blocked at the deadline — it FIRES, and the failure rides
    // as an explicit context row next to the timeout row.
    let s = tmp_store("wakefailed");
    let mut wf = wf_all(&[("a", "t1"), ("ghost", "t9")]);
    let now = crate::now_ms();
    wf.wake_at = Some(now + 1000);
    s.insert(&wf).unwrap();
    let fleet = FakeFleet::with_task("a", "t1", TaskStatus::Failed, "boom");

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

    tick_at(
        &s,
        &fleet,
        "drover",
        now + 2000,
        6 * 60 * 60 * 1000,
        &mut DeliveryCooldown::default(),
    )
    .await;
    assert_eq!(
        state(&s, "w1").await,
        WfState::Fired,
        "the deadline fires, not blocked"
    );
    let prompt = fleet.dispatched.lock().unwrap()[0].1.clone();
    assert!(prompt.contains("a#t1 finished: failed"), "{prompt}");
    assert!(
        prompt.contains("boom"),
        "the failure's gist rides: {prompt}"
    );
    assert!(
        prompt.contains("ghost#t9 finished: timeout"),
        "the pending source rides as timeout: {prompt}"
    );
    assert!(prompt.contains("not terminal at wake"));
    let kinds: Vec<String> = s
        .events("w1")
        .unwrap()
        .into_iter()
        .map(|e| e.kind.clone())
        .collect();
    assert!(
        kinds.iter().any(|k| k == "wake"),
        "the escape is spoken: {kinds:?}"
    );
}

#[tokio::test]
async fn an_all_terminal_barrier_at_the_deadline_fires_instead_of_blocking() {
    // The last uncovered corner of the deadline truth table (the wave-
    // 1358 sweep): every source went terminal in the same tick window
    // that crossed the deadline — the first woken tick sees (All, true).
    // The blocked verdict must NOT preempt: the deadline is the join's
    // own escape (the 150 law), so the row FIRES and the failure rides
    // as an explicit context row next to the done one. Without the
    // deadline the same shape ends blocked (the 884 pin stays the law).
    let s = tmp_store("waketerminate");
    let mut wf = wf_all(&[("a", "t1"), ("b", "t2")]);
    let now = crate::now_ms();
    wf.wake_at = Some(now + 1000);
    s.insert(&wf).unwrap();
    let fleet = FakeFleet::with_task("a", "t1", TaskStatus::Done, "src-a ok");
    let mut t = task("", TaskStatus::Failed);
    t.error = Some("boom".into());
    t.exit_code = Some(1);
    fleet
        .tasks
        .lock()
        .unwrap()
        .insert(("b".into(), "t2".into()), t);

    tick_at(
        &s,
        &fleet,
        "drover",
        now + 2000,
        6 * 60 * 60 * 1000,
        &mut DeliveryCooldown::default(),
    )
    .await;
    assert_eq!(
        state(&s, "w1").await,
        WfState::Fired,
        "the deadline fires, not blocked"
    );
    let prompt = fleet.dispatched.lock().unwrap()[0].1.clone();
    assert!(prompt.contains("a#t1 finished: done"), "{prompt}");
    assert!(prompt.contains("b#t2 finished: failed"), "{prompt}");
    assert!(
        prompt.contains("boom"),
        "the failure's gist rides: {prompt}"
    );
    assert!(
        !prompt.contains("finished: timeout"),
        "nothing is pending — no timeout rows: {prompt}"
    );
    let lines = s.events("w1").unwrap();
    let wake = lines.iter().find(|e| e.kind == "wake").unwrap();
    assert!(
        wake.detail
            .contains("deadline passed with 0/2 sources pending"),
        "the count speaks the all-terminal shape: {}",
        wake.detail
    );
}

#[tokio::test]
async fn the_gated_all_terminal_deadline_parks_for_the_human() {
    // The human half of the same corner (the 150 invariant): a gated row
    // whose all-terminal tick lands past the deadline PARKS at
    // needs-human with the wake reason — the deadline never fires into
    // a human's gate, the approval does.
    let s = tmp_store("waketerminate-gate");
    let mut wf = wf_all(&[("a", "t1"), ("b", "t2")]);
    wf.require_gate = true;
    let now = crate::now_ms();
    wf.wake_at = Some(now + 1000);
    s.insert(&wf).unwrap();
    let fleet = FakeFleet::with_task("a", "t1", TaskStatus::Done, "src-a ok");
    let mut t = task("", TaskStatus::Failed);
    t.error = Some("boom".into());
    fleet
        .tasks
        .lock()
        .unwrap()
        .insert(("b".into(), "t2".into()), t);

    tick_at(
        &s,
        &fleet,
        "drover",
        now + 2000,
        6 * 60 * 60 * 1000,
        &mut DeliveryCooldown::default(),
    )
    .await;
    assert!(
        matches!(state(&s, "w1").await, WfState::NeedsHuman { .. }),
        "parked, not fired"
    );
    assert!(
        fleet.dispatched.lock().unwrap().is_empty(),
        "the deadline never dispatches through a gate"
    );
    let wf_row = s.get("w1").unwrap().unwrap();
    assert!(
        wf_row
            .state
            .contains("wake passed with 0/2 sources pending"),
        "the park speaks the deadline reason: {}",
        wf_row.state
    );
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

// === the reaper's second hand (wave 1349) ================================

/// A fired task predating the boot reap ran under the REAPED orphan
/// companion — its executor tree died with the group kill (/proc-proven),
/// the registry may still call the corpse `running` (#74). The engine
/// ends the row honestly on the first tick instead of begging a corpse
/// for the 6h ceiling; the note names the reaped pid and the re-arm.
#[tokio::test]
async fn a_fired_task_predating_the_reap_ends_instead_of_begging_a_corpse() {
    let s = tmp_store("reap-corpses");
    let mut wf = wf_all(&[]); // no sources, no gate
    wf.name = "corpseme".into();
    wf.dst_agent = "local".into();
    s.insert(&wf).unwrap();
    assert!(s
        .set_fired(&wf.id, "task-corpses-1111-full-uuid", 1)
        .unwrap());
    // The boot reaped an orphan companion AFTER this task was fired.
    let reap_at = crate::now_ms() + 5_000;
    s.record_boot_reap(4242, reap_at).unwrap();
    let fleet = FakeFleet::with_task(
        "local",
        "task-corpses-1111-full-uuid",
        TaskStatus::Running,
        "",
    );
    tick(&s, &fleet, "drover").await;
    assert_eq!(
        state(&s, &wf.id).await,
        WfState::Ended {
            ending: Ending::Failed
        },
        "the corpse is not polled for the ceiling"
    );
    let stored = s.get(&wf.id).unwrap().unwrap();
    let note = stored.note.expect("the honest end-note");
    let short = short_id("task-corpses-1111-full-uuid");
    assert!(
        note.contains(&format!(
            "follow-up task {short} died with the reaped orphan companion (pid 4242)"
        )),
        "the note names the reaped executor: {note}"
    );
    assert!(
        note.contains("re-arm to continue"),
        "the way on is named: {note}"
    );
    assert!(
        !note.contains("task-corpses-1111-full-uuid"),
        "no full uuid: {note}"
    );
}

/// A task fired AFTER the reap is nobody's corpse — the fresh companion
/// owns it and the engine keeps waiting like always.
#[tokio::test]
async fn a_task_fired_after_the_reap_keeps_its_normal_watch() {
    let s = tmp_store("reap-young");
    let mut wf = wf_all(&[]);
    wf.name = "youngme".into();
    wf.dst_agent = "local".into();
    s.insert(&wf).unwrap();
    // The reap happened BEFORE the fire.
    s.record_boot_reap(4242, crate::now_ms()).unwrap();
    assert!(s.set_fired(&wf.id, "task-young-2222-full-uuid", 1).unwrap());
    let fleet = FakeFleet::with_task(
        "local",
        "task-young-2222-full-uuid",
        TaskStatus::Running,
        "",
    );
    tick(&s, &fleet, "drover").await;
    assert_eq!(
        state(&s, &wf.id).await,
        WfState::Fired,
        "a live executor is waited for, not ended"
    );
    assert_eq!(
        s.get(&wf.id).unwrap().unwrap().fired_task_status.as_deref(),
        Some("running"),
        "the wait word rides as always"
    );
}

/// A task on a REMOTE host predating the reap never was the local
/// companion's executor — the reaper's hand does not reach it.
#[tokio::test]
async fn a_remote_task_predating_the_reap_is_not_the_reapers() {
    let s = tmp_store("reap-remote");
    let mut wf = wf_all(&[]);
    wf.name = "remoteme".into();
    wf.dst_agent = "faraway".into();
    s.insert(&wf).unwrap();
    assert!(s
        .set_fired(&wf.id, "task-remote-3333-full-uuid", 1)
        .unwrap());
    let reap_at = crate::now_ms() + 5_000;
    s.record_boot_reap(4242, reap_at).unwrap();
    let fleet = FakeFleet::with_task(
        "faraway",
        "task-remote-3333-full-uuid",
        TaskStatus::Running,
        "",
    );
    tick(&s, &fleet, "drover").await;
    assert_eq!(
        state(&s, &wf.id).await,
        WfState::Fired,
        "a remote executor is the remote host's business"
    );
}

/// No reap on record — the second hand never fires, the wait is the
/// plain wave-735 wait (the word rides, the row stays).
#[tokio::test]
async fn without_a_boot_reap_the_wait_is_the_plain_wait() {
    let s = tmp_store("reap-none");
    let mut wf = wf_all(&[]);
    wf.name = "plainme".into();
    wf.dst_agent = "local".into();
    s.insert(&wf).unwrap();
    assert!(s.set_fired(&wf.id, "task-plain-4444-full-uuid", 1).unwrap());
    let fleet = FakeFleet::with_task(
        "local",
        "task-plain-4444-full-uuid",
        TaskStatus::Running,
        "",
    );
    tick(&s, &fleet, "drover").await;
    assert_eq!(state(&s, &wf.id).await, WfState::Fired);
    assert_eq!(
        s.get(&wf.id).unwrap().unwrap().fired_task_status.as_deref(),
        Some("running")
    );
}

// === the reaper's fourth hand reaches the resumes (wave 1351) ============

/// A dialog resumed on `local` BEFORE the boot reap ran under the reaped
/// orphan companion — its executor tree died with the group kill, the
/// registry may still call the corpse `running` (#74). The resume poll
/// ends the row honestly on the first tick instead of burning the 6h
/// ceiling on a corpse; the receipt names the reaped pid and the resume.
#[tokio::test]
async fn a_resume_predating_the_reap_ends_instead_of_burning_the_ceiling() {
    let s = tmp_store("reap-resume");
    s.track_resume_task("local", "Echo w1351-corpse", "task-resume-1111-full-uuid")
        .unwrap();
    // The boot reaped an orphan companion AFTER the resume was queued.
    s.record_boot_reap(4242, crate::now_ms() + 5_000).unwrap();
    let fleet = FakeFleet::with_task(
        "local",
        "task-resume-1111-full-uuid",
        TaskStatus::Running,
        "",
    );
    let ev = tick(&s, &fleet, "drover").await;
    let lines: Vec<_> = ev.iter().map(|n| n.line.as_str()).collect();
    assert!(
        lines.iter().any(|l| {
            l.contains("task task-res")
                && l.contains("died with the reaped orphan companion (pid 4242)")
        }),
        "the journal line names the reaped executor: {lines:?}"
    );
    let rows = s.all_resume_tasks().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].status, "failed",
        "the row left the poll list honestly: {rows:?}"
    );
    // The receipt is the full word — under the task's own id, no full uuid.
    let receipt = s
        .events("task-resume-1111-full-uuid")
        .expect("receipt read");
    assert_eq!(receipt.len(), 1, "one end = one evidence row");
    assert_eq!(receipt[0].kind, "resume-ended");
    assert!(
        receipt[0]
            .detail
            .contains("died with the reaped orphan companion (pid 4242)"),
        "the receipt names the reaped executor: {:?}",
        receipt[0].detail
    );
    assert!(
        receipt[0].detail.contains("resume again to continue"),
        "the way on is named: {:?}",
        receipt[0].detail
    );
    assert!(
        !receipt[0].detail.contains("task-resume-1111-full-uuid"),
        "no full uuid: {:?}",
        receipt[0].detail
    );
    // The next tick probes nothing: the poll list is empty.
    let ev2 = tick(&s, &fleet, "drover").await;
    assert!(ev2.is_empty(), "the ended row is history: {ev2:?}");
}

/// A resume queued AFTER the reap is nobody's corpse — the fresh
/// companion owns the task and the plain wave-735 watch stands.
#[tokio::test]
async fn a_resume_queued_after_the_reap_keeps_its_plain_watch() {
    let s = tmp_store("reap-resume-young");
    // The reap happened BEFORE the resume was queued.
    s.record_boot_reap(4242, crate::now_ms()).unwrap();
    s.track_resume_task("local", "Echo young", "task-resume-2222-full-uuid")
        .unwrap();
    let fleet = FakeFleet::with_task(
        "local",
        "task-resume-2222-full-uuid",
        TaskStatus::Running,
        "",
    );
    let ev = tick(&s, &fleet, "drover").await;
    let lines: Vec<_> = ev.iter().map(|n| n.line.as_str()).collect();
    assert!(
        lines.iter().any(|l| l.contains("running on local")),
        "the middle speaks on change, not a death: {lines:?}"
    );
    let rows = s.all_resume_tasks().unwrap();
    assert_eq!(
        rows[0].status, "live",
        "a young resume keeps polling: {rows:?}"
    );
}

/// A resume on a REMOTE host predating the reap never was the local
/// companion's executor — the reaper's hand does not reach it.
#[tokio::test]
async fn a_resume_on_a_remote_host_is_not_the_reapers() {
    let s = tmp_store("reap-resume-remote");
    s.track_resume_task("faraway", "Echo remote", "task-resume-3333-full-uuid")
        .unwrap();
    s.record_boot_reap(4242, crate::now_ms() + 5_000).unwrap();
    let fleet = FakeFleet::with_task(
        "faraway",
        "task-resume-3333-full-uuid",
        TaskStatus::Running,
        "",
    );
    let ev = tick(&s, &fleet, "drover").await;
    let lines: Vec<_> = ev.iter().map(|n| n.line.as_str()).collect();
    assert!(
        lines.iter().any(|l| l.contains("running on faraway")),
        "the remote executor is the remote host's business: {lines:?}"
    );
    let rows = s.all_resume_tasks().unwrap();
    assert_eq!(rows[0].status, "live");
}

// === the reaper's fifth hand (wave 1352): the join's source ==============

/// A source the row was ALREADY waiting on before the boot reap ran under
/// the reaped orphan companion — its executor tree died with the group
/// kill, the source can never finish, and an all-join holds on it forever
/// (#74's registry lie). The engine ends the row honestly on the first
/// tick instead of begging the corpse for the 6h ceiling; the note names
/// the reaped pid and the re-arm.
#[tokio::test]
async fn a_source_predating_the_reap_ends_the_join_instead_of_begging_a_corpse() {
    let s = tmp_store("reap-src-corpse");
    let mut wf = wf_all(&[("local", "task-srcdead-1111-full-uuid")]);
    wf.name = "corpsesrc".into();
    s.insert(&wf).unwrap();
    // The boot reaped an orphan companion AFTER the row entered the join.
    let reap_at = crate::now_ms() + 5_000;
    s.record_boot_reap(4242, reap_at).unwrap();
    let fleet = FakeFleet::with_task(
        "local",
        "task-srcdead-1111-full-uuid",
        TaskStatus::Running,
        "",
    );
    tick(&s, &fleet, "drover").await;
    assert_eq!(
        state(&s, &wf.id).await,
        WfState::Ended {
            ending: Ending::Failed
        },
        "the corpse source is not polled for the ceiling"
    );
    let stored = s.get(&wf.id).unwrap().unwrap();
    let note = stored.note.expect("the honest end-note");
    let short = short_id("task-srcdead-1111-full-uuid");
    assert!(
        note.contains(&format!(
            "source task {short} died with the reaped orphan companion (pid 4242)"
        )),
        "the note names the reaped executor: {note}"
    );
    assert!(
        note.contains("the join can never be met") && note.contains("re-arm with live sources"),
        "the way on is named: {note}"
    );
    assert!(
        !note.contains("task-srcdead-1111-full-uuid"),
        "no full uuid: {note}"
    );
}

/// A source the row started waiting on AFTER the reap is nobody's corpse
/// — the fresh companion owns the executor; the plain witness wait
/// continues (no false kill).
#[tokio::test]
async fn a_source_armed_after_the_reap_keeps_its_join_watch() {
    let s = tmp_store("reap-src-young");
    let mut wf = wf_all(&[("local", "task-srcyoung-2222-full-uuid")]);
    wf.name = "youngsrc".into();
    // The reap happened BEFORE the row entered the join.
    s.record_boot_reap(4242, crate::now_ms()).unwrap();
    wf.state_changed_at = crate::now_ms() + 5_000;
    s.insert(&wf).unwrap();
    let fleet = FakeFleet::with_task(
        "local",
        "task-srcyoung-2222-full-uuid",
        TaskStatus::Running,
        "",
    );
    tick(&s, &fleet, "drover").await;
    assert_eq!(
        state(&s, &wf.id).await,
        WfState::Armed,
        "a live executor is waited for, not ended"
    );
    let note = s.get(&wf.id).unwrap().unwrap().note.unwrap_or_default();
    assert!(
        !note.contains("died with the reaped orphan companion"),
        "no corpse word for a young source: {note}"
    );
}

/// A source on a REMOTE host predating the reap never was the local
/// companion's executor — the fifth hand does not reach it.
#[tokio::test]
async fn a_remote_source_predating_the_reap_is_not_the_reapers() {
    let s = tmp_store("reap-src-remote");
    let mut wf = wf_all(&[("faraway", "task-srcrem-3333-full-uuid")]);
    wf.name = "remotesrc".into();
    s.insert(&wf).unwrap();
    let reap_at = crate::now_ms() + 5_000;
    s.record_boot_reap(4242, reap_at).unwrap();
    let fleet = FakeFleet::with_task(
        "faraway",
        "task-srcrem-3333-full-uuid",
        TaskStatus::Running,
        "",
    );
    tick(&s, &fleet, "drover").await;
    assert_eq!(
        state(&s, &wf.id).await,
        WfState::Armed,
        "a remote executor is the remote host's business"
    );
}

/// A QUEUED pre-reap source is not corpse evidence: the fresh companion
/// may still pick it up — no /proc-proven death (the 1349 law's shape:
/// only a RUNNING task had an executor the reap killed).
#[tokio::test]
async fn a_queued_source_is_not_corpse_evidence() {
    let s = tmp_store("reap-src-queued");
    let mut wf = wf_all(&[("local", "task-srcqueue-4444-full-uuid")]);
    wf.name = "queuedsrc".into();
    s.insert(&wf).unwrap();
    s.record_boot_reap(4242, crate::now_ms() + 5_000).unwrap();
    let fleet = FakeFleet::with_task(
        "local",
        "task-srcqueue-4444-full-uuid",
        TaskStatus::Queued,
        "",
    );
    tick(&s, &fleet, "drover").await;
    assert_eq!(
        state(&s, &wf.id).await,
        WfState::Armed,
        "a queued task is not a proven corpse"
    );
    let note = s.get(&wf.id).unwrap().unwrap().note.unwrap_or_default();
    assert!(
        !note.contains("died with the reaped orphan companion"),
        "no corpse word for a queued source: {note}"
    );
}

/// An any-join holds only while EVERY pending source is a corpse: a live
/// remote source may still win the race, so the row waits — but the
/// witness names the corpse (words are cheap; the verdict was not).
#[tokio::test]
async fn an_any_join_waits_on_a_live_source_despite_a_local_corpse() {
    let s = tmp_store("reap-src-any");
    let mut wf = wf_all(&[
        ("local", "task-srcanyd-5555-full-uuid"),
        ("faraway", "task-srcanyl-6666-full-uuid"),
    ]);
    wf.name = "anysrc".into();
    wf.join = Join::Any;
    s.insert(&wf).unwrap();
    s.record_boot_reap(4242, crate::now_ms() + 5_000).unwrap();
    let fleet = FakeFleet::default();
    fleet.tasks.lock().unwrap().insert(
        ("local".into(), "task-srcanyd-5555-full-uuid".into()),
        task("", TaskStatus::Running),
    );
    fleet.tasks.lock().unwrap().insert(
        ("faraway".into(), "task-srcanyl-6666-full-uuid".into()),
        task("", TaskStatus::Running),
    );
    tick(&s, &fleet, "drover").await;
    assert_eq!(
        state(&s, &wf.id).await,
        WfState::Armed,
        "a live racer keeps the join open"
    );
    let note = s.get(&wf.id).unwrap().unwrap().note.unwrap_or_default();
    assert!(
        note.contains("died with the reaped orphan companion"),
        "the witness names the corpse: {note}"
    );
    assert!(
        !note.contains("re-arm"),
        "no verdict words in a witness note: {note}"
    );
}

/// A MET any-join fires despite a leftover corpse: a source that already
/// finished won the race — the corpse among the losers holds nothing and
/// must not flip the row to a false failed end (the 1352 verdict sits
/// before the join match; this pin is RED on that shape by construction).
#[tokio::test]
async fn a_met_any_join_fires_despite_a_leftover_corpse() {
    let s = tmp_store("reap-src-metany");
    let mut wf = wf_all(&[
        ("local", "task-srcwon-8888-full-uuid"),
        ("local", "task-srcdead-9999-full-uuid"),
    ]);
    wf.name = "metany".into();
    wf.join = Join::Any;
    s.insert(&wf).unwrap();
    let reap_at = crate::now_ms() + 5_000;
    s.record_boot_reap(4242, reap_at).unwrap();
    let fleet = FakeFleet::default();
    fleet.tasks.lock().unwrap().insert(
        ("local".into(), "task-srcwon-8888-full-uuid".into()),
        task("the winner's output", TaskStatus::Done),
    );
    fleet.tasks.lock().unwrap().insert(
        ("local".into(), "task-srcdead-9999-full-uuid".into()),
        task("", TaskStatus::Running),
    );
    let ev = tick(&s, &fleet, "drover").await;
    assert_eq!(
        state(&s, &wf.id).await,
        WfState::Fired,
        "the race was won — the corpse among the losers holds nothing"
    );
    let fleet_words: Vec<String> = fleet
        .dispatched
        .lock()
        .unwrap()
        .iter()
        .map(|(_, p)| p.clone())
        .collect();
    assert!(
        fleet_words
            .iter()
            .any(|p| p.contains("the winner's output")),
        "the follow-up rode the winner's output: {fleet_words:?}"
    );
    let words: Vec<_> = ev.iter().map(|n| n.line.as_str()).collect();
    assert!(
        !words.iter().any(|l| l.contains("died with the reaped")),
        "no corpse verdict on a met join: {words:?}"
    );
}

/// A FAILED source also wins an any-join: the race's loser being a corpse
/// does not matter — the failed winner rides as the context (the same
/// met-join outranks the corpse law, the failure leg).
#[tokio::test]
async fn a_failed_winner_also_beats_a_leftover_corpse() {
    let s = tmp_store("reap-src-metfail");
    let mut wf = wf_all(&[
        ("local", "task-srcailed-1212-full-uuid"),
        ("local", "task-srcdead-1313-full-uuid"),
    ]);
    wf.name = "metfail".into();
    wf.join = Join::Any;
    s.insert(&wf).unwrap();
    s.record_boot_reap(4242, crate::now_ms() + 5_000).unwrap();
    let fleet = FakeFleet::default();
    fleet.tasks.lock().unwrap().insert(
        ("local".into(), "task-srcailed-1212-full-uuid".into()),
        task("boom", TaskStatus::Failed),
    );
    fleet.tasks.lock().unwrap().insert(
        ("local".into(), "task-srcdead-1313-full-uuid".into()),
        task("", TaskStatus::Running),
    );
    let ev = tick(&s, &fleet, "drover").await;
    assert_eq!(
        state(&s, &wf.id).await,
        WfState::Fired,
        "the failed source won the race — the row fires with its word"
    );
    let words: Vec<_> = ev.iter().map(|n| n.line.as_str()).collect();
    assert!(
        !words.iter().any(|l| l.contains("died with the reaped")),
        "no corpse verdict on a met join: {words:?}"
    );
}

/// An any-join whose EVERY pending source is a corpse can never be met —
/// the honest end (the 1352 law's any leg, pinned on its own).
#[tokio::test]
async fn an_any_join_on_only_corpses_ends_instead_of_waiting() {
    let s = tmp_store("reap-src-anycorpse");
    let mut wf = wf_all(&[("local", "task-srconly-1414-full-uuid")]);
    wf.name = "anycorpse".into();
    wf.join = Join::Any;
    s.insert(&wf).unwrap();
    s.record_boot_reap(4242, crate::now_ms() + 5_000).unwrap();
    let fleet = FakeFleet::with_task(
        "local",
        "task-srconly-1414-full-uuid",
        TaskStatus::Running,
        "",
    );
    tick(&s, &fleet, "drover").await;
    assert_eq!(
        state(&s, &wf.id).await,
        WfState::Ended {
            ending: Ending::Failed
        },
        "nothing live is left to win the race"
    );
    let note = s.get(&wf.id).unwrap().unwrap().note.unwrap_or_default();
    assert!(
        note.contains("the join can never be met"),
        "the honest end note: {note}"
    );
}

/// The wake deadline is the join's own escape: a row with a deadline
/// fires at it with the corpse as an explicit timeout row — the fifth
/// hand must not preempt the designed path (the 150 invariant).
#[tokio::test]
async fn a_wake_deadline_keeps_its_contract_over_a_corpse_source() {
    let s = tmp_store("reap-src-wake");
    let mut wf = wf_all(&[("local", "task-srcwake-7777-full-uuid")]);
    wf.name = "wakesrc".into();
    wf.wake_at = Some(crate::now_ms() + 60_000);
    s.insert(&wf).unwrap();
    s.record_boot_reap(4242, crate::now_ms() + 5_000).unwrap();
    let fleet = FakeFleet::with_task(
        "local",
        "task-srcwake-7777-full-uuid",
        TaskStatus::Running,
        "",
    );
    tick(&s, &fleet, "drover").await;
    assert_eq!(
        state(&s, &wf.id).await,
        WfState::Armed,
        "the deadline owns the row's fate, not the corpse"
    );
    let note = s.get(&wf.id).unwrap().unwrap().note.unwrap_or_default();
    assert!(
        note.contains("died with the reaped orphan companion") && note.contains("wake in"),
        "the corpse is named as words while the deadline waits: {note}"
    );
}

// === the tick's watch (1436, #57): the loop's breath must never be =======

/// The watch's whole grammar, pinned at the threshold's edges: silence
/// under the line, the ONE word at the line, no repeat while wedged,
/// re-arm on resume, and the next stall speaks again. This is the 1435
/// guard — a loop that wedges silently must always produce exactly one
/// honest sentence, never a flood and never nothing.
#[test]
fn the_watch_speaks_once_per_stall_and_re_arms_when_the_loop_breathes() {
    assert_eq!(
        super::watch_step(0, super::TICK_STALL_AFTER_MS, false),
        (false, false),
        "a breathing loop is silence"
    );
    assert_eq!(
        super::watch_step(59_999, super::TICK_STALL_AFTER_MS, false),
        (false, false),
        "just under the line is still inside"
    );
    assert_eq!(
        super::watch_step(60_000, super::TICK_STALL_AFTER_MS, false),
        (true, true),
        "at the line the edge speaks once"
    );
    assert_eq!(
        super::watch_step(90_000, super::TICK_STALL_AFTER_MS, true),
        (false, true),
        "already spoken: no repeat while the wedge stands"
    );
    assert_eq!(
        super::watch_step(2_000, super::TICK_STALL_AFTER_MS, true),
        (false, false),
        "breathing again re-arms silently"
    );
    assert_eq!(
        super::watch_step(60_000, super::TICK_STALL_AFTER_MS, false),
        (true, true),
        "the next stall speaks again"
    );
}

/// The progress threshold is the engine's OWN arithmetic, not a wish: one
/// full verify wire budget (the longest legal call a pass stands on) plus
/// one breath window. A healthy pass holding a verify to its full budget
/// never false-words — that honesty is the pin.
#[test]
fn the_progress_line_rides_the_verify_budget_not_a_wish() {
    assert_eq!(
        super::PASS_STALL_AFTER_MS,
        super::VERIFY_WIRE_TIMEOUT_MS + super::TICK_STALL_AFTER_MS
    );
}

/// The pulse measures what it stamps: a fresh pulse is breathing, a stamp
/// resets the gap, both clocks move independently.
#[test]
fn the_pulse_measures_what_it_stamps() {
    let pulse = super::TickPulse::new();
    assert!(pulse.gap_breath_ms() < 1_000, "fresh: breathing");
    assert!(pulse.gap_pass_ms() < 1_000, "fresh: a pass just was");
    pulse.stamp_breath();
    pulse.stamp_pass();
    assert!(pulse.gap_breath_ms() < 1_000);
    assert!(pulse.gap_pass_ms() < 1_000);
}
