//! The stop carrier (wave 1009), the cancel sweep's letters' honesty:
//! the roster's refusal, a gone task closes the arc, a failed stop speaks
//! once per reason, the witness rides the note not the journal, a fire
//! that lost the verdict race kills its stray task.

use super::*;
use crate::store::Store;
use remote_agents_shared::AutonomousTask;
use std::collections::VecDeque;
use std::sync::Mutex;

use super::tests::*;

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
