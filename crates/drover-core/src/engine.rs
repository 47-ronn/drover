//! The engine — drives every active workflow one state per tick.
//!
//! `engine::tick` is the unit of progress: load the active workflows, and
//! for each, move it ONE step along its state machine (source join → gate →
//! dispatch → destination terminal → verify → loop-or-end). Every store move
//! is guarded (see [`crate::store`]), so ticks are idempotent and a crash
//! between two ticks can never double-fire — the worst case is a re-run of
//! the same step.
//!
//! The fleet access is abstracted behind [`Fleet`] so the state machine is
//! unit-testable against a fake; production binds [`crate::peer::Peer`].

use crate::store::Store;
use crate::workflow::{follow_up_prompt, Ending, SourceRef, WfState, Workflow};
use anyhow::{bail, Result};
use remote_agents_shared::{AutonomousTask, Command, CommandResult, TaskStatus};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

/// What one `Exec` on a host produced (verify commands consume this).
#[derive(Debug, Clone)]
pub struct ExecOut {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl ExecOut {
    #[must_use]
    pub fn ok(&self) -> bool {
        self.exit_code == 0
    }
}

/// The fleet surface the engine needs. Production: [`crate::peer::Peer`].
/// Tests: `FakeFleet`.
#[allow(async_fn_in_trait)]
pub trait Fleet {
    /// One task on one host, by id. `Ok(None)` = no such task.
    async fn task_get(&self, agent: &str, task_id: &str) -> Result<Option<AutonomousTask>>;
    /// Dispatch an autonomous prompt; returns the queued task id.
    async fn dispatch(
        &self,
        agent: &str,
        prompt: &str,
        initiator: Option<String>,
    ) -> Result<String>;
    /// Run a shell command; return its exit code and outputs.
    async fn exec(&self, agent: &str, command: &str, timeout_ms: u64) -> Result<ExecOut>;
    /// Cancel a running/queued autonomous task (the host kills its
    /// process group) — the STOP half of a workflow cancel.
    async fn task_cancel(&self, agent: &str, task_id: &str) -> Result<()>;
    /// Why this host can NEVER receive a dispatch, when the roster proves
    /// it (a send-only peer accepts no commands). `None` = it may — the
    /// wire stays the judge of everything else (down, slow, gone). The
    /// default knows no roster: nothing is refused, today's behavior.
    async fn delivery_refusal(&self, _agent: &str) -> Option<String> {
        None
    }
}

impl Fleet for crate::peer::Peer {
    async fn delivery_refusal(&self, agent: &str) -> Option<String> {
        send_only_words(&self.roster().await, agent)
    }

    async fn task_get(&self, agent: &str, task_id: &str) -> Result<Option<AutonomousTask>> {
        match self
            .command(
                agent,
                Command::TaskGet {
                    id: task_id.to_string(),
                },
            )
            .await
        {
            Ok(CommandResult::Task { task }) => Ok(Some(task)),
            Ok(CommandResult::Ok) => Ok(None),
            Ok(other) => bail!("unexpected TaskGet answer from {agent}: {other:?}"),
            Err(e) => Err(e),
        }
    }

    async fn dispatch(
        &self,
        agent: &str,
        prompt: &str,
        initiator: Option<String>,
    ) -> Result<String> {
        match self
            .command(
                agent,
                Command::TaskDispatch {
                    prompt: prompt.to_string(),
                    initiator,
                },
            )
            .await
        {
            Ok(CommandResult::TaskQueued { id }) => Ok(id),
            Ok(other) => bail!("unexpected TaskDispatch answer from {agent}: {other:?}"),
            Err(e) => Err(e),
        }
    }

    async fn task_cancel(&self, agent: &str, task_id: &str) -> Result<()> {
        match self
            .command(
                agent,
                Command::TaskCancel {
                    id: task_id.to_string(),
                },
            )
            .await
        {
            // The host echoes the cancelled task back (the cancel caught
            // something) or says Ok (it was already gone) — both are stops.
            Ok(CommandResult::Task { .. } | CommandResult::Ok) => Ok(()),
            Ok(other) => bail!("unexpected TaskCancel answer from {agent}: {other:?}"),
            Err(e) => Err(e),
        }
    }

