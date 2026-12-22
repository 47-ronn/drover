//! The send-only dst verdicts (the wave-1005 family): the roster PROVES
//! the dst can never receive work — the fire, the verify loop's re-fire,
//! the corrupt-row recovery, the wake loophole each end at once with the
//! roster's words, before the wire.

use super::*;
use remote_agents_shared::AutonomousTask;
use std::sync::Mutex;

use super::tests::*;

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
