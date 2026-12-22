//! The mail trail: envelope delivery and the withdrawn letter — the
//! verdict is the store's word, the trail closes on the answer landing,
//! a changed silence reason speaks again, a failed reply fails the
//! envelope, not the engine.

use super::*;
use remote_agents_shared::AutonomousTask;

use super::tests::*;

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

// === the reaper's third hand reaches the letters (wave 1350) =============

/// A letter delivered to `local` BEFORE the boot reap ran under the reaped
/// orphan companion — its executor tree died with the group kill, the
/// answer can never come (#74: the registry still calls the corpse
/// `running`). The collect poll flips the row ✗ with the reaper's word
/// instead of holding the letter hostage until the operator guesses.
#[tokio::test]
async fn a_letter_predating_the_reap_dies_instead_of_hostage_waiting() {
    let s = tmp_store("reap-letter");
    let env = s
        .queue_envelope("local", "handoff", "continue the work", "drover-test")
        .unwrap();
    // Delivered (stamped) BEFORE the reap; the fake task id is long so the
    // id8 currency is real.
    let task_id = "task-letter-1111-full-uuid";
    assert!(s.set_envelope_delivered(&env.id, task_id).unwrap());
    // The boot reaped an orphan companion AFTER the delivery.
    s.record_boot_reap(4242, crate::now_ms() + 5_000).unwrap();
    let fleet = FakeFleet::with_task("local", task_id, TaskStatus::Running, "");
    tick(&s, &fleet, "drover").await; // collect sees the corpse
    let e = &s.envelopes().unwrap()[0];
    assert_eq!(e.state, "failed", "the corpse's answer cannot come");
    let why = e.reply.as_deref().expect("the honest why");
    let short = short_id(task_id);
    assert!(
        why.contains(&format!(
            "letter task {short} died with the reaped orphan companion (pid 4242)"
        )),
        "the why names the reaped executor: {why}"
    );
    assert!(!why.contains(task_id), "no full uuid: {why}");
    // The trail speaks the verdict once: the failed record is the news.
    let details: Vec<String> = s
        .events(&s.envelopes().unwrap()[0].id)
        .unwrap()
        .into_iter()
        .map(|ev| ev.detail)
        .collect();
    assert!(
        details.iter().any(|d| d.contains("failed: letter task")),
        "the journal carries the reaper's word: {details:?}"
    );
    // The row is off the poll list: the second tick asks the peer nothing.
    assert!(s.delivered_envelopes().unwrap().is_empty());
}

/// A letter delivered AFTER the reap is nobody's corpse — the fresh
/// companion owns the task and the plain wave-735 wait stands.
#[tokio::test]
async fn a_letter_delivered_after_the_reap_keeps_its_plain_wait() {
    let s = tmp_store("reap-letter-young");
    // The reap happened BEFORE the delivery.
    s.record_boot_reap(4242, crate::now_ms()).unwrap();
    s.queue_envelope("local", "handoff", "continue the work", "drover-test")
        .unwrap();
    let fleet = FakeFleet::default();
    tick(&s, &fleet, "drover").await; // delivered now, after the reap
    let task_id = s.envelopes().unwrap()[0].task_id.clone().unwrap();
    let fleet = FakeFleet::with_task("local", &task_id, TaskStatus::Running, "");
    tick(&s, &fleet, "drover").await;
    let e = &s.envelopes().unwrap()[0];
    assert_eq!(
        e.state, "delivered",
        "a live executor is waited for, not failed"
    );
    assert!(s.delivered_envelopes().unwrap().len() == 1);
}

/// A letter to a REMOTE host predating the reap never was the local
/// companion's executor — the reaper's hand does not reach it.
#[tokio::test]
async fn a_letter_to_a_remote_host_is_not_the_reapers() {
    let s = tmp_store("reap-letter-remote");
    s.queue_envelope("faraway", "handoff", "continue the work", "drover-test")
        .unwrap();
    let fleet = FakeFleet::default();
    tick(&s, &fleet, "drover").await; // delivered before the reap
    s.record_boot_reap(4242, crate::now_ms() + 5_000).unwrap();
    let task_id = s.envelopes().unwrap()[0].task_id.clone().unwrap();
    let fleet = FakeFleet::with_task("faraway", &task_id, TaskStatus::Running, "");
    tick(&s, &fleet, "drover").await;
    let e = &s.envelopes().unwrap()[0];
    assert_eq!(
        e.state, "delivered",
        "a remote executor is the remote host's business"
    );
}

// === P2 #9 dobór: workflow lifecycle events in the console journal =====