    async fn exec(&self, agent: &str, command: &str, timeout_ms: u64) -> Result<ExecOut> {
        match self
            .command(
                agent,
                Command::Exec {
                    command: command.to_string(),
                    timeout_ms: Some(timeout_ms),
                    cwd: None,
                },
            )
            .await
        {
            Ok(CommandResult::Exec {
                stdout,
                stderr,
                exit_code,
                ..
            }) => Ok(ExecOut {
                exit_code,
                stdout,
                stderr,
            }),
            Ok(other) => bail!("unexpected Exec answer from {agent}: {other:?}"),
            Err(e) => Err(e),
        }
    }
}

/// Default verify-command budget (remote-agent's exec default kills the whole
/// group after its own timeout; we set ours explicitly).
pub const VERIFY_TIMEOUT_MS: u64 = 600_000;

/// The WIRE bound for the verify call: the host's command budget (the
/// host kills the process at `VERIFY_TIMEOUT`) plus the probe slack — a
/// FROZEN verify host cannot park the serial tick past this.
pub const VERIFY_WIRE_TIMEOUT_MS: u64 = VERIFY_TIMEOUT_MS + 10_000;

/// A workflow that sits in a *waiting* state (armed / approved / fired /
/// verifying) with no transition for this long ends `stalled`. Waiting on a
/// human (`needs_human`) is exempt — that is the point of a gate. Six hours
/// comfortably covers a transatlantic task, a slow CI verify, and one
/// relay reconnect blip, while still ending a workflow whose source or
/// destination host died for good.
pub const STALL_AFTER_MS: u64 = 6 * 60 * 60 * 1000;

/// The delivery pacing: after a failed dispatch the envelope waits this
/// long before the next knock (the cooldown lives in the RUN LOOP so it
/// survives across ticks — per-process pacing, not durability).
pub const DELIVERY_RETRY_COOLDOWN_MS: u64 = 5_000;

/// envelope id -> the earliest next delivery attempt (`now_ms`).
pub type DeliveryCooldown = std::collections::HashMap<String, u64>;

/// One engine pass over the active workflows. Each workflow moves at most one
/// step (verify included — it runs inline, same tick). Errors are notes, not
/// aborts: one unreachable host must not stall the other workflows.
///
/// Returns the workflow *lifecycle* events raised this tick (fires, ends,
/// stalls) for the console journal; the caller publishes them via the peer's
/// `note`, so the F3 journal records what the board shows transiently.
pub async fn tick<F: Fleet>(store: &Store, fleet: &F, initiator: &str) -> Vec<WfNote> {
    let mut cooldown = DeliveryCooldown::default();
    tick_at(
        store,
        fleet,
        initiator,
        crate::now_ms(),
        STALL_AFTER_MS,
        &mut cooldown,
    )
    .await
}

/// [`tick`] with an injected clock and stall budget (tests; the board could
/// call it with a synced clock too).
pub(crate) async fn tick_at<F: Fleet>(
    store: &Store,
    fleet: &F,
    initiator: &str,
    now: u64,
    stall_after: u64,
    cooldown: &mut DeliveryCooldown,
) -> Vec<WfNote> {
    let active = match store.list_active() {
        Ok(a) => a,
        Err(e) => {
            tracing::warn!("drover tick: load workflows: {e}");
            return Vec::new();
        }
    };
    let mut events: Vec<WfNote> = Vec::new();
    for wf in active {
        // Corrupt state row: not actionable — park it with a note (one write).
        let Some(state) = wf.state_of() else {
            let _ = store.set_note(&wf.id, "state unreadable — ignored by the engine");
            continue;
        };

        // Stalled: a waiting state with no transition for `stall_after`.
        // `needs_human` waits on a person, not on the fleet — never auto-stalls.
        if matches!(
            state,
            WfState::Armed | WfState::Approved | WfState::Fired | WfState::Verifying
        ) && now.saturating_sub(wf.state_changed_at) >= stall_after
        {
            let age = fmt_age(now.saturating_sub(wf.state_changed_at));
            let note = format!("no progress in '{}' for {age} — stalled", wf.state);
            let _ = store.set_ended(&wf.id, Ending::Stalled, Some(&note));
            events.push(WfNote {
                agent: None,
                line: stall_line(&wf.name),
            });
            tracing::warn!("drover: workflow {} stalled: {}", wf.id, note);
            continue;
        }

        let res = match state {
            WfState::Armed => step_armed(store, fleet, &wf, initiator, now, &mut events).await,
            WfState::Approved => step_approved(store, fleet, &wf, initiator, &mut events).await,
            WfState::Fired => step_fired(store, fleet, &wf, initiator, &mut events).await,
            WfState::Verifying => {
                // Resumed verify: the follow-up's own verdict is not in
                // hand here (no TaskGet on this path) — the note stays
                // silent about it rather than guessing.
                step_verify(store, fleet, &wf, initiator, None, &mut events, false).await
            }
            WfState::NeedsHuman { .. } => Ok(()), // a human holds the next step
            WfState::Ended { .. } => Ok(()),      // filtered out, kept exhaustive
        };
        if let Err(e) = res {
            tracing::warn!("drover: workflow {}: {e}", wf.id);
            // The reason travels: the journal hears the tick error ONCE
            // per new reason (the tick re-errors every pass — a line per
            // tick would flood the journal; a changed reason speaks
            // again, and a success erases the note so the next failure
            // speaks from scratch).
            let note = format!("tick error: {e}");
            if wf.note.as_deref() != Some(note.as_str()) {
                events.push(WfNote {
                    agent: Some(wf.dst_agent.clone()),
                    line: tick_error_line(&wf.name, &e.to_string()),
                });
            }
            let _ = store.set_note(&wf.id, &note);
        }
    }

    // Cancelled workflows hand their STOP to the dispatched task: an
    // ended:cancelled row whose fired_task is in flight gets ONE TaskCancel
    // (the journal records it — the pass's dedup); a dead dst retries next
    // tick, bounded by the probe timeout so a frozen host cannot stall the
    // serial tick (the wave-24 residual, kept honest here).
    if let Ok(cancelled) = store.cancelled_with_fired_task() {
        for wf in cancelled {
            let Some(task) = wf.fired_task.clone() else {
                continue;
            };
            let already = store
                .events(&wf.id)
                .is_ok_and(|e| e.iter().any(|e| e.kind == "task-cancel"));
            if already {
                continue;
            }
            let attempt = fleet.task_cancel(&wf.dst_agent, &task);
            match tokio::time::timeout(crate::peer::PROBE_TIMEOUT, attempt).await {
                Ok(Ok(())) => {
                    let _ = store.record(
                        "task-cancel",
                        &wf.id,
                        // The handle currency (the 811 class): the
                        // operator-readable stop line names the task the
                        // short way, like every other journal line.
                        &format!("cancelled task {} on {}", short_id(&task), wf.dst_agent),
                    );
                    events.push(WfNote {
                        agent: Some(wf.dst_agent.clone()),
                        line: format!(
                            "workflow {} cancelled its task on {}",
                            wf.name, wf.dst_agent
                        ),
                    });
                }
                Ok(Err(e)) => {
                    // The live peer answers a MISSING task with its exact
                    // not-found words (the 896 shape): the task is already
                    // gone — finished or vanished — and there is nothing
                    // to stop. The arc CLOSES (the same kind the dedup
                    // reads): retrying a stop for a task nobody keeps was
                    // a knock every tick forever. The journal speaks the
                    // fact quietly (the row's verdict stands either way).
                    if crate::models::task_get_not_found(&e.to_string(), &task) {
                        let _ = store.record(
                            "task-cancel",
                            &wf.id,
                            &format!(
                                "nothing to stop — task {} was already gone on {}",
                                short_id(&task),
                                wf.dst_agent
                            ),
                        );
                    } else {
                        // A down host keeps the task running and the
                        // operator must hear that (the 744 honesty): ONE
                        // line per NEW reason, deduped — the same text
                        // every tick would flood the journal (the wave-81
                        // rule). The retry continues: this kind is not the
                        // `already` marker, the next tick knocks again.
                        let _ = store.record_new_only(
                            "task-cancel-failed",
                            &wf.id,
                            &format!("the stop did not land on {}: {e} — retrying", wf.dst_agent),
                        );
                        tracing::warn!("drover: workflow {}: task cancel: {e}", wf.id);
                    }
                }
                Err(_) => {
                    // Frozen host: same honesty, same dedup, same retry.
                    let _ = store.record_new_only(
                        "task-cancel-failed",
                        &wf.id,
                        &format!("the stop on {} timed out (probe) — retrying", wf.dst_agent),
                    );
                    tracing::warn!(
                        "drover: workflow {}: task cancel on {} timed out",
                        wf.id,
                        wf.dst_agent
                    );
                }
            }
        }
    }

    // Fleet messages: deliver queued envelopes, collect replies of delivered
    // ones. Same tick, after the workflows — delivery IS a TaskDispatch, so
    // a message reaches a WORKING agent mid-flight (Herdr's report-in-input),
    // and its answer comes back as the task result.
    deliver_envelopes(store, fleet, initiator, cooldown).await;
    collect_replies(store, fleet).await;
    // Resume-tasks (BACKLOG #29): the same end-to-end honesty a fired task
    // gets — the journal speaks the start (once) and the end (status + tail).
    if let Err(e) = step_resume_tasks(store, fleet, &mut events).await {
        tracing::warn!("drover: resume tasks: {e}");
    }
    events
}

/// Deliver every queued envelope: message-wrapped prompt → `TaskDispatch` on the
/// destination. A dispatch failure keeps it queued (retry next tick); a
/// success marks it delivered with its task id.
async fn deliver_envelopes<F: Fleet>(
    store: &Store,
    fleet: &F,
    initiator: &str,
    cooldown: &mut DeliveryCooldown,
) {
    let queued = match store.queued_envelopes() {
        Ok(q) => q,
        Err(e) => {
            tracing::warn!("drover: load envelopes: {e}");
            return;
        }
    };
    for env in queued {
        // The pacing: a failed destination is not knocked every tick —
        // the serial tick would starve behind each frozen wire call
        // (the wave-24 residual, softened here).
        let earliest = cooldown.get(&env.id).copied().unwrap_or(0);
        if crate::now_ms() < earliest {
            continue;
        }
        // The ROSTER-PROVABLE impossibility dies before the wire: a
        // send-only host can never receive, so knocking is forever — and
        // every knock burns PROBE_TIMEOUT of tick time (the live probe:
        // two letters to the send-only peer stretched each 5 s tick by
        // 2×10 s, and a 6 s wake deadline fired ~17 s late). One honest
        // death — the row flips ✗ with the roster's words, no retries.
        if let Some(why) = fleet.delivery_refusal(&env.to_agent).await {
            let _ = store.set_envelope_failed(&env.id, &why);
            tracing::info!("drover: message {} refused: {why}", env.id);
            continue;
        }
        let prompt = crate::envelope::envelope_prompt(&env);
        // BOUNDED: a frozen host cannot park the tick on the full wire
        // timeout — the delivery fails in probe time and retries after
        // the cooldown.
        let attempt = fleet.dispatch(&env.to_agent, &prompt, Some(initiator.to_string()));
        match tokio::time::timeout(crate::peer::PROBE_TIMEOUT, attempt).await {
            Ok(Ok(task_id)) => {
                cooldown.remove(&env.id);
                // The attempt stood in the wire up to PROBE_TIMEOUT — the
                // operator may have withdrawn the letter meanwhile. The
                // STORE's verdict border judges (only a QUEUED letter
                // takes the stamp — the wave-964 lattice): `Ok(false)` =
                // the withdraw won, the delivery stays dead under its ✗,
                // and the honest word says the host took the letter
                // before the withdraw could stop it. (The old pre-check
                // read-then-write left the window BETWEEN the two open —
                // the same race, one store call narrower.)
                match store.set_envelope_delivered(&env.id, &task_id) {
                    Ok(true) => tracing::info!(
                        "drover: message {} → {} (topic '{}') as task {task_id}",
                        env.id,
                        env.to_agent,
                        env.topic
                    ),
                    Ok(false) => {
                        let _ = store.record_new_only(
                            "message",
                            &env.id,
                            &format!(
                                "the withdraw lost the race — the host took the letter as task {} on {}",
                                crate::engine::short_id(&task_id),
                                env.to_agent
                            ),
                        );
                    }
                    Err(e) => tracing::warn!("drover: envelope {}: mark delivered: {e}", env.id),
                }
            }
            Ok(Err(e)) => {
                // Destination down / rejects: keep queued, retry after the
                // cooldown. The retry is recorded ONLY when the reason
                // differs from the newest event (the wave-81 dedup) — and
                // ONLY on a still-queued envelope: a withdrawn letter's
                // trail must not end with "retrying" (a promise nothing
                // keeps; the live find in wave 898).
                cooldown.insert(env.id.clone(), crate::now_ms() + DELIVERY_RETRY_COOLDOWN_MS);
                if store.envelope_is_queued(&env.id).unwrap_or(false) {
                    let _ =
                        store.record_new_only("message", &env.id, &format!("delivery retry: {e}"));
                }
                tracing::debug!("drover: envelope {}: {e}", env.id);
            }
            Err(_) => {
                // Frozen host: the bounded attempt timed out — the same
                // cooldown applies. The SILENCE here was the bug (the
                // wave-732 live find: a letter sat `queued` for minutes
                // while its dispatches timed out, and the journal carried
                // zero words — the operator could not tell "queued" from
                // "stuck"). ONE honest line, deduped like the Err branch
                // — and, same 898 rule, only on a still-queued envelope.
                cooldown.insert(env.id.clone(), crate::now_ms() + DELIVERY_RETRY_COOLDOWN_MS);
                if store.envelope_is_queued(&env.id).unwrap_or(false) {
                    let _ = store.record_new_only(
                        "message",
                        &env.id,
                        "delivery timed out — the host is slow; retrying",
                    );
                }
            }
        }
    }
}

/// Collect replies of delivered envelopes: poll their task; terminal → record
/// the reply (or the failure).
async fn collect_replies<F: Fleet>(store: &Store, fleet: &F) {
    let delivered = match store.delivered_envelopes() {
        Ok(d) => d,
        Err(e) => {
            tracing::warn!("drover: load delivered envelopes: {e}");
            return;
        }
    };
    for env in delivered {
        let Some(task_id) = env.task_id.clone() else {
            let _ = store.set_envelope_failed(&env.id, "delivered without a task id");
            continue;
        };
        match probe(fleet, &env.to_agent, &task_id).await {
            Probe::Task(t) => match t.status {
                TaskStatus::Done => {
                    let reply = t.result.unwrap_or_default();
                    if let Err(e) = store.set_envelope_replied(&env.id, &reply) {
                        tracing::warn!("drover: envelope {}: record reply: {e}", env.id);
                    } else {
                        tracing::info!(
                            "drover: message {} replied: {}",
                            env.id,
                            crate::workflow::truncate(reply.trim(), 200)
                        );
                    }
                }
                TaskStatus::Failed => {
                    let _ = store.set_envelope_failed(
                        &env.id,
                        &t.error.unwrap_or_else(|| "task failed".into()),
                    );
                }
                _ => {} // queued / running — the host AI is still answering
            },
            Probe::Missing => {
                let _ = store.set_envelope_failed(&env.id, "task vanished on the destination");
            }
            // Unreachable: retry next tick (stays `delivered`) — and SPEAK
            // the silence, once per new reason (the wave-732 honesty on the
            // COLLECT side, the one carrier the 732/967 fixes left wordless):
            // a down host holds the answer indefinitely, and a silent poll
            // lets the operator read "thinking" where "the host is gone"
            // stands. The dedup is newest-detail (the wave-81 rule); a
            // changed reason speaks again. The still-delivered guard keeps
            // words off a trail a verdict already closed: the probe stands
            // in the wire up to PROBE_TIMEOUT and the operator may withdraw
            // the letter meanwhile (the 963 press) — no promise after a
            // verdict (the 898 rule).
            Probe::Unreachable(e) => {
                if store.envelope_is_delivered(&env.id).unwrap_or(false) {
                    let _ = store.record_new_only(
                        "message",
                        &env.id,
                        &format!(
                            "the answer did not come from {}: {e} — still waiting",
                            env.to_agent
                        ),
                    );
                }
            }
        }
    }
}

/// `armed`: resolve the sources, apply the join (or the wake deadline), park
/// or dispatch. The wake condition ([`Workflow::wake_at`], Compozy's
/// "wake when time passes") fires the join even while sources are pending —
/// whatever finished rides along, everything else is marked `timeout` in the
/// context.
async fn step_armed<F: Fleet>(
    store: &Store,
    fleet: &F,
    wf: &Workflow,
    initiator: &str,
    now: u64,
    events: &mut Vec<WfNote>,
) -> Result<()> {
    if wf.sources.is_empty() {
        // Nothing to wait for — an empty join is vacuously met. A gated
        // workflow still parks (a human may want to check first). An
        // UNGATED pure timer (empty sources + wake_at) WAITS for its
        // deadline: the wake IS the contract — the AGENTS.md promise is
        // "a pure timer when no sources are set" (arm now, dispatch AT
        // the deadline), not a dispatch-now that silently ignores the
        // timer it was armed with.
        if let Some(t) = wf.wake_at {
            if !wf.require_gate {
                if now < t {
                    // Waiting: say so, with the countdown — the timer is
                    // the holder of the next step and the row must carry
                    // it (the sources branch below keeps the same
                    // promise; the silent wait read as a stuck vacuous
                    // fire, wave 830).
                    let _ = store.set_note(
                        &wf.id,
                        &format!(
                            "waiting for the wake deadline — fires in {}",
                            fmt_age(t - now)
                        ),
                    );
                    return Ok(());
                }
                // The deadline is the event — speak it. The two woken
                // paths with sources record the same word; the third
                // wake path (armed, no sources, no gate) stayed silent,
                // and the log showed an ordinary fire (wave 830).
                let _ = store.record(
                    "wake",
                    &wf.id,
                    "the wake deadline passed — the timer fires (no sources)",
                );
            }
        }
        return join_met(store, fleet, wf, &[], false, initiator, events).await;
    }

    let mut joined: Vec<(SourceRef, String, String)> = Vec::new();
    let mut failed: Option<(SourceRef, String)> = None;
    let mut pending: Vec<SourceRef> = Vec::new();
    // The honesty witness (the wave-969 class, the armed carrier of the
    // 732/968 silence family): the progress note must not read as "the
    // sources are still running" when the poll cannot even ASK (the host
    // unreachable) or the host answered the task is not there (missing).
    // The fired carrier speaks its unreachable the same way (the row's
    // note, `dst {agent} unreachable: {e}`) — the armed row kept the bare
    // "waiting: 0/1 sources terminal" for up to the SIX-HOUR stall, and
    // the operator read patience where a dead host stands. One word per
    // pass, the FIRST fact in probe order; the note is a status, not an
    // event — no journal line rides it (no flood, the 81 rule).
    let mut unreachable: Option<(String, String)> = None; // (agent, err)
    let mut not_found: Option<(String, String)> = None; // (agent, id8)
    for src in &wf.sources {
        let task = probe(fleet, &src.agent, &src.task).await;
        match task {
            Probe::Task(t) => match t.status {
                TaskStatus::Done => {
                    joined.push((src.clone(), "done".into(), t.result.unwrap_or_default()));
                }
                TaskStatus::Failed => {
                    if failed.is_none() {
                        failed = Some((src.clone(), t.error.unwrap_or_default()));
                    }
                }
                _ => pending.push(src.clone()),
            },
            Probe::Missing => {
                pending.push(src.clone());
                if not_found.is_none() {
                    not_found = Some((src.agent.clone(), short_id(&src.task)));
                }
            }
            Probe::Unreachable(e) => {
                pending.push(src.clone());
                if unreachable.is_none() {
                    unreachable = Some((src.agent.clone(), e));
                }
            }
        }
    }

    let join_fn = |all: bool| -> bool {
        if all {
            pending.is_empty()
        } else {
            !joined.is_empty() || failed.is_some()
        }
    };

    // Wake condition: the deadline passed → the join is MET regardless.
    // Pending sources ride as explicit `timeout` rows so the follow-up knows.
    let woken = wf.wake_at.is_some_and(|t| now >= t);
    match (wf.join, join_fn(wf.join == crate::workflow::Join::All)) {
        (crate::workflow::Join::All, true) => {
            // No wake: a failed source breaks the barrier — end blocked.
            if !woken {
                if let Some((src, err)) = failed {
                    let note = format!(
                        "source {}#{} failed: {}",
                        src.agent,
                        src.task,
                        crate::workflow::truncate(&err, 500)
                    );
                    let _ = store.set_ended(&wf.id, Ending::Blocked, Some(&note));
                    // The ending speaks in the journal (wave 884, the 879
                    // rule: `blocked` was the ONE ending only tracing heard
                    // — the F3 journal promised every workflow's lifecycle
                    // and the all-barrier's verdict never landed there).
                    // agent: None — the orchestrator's own word, like the
                    // stall line.
                    events.push(WfNote {
                        agent: None,
                        line: end_line(&wf.name, Ending::Blocked.as_str()),
                    });
                    tracing::info!("drover: workflow {} blocked: {note}", wf.id);
                    return Ok(());
                }
                return join_met(store, fleet, wf, &joined, false, initiator, events).await;
            }
            // Woken: fire with whatever finished; failed/pending rows ride along.
            let _ = store.record(
                "wake",
                &wf.id,
                &format!(
                    "deadline passed with {}/{} sources pending — {}",
                    pending.len(),
                    wf.sources.len(),
                    if wf.require_gate {
                        // The gate holds past the wake (the invariant): we
                        // PARK at needs_human next, so "firing" would be the
                        // wrong word one line before it.
                        "the gate holds: approve to dispatch"
                    } else {
                        "firing"
                    }
                ),
            );
            let mut ctx = joined;
            if let Some((src, err)) = failed {
                ctx.push((src, "failed".into(), err));
            }
            for src in pending {
                ctx.push((src, "timeout".into(), "(not terminal at wake)".into()));
            }
            join_met(store, fleet, wf, &ctx, true, initiator, events).await
        }
        (crate::workflow::Join::Any, true) => {
            // First terminal source wins. A failed source counts as terminal
            // for ANY (it "won" the race) — but the follow-up should know, so
            // it rides as a failed context row.
            let ctx: Vec<(SourceRef, String, String)> = joined.first().cloned().map_or_else(
                || match failed {
                    Some((src, err)) => vec![(src, "failed".into(), err)],
                    None => vec![],
                },
                |s| vec![s],
            );
            join_met(store, fleet, wf, &ctx, false, initiator, events).await
        }
        // Deadline passed with the join NOT met: fire anyway — every pending
        // source is an explicit `timeout` row in the context (Compozy wake).
        (_, false) if woken => {
            let _ = store.record(
                "wake",
                &wf.id,
                &format!(
                    "deadline passed with {}/{} sources pending — {}",
                    pending.len(),
                    wf.sources.len(),
                    if wf.require_gate {
                        "the gate holds: approve to dispatch"
                    } else {
                        "firing"
                    }
                ),
            );
            let mut ctx = joined;
            if let Some((src, err)) = failed {
                ctx.push((src, "failed".into(), err));
            }
            for src in pending {
                ctx.push((src, "timeout".into(), "(not terminal at wake)".into()));
            }
            join_met(store, fleet, wf, &ctx, true, initiator, events).await
        }
        (_, false) => {
            // progress note: how far the barrier is, when the wake fires,
            // and WHY nothing moved (the witness — a bare "waiting" on a
            // dead source host is a false reassurance, the wave-969 class).
            let deadline = wf
                .wake_at
                .filter(|t| *t > now)
                .map(|t| format!(" or wake in {}", fmt_age(t - now)))
                .unwrap_or_default();
            let witness = unreachable
                .as_ref()
                .map(|(agent, e)| format!(" — dst {agent} unreachable: {e}"))
                .or_else(|| {
                    not_found
                        .as_ref()
                        .map(|(agent, id8)| format!(" — src {agent}#{id8} not found on the host"))
                })
                .unwrap_or_default();
            let _ = store.set_note(
                &wf.id,
                &format!(
                    "waiting: {}/{} sources terminal{deadline}{witness}",
                    joined.len(),
                    wf.sources.len()
                ),
            );
            Ok(())
        }
    }
}

/// The join is met — or the wake expired the wait: park at the gate or
/// dispatch the first iteration. `woke` says the deadline (not the
/// sources) brought us here: the pending rows are explicit timeouts, and
/// the words must say so.
async fn join_met<F: Fleet>(
    store: &Store,
    fleet: &F,
    wf: &Workflow,
    sources: &[(SourceRef, String, String)],
    woke: bool,
    initiator: &str,
    events: &mut Vec<WfNote>,
) -> Result<()> {
    if wf.require_gate {
        // The honest reasons: an empty join is vacuously met — nothing is
        // being waited for, so the old `.max(1)` clamp lied ("1 source"
        // on a zero-source arm, wave 152's cosmetic); the plural rides
        // the real count. A WOKEN join is NOT met — the deadline expired
        // the wait and pending sources ride as explicit timeout rows;
        // the old wording claimed "join met" one line after the wake
        // counted them pending (found live, wave 820: the two journal
        // lines contradicted each other).
        let reason = if woke {
            let pending = sources.iter().filter(|(_, st, _)| st == "timeout").count();
            format!(
                "wake passed with {pending}/{} source(s) pending — approve to dispatch",
                wf.sources.len()
            )
        } else if sources.is_empty() {
            "no sources — the join is vacuously met: approve to dispatch".to_string()
        } else {
            format!(
                "join met ({} source{}): approve to dispatch",
                sources.len(),
                if sources.len() == 1 { "" } else { "s" }
            )
        };
        if store.set_needs_human(&wf.id, &reason)? {
            tracing::info!("drover: workflow {} parked at gate: {reason}", wf.id);
            // The park speaks in the journal (wave 879): the NEEDS YOU the
            // operator reads in F3 — and the door the ⏎ opens.
            events.push(WfNote {
                agent: None,
                line: park_line(&wf.name, &reason),
            });
        }
        return Ok(());
    }
    step_dispatch(store, fleet, wf, sources, initiator, events).await
}

/// `approved`: the gate is released — re-resolve the sources (they were
/// terminal when we parked; re-probing is idempotent) and dispatch the first
/// iteration with their output. A source that changed shape while we sat at
/// the gate re-parks (don't fire blind) — UNLESS the wake deadline passed:
/// then pending sources ride as explicit `timeout` rows (the deadline is the
/// event, same semantics as [`step_armed`]).
async fn step_approved<F: Fleet>(
    store: &Store,
    fleet: &F,
    wf: &Workflow,
    initiator: &str,
    events: &mut Vec<WfNote>,
) -> Result<()> {
    let now = crate::now_ms();
    let mut sources: Vec<(SourceRef, String, String)> = Vec::new();
    let mut pending: Vec<SourceRef> = Vec::new();
    for src in &wf.sources {
        match probe(fleet, &src.agent, &src.task).await {
            Probe::Task(t) => match t.status {
                TaskStatus::Done => {
                    sources.push((src.clone(), "done".into(), t.result.unwrap_or_default()));
                }
                TaskStatus::Failed => {
                    sources.push((src.clone(), "failed".into(), t.error.unwrap_or_default()));
                }
                _ => pending.push(src.clone()),
            },
            Probe::Missing | Probe::Unreachable(_) => pending.push(src.clone()),
        }
    }
    if !pending.is_empty() {
        let woken = wf.wake_at.is_some_and(|t| now >= t);
        if !woken {
            // A source changed shape while we sat at the gate (task vanished,
            // host dropped). Don't fire blind — park back at the gate FOR
            // REAL: the state returns to needs_human and the approval is
            // void (the old note-only stand-in left the row approved, and
            // it would fire without re-approval the moment its vanished
            // sources came back).
            let reason = "sources changed while gated — re-check and re-approve".to_string();
            store.set_needs_human(&wf.id, &reason)?;
            tracing::warn!("drover: workflow {}: {reason}", wf.id);
            // The re-park speaks too (wave 879): the world moved under an
            // approval — that is exactly what the operator must re-check.
            events.push(WfNote {
                agent: None,
                line: park_line(&wf.name, &reason),
            });
            return Ok(());
        }
        // The deadline is the event — the journal carries it here too,
        // mirroring step_armed's wake record (the evidence trail is
        // symmetric: both wake paths are visible in `drover log`).
        let pending_n = pending.len();
        for src in pending {
            sources.push((src, "timeout".into(), "(not terminal at wake)".into()));
        }
        store.record(
            "wake",
            &wf.id,
            &format!("deadline passed with {pending_n} source(s) pending at approve — firing"),
        )?;
    }
    step_dispatch(store, fleet, wf, &sources, initiator, events).await
}

/// First dispatch (`armed`/`approved` via the join or the gate): sends the
/// joined sources' output as prompt context. Retries after a failed verify
/// go through [`step_redispatch`] instead — the sources already rode along.
async fn step_dispatch<F: Fleet>(
    store: &Store,
    fleet: &F,
    wf: &Workflow,
    sources: &[(SourceRef, String, String)],
    initiator: &str,
    events: &mut Vec<WfNote>,
) -> Result<()> {
    let iteration = wf.iterations + 1;
    let prompt = follow_up_prompt(wf, sources, iteration, None);
    // BOUNDED: a frozen dst cannot park the serial tick on the wire
    // timeout — the fire fails in probe time and retries next tick
    // (the wave-104 pattern, applied to the fire path).
    let fire = fleet.dispatch(&wf.dst_agent, &prompt, Some(initiator.to_string()));
    let task_id = match tokio::time::timeout(crate::peer::PROBE_TIMEOUT, fire).await {
        Ok(r) => r?,
        Err(_) => bail!(
            "fire dispatch to {} timed out (probe) — retrying next tick",
            wf.dst_agent
        ),
    };
    if store.set_fired(&wf.id, &task_id, iteration)? {
        events.push(WfNote {
            agent: Some(wf.dst_agent.clone()),
            line: fire_line(
                &wf.name,
                iteration,
                wf.max_iterations,
                &short_id(&task_id),
                &wf.dst_agent,
            ),
        });
        tracing::info!(
            "drover: workflow {} fired: iteration {iteration}/{} → task {task_id} on {}",
            wf.id,
            wf.max_iterations,
            wf.dst_agent
        );
    } else {
        tracing::warn!(
            "drover: workflow {}: lost fire race (state moved elsewhere)",
            wf.id
        );
        stray_fire_cleanup(store, fleet, wf, &task_id, "fire").await;
    }
    Ok(())
}

/// The fire lost the verdict race (the 966 wave): the dispatch is a wire
/// call — a verdict (the operator's cancel, an engine ending) lands while
/// it stands in the host, the guarded write refuses, and the task it just
/// created would run ORPHANED on the dst: its id is nowhere (the cancel
/// sweep hooks `fired_task`, which the refused write left NULL), nobody
/// stops it, its spend is real. The stray gets its stop AT ONCE (bounded
/// like every cancel), and the journal carries both facts — the stray
/// existed, and whether the stop actually landed (the 744 honesty: a down
/// host keeps the task running and the operator must hear that).
async fn stray_fire_cleanup<F: Fleet>(
    store: &Store,
    fleet: &F,
    wf: &Workflow,
    task_id: &str,
    what: &str,
) {
    let cancel = tokio::time::timeout(
        crate::peer::PROBE_TIMEOUT,
        fleet.task_cancel(&wf.dst_agent, task_id),
    )
    .await;
    let words = match cancel {
        Ok(Ok(())) => format!(
            "the {what} lost the verdict race — stray task {} on {} cancelled",
            crate::engine::short_id(task_id),
            wf.dst_agent
        ),
        Ok(Err(e)) => format!(
            "the {what} lost the verdict race — stray task {} on {} KEEPS RUNNING ({e})",
            crate::engine::short_id(task_id),
            wf.dst_agent
        ),
        Err(_) => format!(
            "the {what} lost the verdict race — stray task {} on {} KEEPS RUNNING (the stop timed out)",
            crate::engine::short_id(task_id),
            wf.dst_agent
        ),
    };
    let _ = store.record_new_only("state", &wf.id, &words);
    tracing::warn!("drover: workflow {}: {words}", wf.id);
}

/// A task status as one lowercase word (for notes).
fn status_word(s: TaskStatus) -> &'static str {
    match s {
        TaskStatus::Queued => "queued",
        TaskStatus::Running => "running",
        TaskStatus::Done => "done",
        TaskStatus::Failed => "failed",
    }
}

