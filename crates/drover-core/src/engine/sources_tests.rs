//! The sources' side of the join: dead and vanished source hosts, short
//! source tokens, send-only sources, the wake loophole — the roster's
//! words ride before the wire, the wire stays the judge of the unknown.

use super::*;
use remote_agents_shared::AutonomousTask;
use std::sync::Mutex;

use super::tests::*;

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
