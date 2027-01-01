//! The tick's lifecycle lines: the fire/end words, delivery retries and
//! their cooldown, a timed-out delivery leaves words, frozen hosts cannot
//! park the fire, the cancelled task is killed once, the tick error speaks
//! once per new reason, and the reason carries its whole chain (the 1299
//! law at the tick's mouths).

use super::*;
use remote_agents_shared::AutonomousTask;

use super::tests::*;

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
    // The WHY rides the row it belongs to (wave 1434): every end mouth —
    // the engine's own ending, the foreign diff, the operator's press —
    // builds THE SAME WORDS from (name, ending, note); the journal's
    // dedupe catches twins by words, so a mouth that drops the tail
    // would let the same verdict land twice. The tail is flat, ANSI-free
    // and capped; an empty note keeps the bare row.
    assert_eq!(
        end_line_why("ship", "done", "follow-up done: it worked"),
        "workflow ship ended done — follow-up done: it worked"
    );
    assert_eq!(
        end_line_why(
            "ship",
            "failed",
            "  follow-up \n failed: \u{1b}[2mERR\u{1b}[0m  boom "
        ),
        "workflow ship ended failed — follow-up failed: ERR boom",
        "ANSI stripped, whitespace flat"
    );
    assert_eq!(
        end_line_why("ship", "done", &"word ".repeat(80)),
        format!("workflow ship ended done — {}", "word ".repeat(40)),
        "200 chars, not 400 (the trailing space rides, the resume family's shape)"
    );
    assert_eq!(
        end_line_why("ship", "done", "   \n  "),
        "workflow ship ended done",
        "an empty note keeps the bare row"
    );
    assert_eq!(
        stall_line_why("ship", "no progress in 'armed' for 7h 0m — stalled"),
        "workflow ship stalled — no progress in 'armed' for 7h 0m — stalled"
    );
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
            line: "workflow jr-test ended done — follow-up done: done work".into(),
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

#[test]
fn a_wire_reply_error_carries_the_whole_chain() {
    // The flatten (`serve`'s `map_err`) is every wire toast's mouth —
    // the String it builds is all the console ever hears (the 1299 law,
    // third sweep: 1300 took the tick's notes, this takes the replies).
    // A chained error ("relay writer is gone" over its io word) must
    // arrive with BOTH words, not the bare outer context.
    let err = anyhow::anyhow!("broken pipe").context("relay writer is gone");
    let words = cmd_err_words(err);
    assert!(
        words.contains("relay writer is gone"),
        "the outer context rides: {words}"
    );
    assert!(
        words.contains("broken pipe"),
        "the inner cause rides: {words}"
    );
}

#[tokio::test]
async fn a_tick_error_carries_the_whole_chain_not_the_bare_context() {
    let s = tmp_store("wf-tick-chain");
    let mut wf = wf_all(&[]); // no sources, no gate → dispatch at once
    wf.name = "chained".into();
    wf.dst_agent = "ghost".into();
    s.insert(&wf).unwrap();
    let fleet = ChainedDispatchFleet::new();

    // The 1299 class at the tick's mouths: the failure arrives as a
    // chain (outer context over the inner cause — how store errors
    // wrap) — the board note and the journal line must say BOTH words.
    // The bare `{e}` form said only "dispatch task to ghost" and left
    // the actual cause (the operator's WHY) on the deeper level.
    let ev = tick(&s, &fleet, "drover").await;
    assert_eq!(ev.len(), 1, "the tick error speaks: {ev:?}");
    let line = &ev[0].line;
    assert!(
        line.contains("tick error"),
        "the mouth keeps its words: {line}"
    );
    assert!(
        line.contains("dispatch task to ghost"),
        "the outer context rides: {line}"
    );
    assert!(
        line.contains("database is locked"),
        "the inner cause rides: {line}"
    );

    let w = s.get(wf.id.as_str()).unwrap().unwrap();
    let note = w.note.as_deref().unwrap_or("");
    assert!(
        note.contains("tick error: dispatch task to ghost: database is locked"),
        "the row carries the whole chain: {note:?}"
    );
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
    // The stall's words carry the WHY (wave 1434): the same note the
    // store keeps rides the row.
    let note = s
        .get("w1")
        .unwrap()
        .unwrap()
        .note
        .clone()
        .unwrap_or_default();
    assert!(
        ev.iter()
            .any(|n| n.line == crate::engine::stall_line_why("staller", &note)),
        "the stall speaks its why: {ev:?} vs {note:?}"
    );
    assert_eq!(
        state(&s, "w1").await,
        WfState::Ended {
            ending: Ending::Stalled
        }
    );
}