/// The honest task output for board notes and the verify context: a
/// NON-empty result wins; an empty result must not shadow a real error.
/// Live wave 637/638: the runner printed nothing to stdout, the error said
/// `Error: User not found.` — the board note used to read
/// `(no output; exit 1)` while the transcript had the actual reason.
/// `(no output; …)` stays only when BOTH sides are empty (then the exit
/// code / status word is the only truth there is). ANSI never travels.
fn task_output(task: &AutonomousTask) -> String {
    let result = task
        .result
        .as_deref()
        .map(crate::workflow::strip_ansi)
        .unwrap_or_default();
    let error = task
        .error
        .as_deref()
        .map(crate::workflow::strip_ansi)
        .unwrap_or_default();
    if !result.trim().is_empty() {
        result
    } else if !error.trim().is_empty() {
        error
    } else {
        match task.exit_code {
            Some(code) => format!("(no output; exit {code})"),
            None => format!("(no output; task {})", status_word(task.status)),
        }
    }
}

/// `fired`: poll the follow-up task; terminal → verify or end.
async fn step_fired<F: Fleet>(
    store: &Store,
    fleet: &F,
    wf: &Workflow,
    initiator: &str,
    events: &mut Vec<WfNote>,
) -> Result<()> {
    let Some(task_id) = wf.fired_task.clone() else {
        // Corrupt row (fired without task id): recover by re-dispatching.
        tracing::warn!(
            "drover: workflow {}: fired without task id — re-dispatching",
            wf.id
        );
        return step_redispatch(store, fleet, wf, initiator, None, events).await;
    };
    let task = probe(fleet, &wf.dst_agent, &task_id);
    let task = match task.await {
        Probe::Task(t) => t,
        Probe::Missing => {
            // The end-note rides the board AND the log — it speaks the
            // handle currency (the 811 class), like the resume-arc's own
            // vanished line.
            let note = format!(
                "follow-up task {} vanished on {}",
                short_id(&task_id),
                wf.dst_agent
            );
            store.set_ended(&wf.id, Ending::Failed, Some(&note))?;
            events.push(WfNote {
                agent: Some(wf.dst_agent.clone()),
                line: end_line(&wf.name, Ending::Failed.as_str()),
            });
            return Ok(());
        }
        Probe::Unreachable(e) => {
            let _ = store.set_note(&wf.id, &format!("dst {} unreachable: {e}", wf.dst_agent));
            return Ok(()); // retry next tick
        }
    };
    match task.status {
        TaskStatus::Done | TaskStatus::Failed => {
            // Notes travel to the board and the TUI: no escape codes, and
            // never a dangling "failed: " with nothing after it — and an
            // empty stdout must not shadow the error text (`task_output`).
            let output = task_output(&task);
            if wf.verify.is_none() {
                let (ending, note) = if task.status == TaskStatus::Done {
                    (
                        Ending::Done,
                        format!(
                            "follow-up done: {}",
                            crate::workflow::truncate(&output, 500)
                        ),
                    )
                } else {
                    (
                        Ending::Failed,
                        format!(
                            "follow-up failed: {}",
                            crate::workflow::truncate(&output, 500)
                        ),
                    )
                };
                store.set_ended(&wf.id, ending, Some(&note))?;
                events.push(WfNote {
                    agent: Some(wf.dst_agent.clone()),
                    line: end_line(&wf.name, ending.as_str()),
                });
                tracing::info!("drover: workflow {} ended {ending:?}: {note}", wf.id);
                return Ok(());
            }
            // Guard the transition to verifying, then verify inline.
            if store.transition(&wf.id, "fired", "verifying")? {
                step_verify(
                    store,
                    fleet,
                    wf,
                    initiator,
                    Some(&output),
                    events,
                    task.status == TaskStatus::Failed,
                )
                .await
            } else {
                Ok(())
            }
        }
        // queued / running — keep waiting, and SAY which: the row's plain
        // `fired` reads as stuck while the companion serializes a host's
        // dialogs (the wave-735 live find — one `sleep` task parked every
        // later dispatch invisibly). The word rides the row on change only;
        // the contract detail says `task queued on <host>` / `running`.
        TaskStatus::Queued | TaskStatus::Running => {
            let word = status_word(task.status);
            if wf.fired_task_status.as_deref() != Some(word) {
                store.set_fired_task_status(&wf.id, word)?;
            }
            Ok(())
        }
    }
}

/// `verifying`: run the verify command; exit 0 → done, else loop or exhaust.
/// `prev_output` is the destination's output from this iteration (already
/// known when we transitioned `fired → verifying` in the same tick).
async fn step_verify<F: Fleet>(
    store: &Store,
    fleet: &F,
    wf: &Workflow,
    initiator: &str,
    prev_output: Option<&str>,
    events: &mut Vec<WfNote>,
    followup_failed: bool,
) -> Result<()> {
    let Some(verify) = &wf.verify else {
        // No verify step recorded but we are verifying: treat as done.
        store.set_ended(&wf.id, Ending::Done, Some("verified (no verify step)"))?;
        events.push(WfNote {
            agent: Some(wf.dst_agent.clone()),
            line: end_line(&wf.name, Ending::Done.as_str()),
        });
        return Ok(());
    };
    // BOUNDED (the wave-104/105 pattern, the last unbounded wire call):
    // the host runs the command within its budget; a FROZEN host fails
    // the wire in the budget + probe slack, and the verify retries next
    // tick (the workflow stays verifying).
    let exec = fleet.exec(&verify.agent, &verify.command, VERIFY_TIMEOUT_MS);
    let out = match tokio::time::timeout(
        std::time::Duration::from_millis(VERIFY_WIRE_TIMEOUT_MS),
        exec,
    )
    .await
    {
        Ok(r) => r?,
        Err(_) => bail!(
            "verify exec to {} timed out (wire) — retrying next tick",
            verify.agent
        ),
    };
    // Record the evidence in the run journal (P1.4 dobór): the transcript
    // (`t`) reads these `verify` events — the WHY behind the verdict that
    // the fired task's own output can't show.
    let _ = store.record(
        "verify",
        &wf.id,
        &crate::workflow::verify_detail(&verify.command, out.exit_code, &out.stdout, &out.stderr),
    );
    if out.ok() {
        let stdout = crate::workflow::strip_ansi(out.stdout.trim());
        // The verify verdict is the arbiter — `done` even after a failed
        // follow-up — but the evidence must say BOTH facts: a clean
        // `verified: exit 0` on a failed follow-up read as a success the
        // host never delivered (the 833 live find: the provider-quota
        // failure was invisible on the happy path).
        let mut note = String::from("verified: exit 0");
        if followup_failed {
            let gist = crate::workflow::truncate(prev_output.unwrap_or(""), 200);
            note.push_str(&format!(" — follow-up failed: {gist}"));
        }
        if !stdout.is_empty() {
            note.push_str(&format!(" — {}", crate::workflow::truncate(&stdout, 500)));
        }
        store.set_ended(&wf.id, Ending::Done, Some(&note))?;
        events.push(WfNote {
            agent: Some(wf.dst_agent.clone()),
            line: end_line(&wf.name, Ending::Done.as_str()),
        });
        tracing::info!("drover: workflow {} verified — done", wf.id);
        return Ok(());
    }

    // Verify failed: burn an iteration and loop, or exhaust.
    let stderr = crate::workflow::strip_ansi(out.stderr.trim());
    let tail = format!(
        "verify exit {}{}\n{}",
        out.exit_code,
        if stderr.is_empty() {
            String::new()
        } else {
            format!(" — {}", crate::workflow::truncate(&stderr, 300))
        },
        prev_output
            .map(|p| format!(
                "previous follow-up output:\n{}",
                crate::workflow::truncate(p, 500)
            ))
            .unwrap_or_default(),
    );
    if wf.iterations >= wf.max_iterations {
        let note = format!("verify failed after {} iteration(s): {tail}", wf.iterations);
        store.set_ended(&wf.id, Ending::Exhausted, Some(&note))?;
        events.push(WfNote {
            agent: Some(wf.dst_agent.clone()),
            line: end_line(&wf.name, Ending::Exhausted.as_str()),
        });
        tracing::warn!("drover: workflow {} exhausted: {tail}", wf.id);
        return Ok(());
    }
    tracing::info!(
        "drover: workflow {} verify failed (iteration {}/{}), looping",
        wf.id,
        wf.iterations,
        wf.max_iterations
    );
    // Re-dispatch with the previous failure as context. Sources are already
    // terminal (the join happened) — their output rode along in iteration 1;
    // the verify tail explains this retry.
    step_redispatch(store, fleet, wf, initiator, Some(&tail), events).await
}

/// Re-dispatch a follow-up iteration: `fired|verifying → fired` with a fresh
/// task id. The two callers: the verify-loop (a failed check, iterations
/// remain) and crash recovery (a `fired` row that lost its task id). The
/// sources' output is NOT re-attached — it rode along in the first dispatch;
/// `previous` carries the retry's reason instead.
async fn step_redispatch<F: Fleet>(
    store: &Store,
    fleet: &F,
    wf: &Workflow,
    initiator: &str,
    previous: Option<&str>,
    events: &mut Vec<WfNote>,
) -> Result<()> {
    let iteration = wf.iterations + 1;
    let prompt = follow_up_prompt(wf, &[], iteration, previous);
    // BOUNDED (the wave-104 pattern): the re-fire fails in probe time on
    // a frozen dst and the verify loop retries next tick.
    let fire = fleet.dispatch(&wf.dst_agent, &prompt, Some(initiator.to_string()));
    let task_id = match tokio::time::timeout(crate::peer::PROBE_TIMEOUT, fire).await {
        Ok(r) => r?,
        Err(_) => bail!(
            "re-fire dispatch to {} timed out (probe) — retrying next tick",
            wf.dst_agent
        ),
    };
    if store.redispatch(&wf.id, &task_id, iteration)? {
        events.push(WfNote {
            agent: Some(wf.dst_agent.clone()),
            line: re_fire_line(
                &wf.name,
                iteration,
                wf.max_iterations,
                &short_id(&task_id),
                &wf.dst_agent,
            ),
        });
        tracing::info!(
            "drover: workflow {} re-fired: iteration {iteration}/{} → task {task_id} on {}",
            wf.id,
            wf.max_iterations,
            wf.dst_agent
        );
    } else {
        tracing::warn!(
            "drover: workflow {}: lost re-fire race (state moved)",
            wf.id
        );
        stray_fire_cleanup(store, fleet, wf, &task_id, "re-fire").await;
    }
    Ok(())
}

enum Probe {
    Task(AutonomousTask),
    Missing,
    Unreachable(String),
}

/// Human-readable age ("7h 12m", "2d 3h", "45m") for stall notes and the board.
#[must_use]
pub fn fmt_age(ms: u64) -> String {
    // Sub-minute ages speak in seconds — "0m" told an operator nothing
    // (a 15 s wake deadline rendered as `fires in 0m`; the wave-73 live
    // find). A `42s` uptime or state age reads the same way.
    if ms < 60_000 {
        return format!("{}s", ms / 1000);
    }
    let mins = ms / 60_000;
    let (h, m) = (mins / 60, mins % 60);
    if h >= 24 {
        // The days word saturates at the cell boundary (the 812 lesson:
        // an unclamped days branch rendered `213503982334d 14h` for a
        // huge age and tore every pad it sat in). Numeric words stay
        // within 7 columns (`23h 59m`); `99d+` is honest about "more" —
        // every consumer cell holds its columns on ANY age now.
        let days = h / 24;
        if days > 99 {
            return "99d+".into();
        }
        format!("{}d {}h", days, h % 24)
    } else if h > 0 {
        format!("{h}h {m}m")
    } else {
        format!("{m}m")
    }
}

/// How long until an absolute deadline ("in 5h 3m") — CLI output for `wake_in`.
#[must_use]
pub fn fmt_age_until(deadline: u64) -> String {
    let now = crate::now_ms();
    if deadline <= now {
        "now".into()
    } else {
        format!("in {}", fmt_age(deadline - now))
    }
}

// ============================================================================
// Workflow events in the console journal (P2 #9 dobór)
// ============================================================================

/// One engine-originated journal row: a workflow *lifecycle* event (fire, end,
/// stall). The peer layer only sees connection/roster/task frames — the F3
/// journal would miss exactly what an orchestrator cares about ("did it fire,
/// on which host, how did it end"). Returned from [`tick`] so the peer loop
/// can publish it into the journal via the normal [`crate::peer::Peer::note`]
/// path (no own wire calls).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WfNote {
    /// The host the workflow runs on (destination), or `None` for a decision
    /// made by the orchestrator itself (a stall).
    pub agent: Option<String>,
    /// The human-readable journal row.
    pub line: String,
}

/// Short id for journal rows ("a4f2b8c1") — ids are read by humans here.
#[must_use]
pub fn short_id(id: &str) -> String {
    id.chars().take(8).collect()
}

/// Journal row for a first fire. Pure (unit-tested).
#[must_use]
pub fn fire_line(
    name: &str,
    iteration: u32,
    max_iterations: u32,
    task_short: &str,
    dst: &str,
) -> String {
    format!("workflow {name} fired · iter {iteration}/{max_iterations} → {task_short} on {dst}")
}

/// Journal row for a verify-loop re-fire (same as a fire, with the retry marked).
#[must_use]
pub fn re_fire_line(
    name: &str,
    iteration: u32,
    max_iterations: u32,
    task_short: &str,
    dst: &str,
) -> String {
    format!("workflow {name} re-fired · iter {iteration}/{max_iterations} → {task_short} on {dst}")
}

/// Journal row for a terminal ending. Pure (unit-tested).
#[must_use]
pub fn end_line(name: &str, ending: &str) -> String {
    format!("workflow {name} ended {ending}")
}

/// Journal row for a stall (the orchestrator's own decision — no host).
#[must_use]
pub fn stall_line(name: &str) -> String {
    format!("workflow {name} stalled")
}

/// Journal row for a gate park and for the changed-world re-park (wave
/// 879): the NEEDS YOU was the one lifecycle event the journal was
/// silent about — the help promised the workflow's lifecycle, the park
/// lived only in tracing. Pure (unit-tested).
#[must_use]
pub fn park_line(name: &str, reason: &str) -> String {
    format!("workflow {name} parked at gate: {reason}")
}

/// Journal row for a tick error — the reason RIDES (the row's note
/// column clips; the journal is where the operator reads WHY).
#[must_use]
pub fn tick_error_line(name: &str, err: &str) -> String {
    format!(
        "workflow {name} tick error — {}",
        crate::workflow::truncate(err, 200)
    )
}

/// Journal row for a resumed dialog's START — the toast's very words, so
/// the toast (instant) and the journal (durable) say the same thing. The
/// dialog label is cut CHAR-SAFE on one line (a long title must not wrap
/// the journal row — `truncate`'s newline shape is for notes, not rows).
/// Pure (unit-tested).
#[must_use]
pub fn resume_start_line(dialog: &str, agent: &str, task_id: &str) -> String {
    let label = crate::workflow::strip_ansi(dialog.trim());
    let mut cut: String = label.chars().take(40).collect();
    if label.chars().count() > 40 {
        cut.push('…');
    }
    format!("resumed \"{cut}\" on {agent} → task {}", short_id(task_id))
}

/// Journal row for a resumed dialog's task whose MIDDLE moved: the host's
/// own word (queued / running) rides on change only — a resume stuck
/// behind the host's serialized dialogs is real waiting, and silence
/// would read as dead. Pure (unit-tested).
#[must_use]
pub fn resume_status_line(task_id: &str, word: &str, agent: &str) -> String {
    format!("task {} {word} on {agent}", short_id(task_id))
}

/// Journal row for a resumed dialog's END: the status plus an honest
/// one-line gist of the output (`task_output` — a non-empty result wins,
/// an error is not shadowed, ANSI never travels; newlines collapse — a
/// journal row is ONE line). Empty gist, no dangling dash (the
/// board-notes invariant). Pure (unit-tested).
#[must_use]
pub fn resume_end_line(task_id: &str, status: TaskStatus, output: &str) -> String {
    let flat = crate::workflow::strip_ansi(output.trim())
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let tail: String = flat.chars().take(200).collect();
    if tail.is_empty() {
        format!("task {} ended {}", short_id(task_id), status_word(status))
    } else {
        format!(
            "task {} ended {} — {tail}",
            short_id(task_id),
            status_word(status)
        )
    }
}

/// Poll the store's live resume-tasks (BACKLOG #29): the console or the
/// app continued one of a host's dialogs as an autonomous task, the host
/// queued it — and the END of that work used to be invisible (a toast at
/// start, nothing after; the engine tracked fired WORKFLOW tasks only).
/// Each live row speaks its start line once (an `announced` guard — a
/// boot never re-announces history), then polls like a fired task: done /
/// failed speak the end with the output tail, a vanished task says so,
/// an unreachable host is silence (retry next tick, bounded probe — the
/// same rules a fired task lives by). The row leaves the live list on the
/// end, so a finished resume never burns a wire call again.
async fn step_resume_tasks<F: Fleet>(
    store: &Store,
    fleet: &F,
    events: &mut Vec<WfNote>,
) -> Result<()> {
    for rt in store.live_resume_tasks()? {
        if !rt.announced {
            events.push(WfNote {
                agent: Some(rt.agent.clone()),
                line: resume_start_line(&rt.dialog, &rt.agent, &rt.task_id),
            });
            store.mark_resume_task_announced(rt.id)?;
        }
        match probe(fleet, &rt.agent, &rt.task_id).await {
            Probe::Task(t) => match t.status {
                TaskStatus::Done | TaskStatus::Failed => {
                    let output = task_output(&t);
                    let line = resume_end_line(&rt.task_id, t.status, &output);
                    store.end_resume_task(rt.id, status_word(t.status))?; // The journal line is the gist; the FULL output is the
                                                                          // receipt — recorded as run evidence under the task's
                                                                          // own id, so `drover log <task-id>` reads what the work
                                                                          // actually said (the transcript door a resume has, in
                                                                          // the CLI's scripting surface).
                    let detail = format!(
                        "resumed \"{}\" on {} — {}\n{}",
                        rt.dialog,
                        rt.agent,
                        status_word(t.status),
                        crate::workflow::truncate(&output, 4000)
                    );
                    let _ = store.record("resume-ended", &rt.task_id, &detail);
                    events.push(WfNote {
                        agent: Some(rt.agent.clone()),
                        line,
                    });
                    tracing::info!(
                        "drover: resume task {} on {} ended {}",
                        rt.task_id,
                        rt.agent,
                        status_word(t.status)
                    );
                }
                // queued / running: the END is the news, but the MIDDLE
                // speaks when it MOVES — the companion serializes a host's
                // dialogs, so `queued` is real waiting (the wave-735
                // lesson for fired tasks, resumed dialogs live it too):
                // the word rides on CHANGE only, silence otherwise.
                TaskStatus::Queued | TaskStatus::Running => {
                    let word = status_word(t.status);
                    if rt.status_word.as_deref() != Some(word) {
                        store.set_resume_task_status_word(rt.id, word)?;
                        events.push(WfNote {
                            agent: Some(rt.agent.clone()),
                            line: resume_status_line(&rt.task_id, word, &rt.agent),
                        });
                    }
                }
            },
            Probe::Missing => {
                let line = format!("task {} vanished on {}", short_id(&rt.task_id), rt.agent);
                store.end_resume_task(rt.id, "vanished")?;
                let _ = store.record(
                    "resume-ended",
                    &rt.task_id,
                    &format!("resumed \"{}\" on {} — vanished", rt.dialog, rt.agent),
                );
                events.push(WfNote {
                    agent: Some(rt.agent.clone()),
                    line,
                });
            }
            Probe::Unreachable(_) => {} // retry next tick — not news yet
        }
    }
    Ok(())
}

/// Probe one task with a short deadline (one dead host must not stall a tick).
async fn probe<F: Fleet>(fleet: &F, agent: &str, task_id: &str) -> Probe {
    match tokio::time::timeout(crate::peer::PROBE_TIMEOUT, fleet.task_get(agent, task_id)).await {
        Ok(Ok(Some(t))) => Probe::Task(t),
        Ok(Ok(None)) => Probe::Missing,
        // The real peer answers a MISSING task with an ERROR — its exact
        // words: `<session>: no autonomous task '<id>'` (found live: a
        // vanished task's workflow sat `fired` forever, the note begging
        // "unreachable" while the peer, very much alive, kept saying the
        // task is not there). A definitive not-found from a live peer IS
        // the vanished answer — everything else stays unreachable. The
        // words live in `models::task_get_not_found` (the transcript
        // workers read the same fact the same way).
        Ok(Err(e)) => {
            let text = e.to_string();
            if crate::models::task_get_not_found(&text, task_id) {
                Probe::Missing
            } else {
                Probe::Unreachable(text)
            }
        }
        Err(_) => Probe::Unreachable("probe timed out".into()),
    }
}

/// A UI→engine request: run one wire command on a host through the current
/// peer. The console thread cannot own the peer (the engine loop does), so
/// it funnels commands through here and awaits the oneshot reply.
pub enum UiRequest {
    Cmd {
        agent: String,
        cmd: Command,
        reply: oneshot::Sender<std::result::Result<CommandResult, String>>,
    },
    /// Re-scan one host NOW (CLIs + dialog index) — the console's `d`.
    /// The engine already does this automatically at connect, on join, and
    /// once a minute; this is the manual "go look again".
    Rescan {
        agent: String,
        reply: oneshot::Sender<std::result::Result<(), String>>,
    },
}

impl UiRequest {
    /// The host this request rides to (per-agent lane routing).
    fn agent(&self) -> &str {
        match self {
            UiRequest::Cmd { agent, .. } => agent,
            UiRequest::Rescan { agent, .. } => agent,
        }
    }

    /// Fail the request as "offline" (used when the relay link is down).
    fn fail_offline(self) {
        match self {
            UiRequest::Cmd { reply, .. } => {
                let _ = reply.send(Err("drover is offline (reconnecting)".into()));
            }
            UiRequest::Rescan { reply, .. } => {
                let _ = reply.send(Err("drover is offline (reconnecting)".into()));
            }
        }
    }

    /// Fail the request as "that agent's lane is full" (wave 24 leftover:
    /// one zombie host's stalled wire call must drop THAT host's overflow at
    /// the door, never park the router — and never starve OTHER hosts).
    /// Starts with "engine busy" so `models::is_transport_err` keeps it
    /// unglued from host-path context and the console toasts it honestly.
    fn fail_busy(self) {
        let agent = self.agent().to_string();
        let text = format!(
            "engine busy (agent {agent}'s request lane is full — stalled on a wire call), command dropped"
        );
        match self {
            UiRequest::Cmd { reply, .. } => {
                let _ = reply.send(Err(text));
            }
            UiRequest::Rescan { reply, .. } => {
                let _ = reply.send(Err(text));
            }
        }
    }
}

/// Per-agent serial lanes (wave 24 leftover): requests for different agents
/// ride DIFFERENT lanes, so one zombie host's 60 s wire stall cannot starve
/// another (healthy) host's reads; within one agent the order is preserved
/// (direct-mode keys must not overtake each other on the wire). The router
/// NEVER parks: a lane is joined with `try_send`, and a FULL lane means that
/// agent's wire calls are stuck — its overflow drops at the door with an
/// honest "engine busy", exactly like the console's own bounded send.
struct LaneRouter {
    lanes: std::collections::HashMap<String, mpsc::Sender<UiRequest>>,
}

impl LaneRouter {
    fn new() -> Self {
        Self {
            lanes: Default::default(),
        }
    }

    /// Get the agent's lane (spawning it via `new_lane` on first use) and
    /// enqueue `req`. `true` = queued in the agent's order; `false` = that
    /// agent's lane is full (or dead) — `req` was failed with an honest
    /// "engine busy" and nothing was queued behind the stall.
    fn route(
        &mut self,
        req: UiRequest,
        new_lane: impl FnOnce() -> mpsc::Sender<UiRequest>,
    ) -> bool {
        let agent = req.agent().to_string();
        let lane = if let Some(lane) = self.lanes.get(&agent) {
            lane.clone()
        } else {
            let lane = new_lane();
            self.lanes.insert(agent.clone(), lane.clone());
            lane
        };
        match lane.try_send(req) {
            Ok(()) => true,
            Err(tokio::sync::mpsc::error::TrySendError::Full(req)) => {
                req.fail_busy();
                false
            }
            Err(tokio::sync::mpsc::error::TrySendError::Closed(req)) => {
                // The lane task died (a panic, presumably): evict it so the
                // next request for this agent respawns a fresh lane.
                self.lanes.remove(&agent);
                req.fail_busy();
                false
            }
        }
    }
}

impl UiRequest {
    /// Convenience sender-side constructor.
    pub fn cmd(
        agent: impl Into<String>,
        c: Command,
    ) -> (
        Self,
        oneshot::Receiver<std::result::Result<CommandResult, String>>,
    ) {
        let (tx, rx) = oneshot::channel();
        (
            UiRequest::Cmd {
                agent: agent.into(),
                cmd: c,
                reply: tx,
            },
            rx,
        )
    }
}

/// The long-running engine: connect → tick loop → reconnect, forever.
/// Publishes a [`crate::board::Board`] snapshot after every tick; console
/// [`UiRequest`]s are served by a serial task that owns the channel (see
/// `serve_forever`) — this loop never stands on a request's wire call.
pub async fn run(
    cfg: crate::config::Config,
    store: Arc<Store>,
    board: crate::board::SharedBoard,
    mut wake: mpsc::Receiver<()>,
    req_rx: mpsc::Receiver<UiRequest>,
) {
    const TICK: Duration = Duration::from_secs(5);
    let mut backoff = Duration::from_secs(1);
    const BACKOFF_MAX: Duration = Duration::from_secs(30);
    // How often a host's dialog index is refreshed (the first scan happens
    // right after connect — "at startup, the existing dialogs get indexed").
    const RESCAN_EVERY: Duration = Duration::from_secs(60);
    // BACKLOG #16: requests ride their own SERIAL server, off this loop.
    // Served inline, one dead peer's 60 s wire call stalled tick/publish
    // (the board heartbeat stopped) and backed the queue up until the
    // console parked in the send (`blocking_send`). The watch carries the
    // CURRENT peer; between connections requests fail offline instantly —
    // the old `!peer.alive()` behavior, unchanged.
    let (peer_tx, peer_rx) = tokio::sync::watch::channel::<Option<crate::peer::Peer>>(None);
    tokio::spawn(serve_forever(board.clone(), store.clone(), req_rx, peer_rx));
    loop {
        let peer = match crate::peer::Peer::connect(&cfg).await {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!("drover: connect failed: {e}");
                board.write().await.connected = false;
                // The board still reads the store while offline (see
                // refresh_store_sections): the dial keeps its backoff, the
                // store view keeps the tick pace.
                let dial_at = tokio::time::Instant::now() + backoff;
                loop {
                    let now = tokio::time::Instant::now();
                    if now >= dial_at {
                        break;
                    }
                    refresh_store_sections(&board, &store).await;
                    tokio::time::sleep((dial_at - now).min(TICK)).await;
                }
                backoff = (backoff * 2).min(BACKOFF_MAX);
                continue;
            }
        };
        backoff = Duration::from_secs(1);
        peer_tx.send_replace(Some(peer.clone()));
        {
            let mut b = board.write().await;
            b.connected = true;
            b.room = cfg.room.clone();
            b.session = peer.session().to_string();
            b.me = peer.info().id.clone();
            // A new link is a new world: drop the previous session's scans.
            b.detected.clear();
            b.sessions.clear();
        }
        // Paint the LAST scan's dialogs immediately: the live one lands a
        // moment later (or not at all, if the host is offline/slow), and an
        // empty hosts view is the thing that looks broken.
        match store.cached_sessions() {
            Ok(cached) => {
                let mut b = board.write().await;
                for (agent, list) in cached {
                    b.sessions.insert(
                        agent,
                        crate::board::HostSessions {
                            list,
                            active: Vec::new(),
                        },
                    );
                }
            }
            Err(e) => tracing::warn!("drover: load cached sessions: {e}"),
        }
        // First snapshot + auto-scan kick off immediately, not after one tick.
        publish(&board, &peer, &store).await;
        let mut scanned: std::collections::HashMap<String, std::time::Instant> =
            std::collections::HashMap::new();
        auto_scan(&board, &peer, &store, &mut scanned, RESCAN_EVERY).await;
        loop {
            tokio::select! {
                () = tokio::time::sleep(TICK) => {},
                Some(()) = wake.recv() => {},
                // A dead link fails its requests and reconnects.
                else => break,
            }
            if !peer.alive() {
                tracing::warn!("drover: relay link lost — reconnecting");
                peer.note(None, "relay link lost — reconnecting".into())
                    .await;
                break;
            }
            let mut cooldown: DeliveryCooldown = DeliveryCooldown::default();
            for ev in tick_at(
                &store,
                &peer,
                &cfg.id,
                crate::now_ms(),
                STALL_AFTER_MS,
                &mut cooldown,
            )
            .await
            {
                // Workflow lifecycle (fires, ends, stalls) → the console
                // journal, through the same `note` path as scans so the F3
                // view shows the whole story of the fleet.
                peer.note(ev.agent, ev.line).await;
            }
            publish(&board, &peer, &store).await;
            auto_scan(&board, &peer, &store, &mut scanned, RESCAN_EVERY).await;
        }
        // Stop serving console requests on the dead peer: they fail
        // offline at the serial server until the next link is up.
        peer_tx.send_replace(None);
        board.write().await.connected = false;
        // Give the socket tasks a moment to wind down before re-dialing.
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// Serial UI-request server, one lane PER AGENT (wave 24 leftover): requests
/// for different hosts ride different lanes, so one zombie host's 60 s wire
/// stall cannot starve another (healthy) host's reads — the wave-24 live run
/// showed exactly that: a re-scan at a `SIGSTOPped` companion froze the screen
/// of the OTHER host for the whole stall. Within one agent the order is
/// preserved (direct-mode keys must not overtake each other on the wire).
/// It owns the request channel so the tick/publish loop NEVER stands on a
/// request's wire call — the board heartbeat keeps beating. The console
/// bounds its own waits, a full outer channel drops at the console's door
/// (`models::send_bounded`), and a full per-agent lane drops at the lane's
/// door with an honest "engine busy" (`UiRequest::fail_busy`).
async fn serve_forever(
    board: crate::board::SharedBoard,
    store: std::sync::Arc<Store>,
    mut req_rx: mpsc::Receiver<UiRequest>,
    mut peer_rx: tokio::sync::watch::Receiver<Option<crate::peer::Peer>>,
) {
    let mut router = LaneRouter::new();
    while let Some(req) = req_rx.recv().await {
        // Link down (or not up yet): fail offline here, no lane is spawned
        // — the fast-fail contract is unchanged from the single-lane days.
        if !peer_rx
            .borrow_and_update()
            .as_ref()
            .is_some_and(super::peer::Peer::alive)
        {
            req.fail_offline();
            continue;
        }
        let peer_for_lanes = peer_rx.clone();
        let spawn_lane = {
            let board = board.clone();
            let store = store.clone();
            move || {
                let (tx, mut rx) = mpsc::channel::<UiRequest>(64);
                let board = board.clone();
                let store = store.clone();
                let mut peer_rx = peer_for_lanes.clone();
                tokio::spawn(async move {
                    while let Some(req) = rx.recv().await {
                        let peer = peer_rx.borrow_and_update().clone();
                        match peer {
                            Some(peer) if peer.alive() => serve(&peer, &board, &store, req).await,
                            _ => req.fail_offline(),
                        }
                    }
                });
                tx
            }
        };
        router.route(req, spawn_lane);
    }
}

/// Auto-index the fleet: for every command-accepting agent in the roster
/// (ourselves excluded — drover never executes peer commands) that wasn't
/// scanned yet — or was scanned more than `every` ago — spawn a scan: the
/// CLIs on the host and its existing dialogs. The remote agent already
/// maintains the full-text index of its host's AI-chat history; drover just
/// asks it for the list (`SessionList`) — no manual "detect" anywhere.
async fn auto_scan(
    board: &crate::board::SharedBoard,
    peer: &crate::peer::Peer,
    store: &Arc<Store>,
    scanned: &mut std::collections::HashMap<String, std::time::Instant>,
    every: Duration,
) {
    let me = peer.info().id.clone();
    for a in peer.roster().await {
        if a.id == me || !a.accepts_commands {
            continue;
        }
        let fresh = scanned.get(&a.id).is_some_and(|t| t.elapsed() < every);
        if !fresh {
            scanned.insert(a.id.clone(), std::time::Instant::now());
            tokio::spawn(scan_agent(
                board.clone(),
                peer.clone(),
                store.clone(),
                a.id.clone(),
            ));
        }
    }
}

/// Scan one host: detect its CLIs (one exec round trip), then index its
/// dialogs (`SessionList`). Both land in the board for the console to read.
async fn scan_agent(
    board: crate::board::SharedBoard,
    peer: crate::peer::Peer,
    store: std::sync::Arc<Store>,
    agent: String,
) {
    // 1) CLIs on the host — the same probe the console used to run by hand.
    let detected = match peer
        .command(
            &agent,
            Command::Exec {
                command: crate::models::detect_command().into(),
                timeout_ms: Some(15_000),
                cwd: None,
            },
        )
        .await
    {
        Ok(CommandResult::Exec {
            stdout,
            exit_code: 0,
            ..
        }) => crate::models::parse_detect(&stdout),
        // A failed probe still marks the host scanned (an empty result) —
        // otherwise every tick would re-probe a dead host.
        _ => Vec::new(),
    };
    let n_clis = detected.len();
    board.write().await.detected.insert(agent.clone(), detected);

    // 2) The host's indexed dialogs (the remote agent's own history index).
    // A failure is RECORDED, not swallowed: a host whose scan keeps failing
    // used to look identical to one that was still indexing.
    let (n_dialogs, n_active) = match peer.command(&agent, Command::SessionList).await {
        Ok(CommandResult::SessionList { sessions, active }) => {
            let (n_d, n_a) = (sessions.len(), active.len());
            let sessions_for_cache = sessions.clone();
            let mut b = board.write().await;
            b.sessions.insert(
                agent.clone(),
                crate::board::HostSessions {
                    list: sessions,
                    active,
                },
            );
            b.scan_err.remove(&agent);
            drop(b);
            // Keep the cache warm: the next drover start paints these dialogs
            // before the first live scan (and even if the host is offline).
            if let Err(e) = store.replace_sessions(&agent, &sessions_for_cache) {
                tracing::warn!("drover: cache sessions of {agent}: {e}");
            }
            (n_d, n_a)
        }
        Ok(other) => {
            let msg = format!("unexpected answer: {other:?}");
            board.write().await.scan_err.insert(agent.clone(), msg);
            (0, 0)
        }
        Err(e) => {
            board
                .write()
                .await
                .scan_err
                .insert(agent.clone(), e.to_string());
            (0, 0)
        }
    };
    // What the scan found lands in the journal — a host that failed to scan
    // shows up as "0 clis · 0 dialogs" instead of silently vanishing. The
    // row names the host the operator sees, not the raw agent uuid.
    let name = peer
        .roster()
        .await
        .iter()
        .find(|a| a.id == agent)
        .map(|a| a.name.clone())
        .unwrap_or(agent);
    peer.note(
        Some(name),
        format!("scanned · {n_clis} clis · {n_dialogs} dialogs · {n_active} live"),
    )
    .await;
}

/// The letter path's send-only verdict: a UNIQUE send-only name (or an
/// exact id) dies with the roster's words BEFORE the wire — a letter to it
/// can never be delivered, and every knock burns PROBE_TIMEOUT of tick
/// time. An AMBIGUOUS name is not a proven send-only (one of the twins may
/// run): no refusal — the letter stays queued and the dispatch speaks the
/// ambiguity words. Same rule as `rescan_gate`; the address resolution is
/// [`crate::peer::resolve_target`], the one truth for every wire address.
fn send_only_words(roster: &[remote_agents_shared::AgentInfo], agent: &str) -> Option<String> {
    let target = crate::peer::resolve_target(roster, agent).ok()?;
    roster
        .iter()
        .find(|a| a.id == target)
        .filter(|a| !a.accepts_commands)
        .map(|a| format!("{} is send-only (it runs nothing)", a.name))
}

/// Answer one UI request through the live peer.
/// SEND-ONLY gate for the manual re-scan (wave 28 lead): a peer that accepts
/// no commands cannot be scanned — the scan's wire calls would ride that
/// agent's lane for nothing (each up to the peer's command timeout). Hosts
/// not in the roster keep the old path (the scan fails honestly on its own),
/// and an AMBIGUOUS name keeps it too — one of the twins may accept the
/// scan; the wire judges, the same rule the letter path follows.
/// `Ok` = scan it; `Err(text)` = fail the request with this text.
fn rescan_gate(roster: &[remote_agents_shared::AgentInfo], agent: &str) -> Result<(), String> {
    // An AMBIGUOUS name is not a proven send-only (one of the twins may
    // accept the scan) — the scan rides and the wire names the ambiguity,
    // the same rule the letter path follows.
    let Ok(target) = crate::peer::resolve_target(roster, agent) else {
        return Ok(());
    };
    match roster.iter().find(|a| a.id == target) {
        Some(a) if !a.accepts_commands => Err(format!("{} is send-only (it runs nothing)", a.name)),
        _ => Ok(()),
    }
}

/// The scan's ADDRESS, resolved once (the wave-913 tail of the 909 family):
/// a UNIQUE name resolves to the host's id — the keyspace every reader
/// reads (`board.detected/sessions/scan_err` and the store's dialog cache
/// are keyed by id; a name-keyed write is a corner nobody sees, and two
/// same-named hosts overwrite each other in it). An exact id passes
/// through, an unknown string rides (the relay names the miss — the old
/// honest failure), and an AMBIGUOUS name rides too: the pinned 909 rule,
/// the wire judges (peer.command refuses it instantly with the resolver's
/// own words).
fn scan_target(roster: &[remote_agents_shared::AgentInfo], agent: &str) -> String {
    crate::peer::resolve_target(roster, agent).unwrap_or_else(|_| agent.to_string())
}

async fn serve(
    peer: &crate::peer::Peer,
    board: &crate::board::SharedBoard,
    store: &Arc<Store>,
    req: UiRequest,
) {
    match req {
        UiRequest::Cmd { agent, cmd, reply } => {
            let res = peer.command(&agent, cmd).await.map_err(|e| e.to_string());
            let _ = reply.send(res);
        }
        UiRequest::Rescan { agent, reply } => {
            // Skip the dedup map deliberately: a manual scan is a manual scan.
            let roster = peer.roster().await;
            if let Err(text) = rescan_gate(&roster, &agent) {
                let _ = reply.send(Err(text));
                return;
            }
            // One roster read serves both the gate and the address: the
            // scan writes under the host's ID (scan_target), so a
            // name-carried request (the app's fleet rescan) lands where
            // the readers read.
            let target = scan_target(&roster, &agent);
            scan_agent(board.clone(), peer.clone(), store.clone(), target).await;
            let _ = reply.send(Ok(()));
        }
    }
}

/// The board's stable agent order: hosts you can drive first (by name),
/// send-only peers (this orchestrator) last. The relay's roster arrives in
/// join order, which shuffles on every reconnect — a list that jumps under
/// the cursor is unusable. The sort is STABLE: equal keys keep join order.
pub(crate) fn sort_roster_stably(roster: &mut [crate::AgentInfo]) {
    roster.sort_by(|a, b| {
        (!a.accepts_commands, a.name.to_lowercase(), a.id.clone()).cmp(&(
            !b.accepts_commands,
            b.name.to_lowercase(),
            b.id.clone(),
        ))
    });
}

/// Refresh the board snapshot (roster, journal, workflows, messages).
pub async fn publish(board: &crate::board::SharedBoard, peer: &crate::peer::Peer, store: &Store) {
    let mut roster = peer.roster().await;
    sort_roster_stably(&mut roster);
    // P2 #9 добор: the FULL peer journal window reaches the board —
    // the old 40 hid events 41..200 that the peer was still keeping.
    let events = peer.events(crate::peer::JOURNAL_WINDOW).await;
    let workflows = store.list().unwrap_or_default();
    let envelopes = store.envelopes().unwrap_or_default();
    // The per-host maps' keyspace is the roster's ids (wave 913): stale
    // keys — an old name-keyed scan, a host that left — die every publish.
    let ids: Vec<String> = roster.iter().map(|a| a.id.clone()).collect();
    let mut b = board.write().await;
    b.agents = roster;
    b.retain_roster_hosts(&ids);
    // P2 #9 dobór: the board ACCUMULATES the journal across reconnects —
    // a fresh peer's empty window no longer wipes the F3 history.
    b.journal = crate::board::merge_journal(&b.journal, &events, crate::board::JOURNAL_BOARD_CAP);
    b.workflows = workflows;
    b.envelopes = envelopes;
    b.updated_at = crate::now_ms();
}

/// The room is down, the store is not: the board still reads the store's
/// own truth while offline. Without this the board froze at its last
/// online snapshot — a workflow armed offline (a LOCAL store write) never
/// reached [2] and a queued letter never reached the inbox, while the arm
/// toast promised what the board denied (`drover list` agreed with the
/// store, the screen did not). Only the store-backed sections move: the
/// roster and the journal are the room's words (offline they keep their
/// last state) and `connected` stays false — the honest offline marker.
/// The machine itself (park/fire/verify) stays online-only: offline
/// probes would void approvals and re-judge verdicts on a dead wire
/// (unreachable sources re-park at the gate — the wire stays the judge
/// of everything else); a row armed offline sits `armed` until the link
/// returns, and the first online tick judges it.
async fn refresh_store_sections(board: &crate::board::SharedBoard, store: &Store) {
    let workflows = store.list().unwrap_or_default();
    let envelopes = store.envelopes().unwrap_or_default();
    let mut b = board.write().await;
    b.workflows = workflows;
    b.envelopes = envelopes;
    b.updated_at = crate::now_ms();
}

// ============================================================================
// Tests: the state machine against a fake fleet
// ============================================================================

#[cfg(test)]
mod tests {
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
    }

    use std::collections::VecDeque;

    // === resume-task tracking (BACKLOG #29) ================================

    /// A fleet whose task_get ALWAYS errors — the unreachable host (link
    /// down / frozen peer) the probe must bound and the step must forgive.
    struct DeadProbeFleet;
    impl Fleet for DeadProbeFleet {
        async fn task_get(&self, _a: &str, _t: &str) -> Result<Option<AutonomousTask>> {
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
        let fleet =
            FakeFleet::with_task("local", "task-aaaa1111-…", TaskStatus::Done, "alive-again");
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

    fn tmp_store(tag: &str) -> Store {
        let dir = std::env::temp_dir().join(format!(
            "drover-engine-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        Store::load(dir.join("w.db"))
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
        // The retry prompt carries the verify failure context.
        let p2 = fleet.dispatched.lock().unwrap()[1].1.clone();
        assert!(p2.contains("previous iteration failed verify"));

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
            Some("waiting: 0/1 sources terminal — dst web-2 unreachable: not connected"),
            "the witness rides the progress note, got {:+?}",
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
    #[tokio::test]
    async fn a_frozen_dst_cannot_park_the_fire() {
        use std::future::pending;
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
}

#[cfg(test)]
mod roster_tests {
    use super::*;

    fn peer(id: &str, name: &str, accepts: bool) -> crate::AgentInfo {
        crate::AgentInfo {
            id: id.into(),
            name: name.into(),
            mode: crate::remote_agents_shared::AgentMode::Bypass,
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "h".into(),
            tags: Vec::new(),
            platform: Default::default(),
            version: "0.1.52".into(),
            autonomous: false,
            accepts_commands: accepts,
            connected_at: 0,
            connections: None,
            session_id: None,
            update_available: None,
        }
    }

    #[test]
    fn the_roster_is_stable_drivable_first_self_last() {
        // The README contract: "drivable hosts first, this orchestrator
        // last" — and the order never shuffles on re-connect (equal keys
        // keep join order: the sort is stable).
        let mut roster = vec![
            peer("z", "zeta", false),   // send-only
            peer("a", "alpha", true),   // drivable
            peer("d", "drover", false), // THIS orchestrator
            peer("b", "beta", true),    // drivable
            peer("y", "zeta", false),   // send-only, same name as zeta
        ];
        sort_roster_stably(&mut roster);
        let order: Vec<String> = roster.iter().map(|p| p.id.clone()).collect();
        assert_eq!(
            order,
            vec!["a", "b", "d", "y", "z"],
            "drivable by name first, send-only after; the id breaks name ties"
        );
        // Re-sorting the already-sorted roster is a no-op (deterministic).
        sort_roster_stably(&mut roster);
        let again: Vec<String> = roster.iter().map(|p| p.id.clone()).collect();
        assert_eq!(order, again);
    }
}
