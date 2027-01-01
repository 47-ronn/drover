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
    /// The host's task list (the short-token source resolution reads it:
    /// the wire matches FULL ids exactly, the console's id vocabulary is
    /// the id8). The default does not serve it — a fleet that cannot list
    /// says so, and the short token degrades to the honest unreachable
    /// witness instead of a silent miss.
    async fn task_list(&self, _agent: &str) -> Result<Vec<AutonomousTask>> {
        bail!("task_list is not served by this fleet");
    }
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

    async fn task_list(&self, agent: &str) -> Result<Vec<AutonomousTask>> {
        match self.command(agent, Command::TaskList).await {
            Ok(CommandResult::TaskList { tasks }) => Ok(tasks),
            Ok(other) => bail!("unexpected TaskList answer from {agent}: {other:?}"),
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

/// The poll pacing: `true` = this knock may ride now. One law for every
/// wire poll (the letters' dispatch, the fires, the task-status probes):
/// a poll that FAILED the wire arms the house window
/// ([`DELIVERY_RETRY_COOLDOWN_MS`]) — a dead or frozen host is not
/// re-probed every pass. The retries themselves held the wedged queue
/// saturated (#83), and each frozen-host probe stands the serial tick
/// still for the probe's whole bound — pacing is what keeps one sick
/// host from slowing every other row's pass.
pub(crate) fn poll_knocks(cooldown: &DeliveryCooldown, key: &str, now: u64) -> bool {
    now >= cooldown.get(key).copied().unwrap_or(0)
}

/// Arm the window after a failed poll: the next knock for `key` waits
/// [`DELIVERY_RETRY_COOLDOWN_MS`]. The tick's own `now` judges (the
/// clock family's law — injected in tests, real ms in the run loop).
pub(crate) fn poll_failed(cooldown: &mut DeliveryCooldown, key: &str, now: u64) {
    cooldown.insert(key.to_string(), now + DELIVERY_RETRY_COOLDOWN_MS);
}

/// The source probe's pacing key: the workflow AND the host. Hosts are
/// independent (one dead source host must never pace another source's
/// join detection), and the workflow owns its window (two workflows on
/// one host pace separately) — the whole id is never the key (BACKLOG
/// #84, the fourth poll carrier).
pub(crate) fn source_poll_key(wf_id: &str, agent: &str) -> String {
    format!("{wf_id}|{agent}")
}

/// What every step holds beyond its own row — the tick's shared hands:
/// the journal mouth, the fire pacing (the letters' cooldown map, keyed
/// by workflow id for fires) and the tick's clock (real ms in the run
/// loop, injected in tests — the stall sweep's clock family). One struct
/// keeps the step signatures under the lint's seven while the pacing
/// rides them all (BACKLOG #83).
pub(crate) struct TickHands<'a> {
    pub(crate) events: &'a mut Vec<WfNote>,
    pub(crate) cooldown: &'a mut DeliveryCooldown,
    pub(crate) now: u64,
}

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
/// The stall sweep: a waiting state (armed/approved/fired/verifying) with
/// no transition for `stall_after` ends `stalled` with the tick's own
/// words. `needs_human` waits on a person, not on the fleet — never
/// auto-stalls (the invariant, offline too). Pure store + clock: the
/// online tick runs it before the step loop, and the run loop's OFFLINE
/// branch runs it every pass (BACKLOG #46's remainder, the owner's
/// «тик офлайн» word) — the deadline is a wall-clock fact, not a wire
/// fact, so a stale row ends while the link is down instead of lying
/// `armed` until the relay returns. The REST of the machine stays
/// online-only: fires, polls and verify are the wire's judgment, and the
/// wire-holds word (1193) keeps speaking for rows that wait on the link.
pub(crate) fn sweep_stalled(store: &Store, now: u64, stall_after: u64) -> Vec<WfNote> {
    let mut events: Vec<WfNote> = Vec::new();
    let Ok(active) = store.list_active() else {
        return events;
    };
    for wf in active {
        // Unreadable rows are not stallable — the tick's own note speaks
        // for them (this sweep never guesses at a state it cannot parse).
        let Some(state) = wf.state_of() else {
            continue;
        };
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
                line: stall_line_why(&wf.name, &note),
            });
            tracing::warn!("drover: workflow {} stalled: {}", wf.id, note);
        }
    }
    events
}

/// The offline park: a gated arm with NO sources is vacuously met — a
/// store fact, not a wire fact — so the gate parks it while the link is
/// down and the `!! 1 needs you` badge speaks without the network (the
/// option-(б) slice of BACKLOG #46: the operator arms offline, the badge
/// answers offline). The words are the online park's own. A join over
/// sources does NOT park offline — its sources' verdicts are the room's
/// words, and firing blind is exactly what the wire must judge; an
/// UNGATED arm does not fire offline either (the fire is a dispatch, the
/// dispatch is the wire — step_dispatch's ordering stands). `needs_human`
/// never stalls and never re-parks here: this leg only turns a waiting
/// gate into a parked one, once.
pub(crate) fn park_vacuous_offline(store: &Store) -> Vec<WfNote> {
    let mut events: Vec<WfNote> = Vec::new();
    let Ok(active) = store.list_active() else {
        return events;
    };
    for wf in active {
        if !wf.require_gate || !wf.sources.is_empty() {
            continue;
        }
        if wf.state_of() != Some(WfState::Armed) {
            continue;
        }
        let reason = "no sources — the join is vacuously met: approve to dispatch".to_string();
        if store.set_needs_human(&wf.id, &reason).unwrap_or(false) {
            events.push(WfNote {
                agent: None,
                line: park_line(&wf.name, &reason),
            });
            tracing::info!(
                "drover: workflow {} parked at gate (offline): {reason}",
                wf.id
            );
        }
    }
    events
}

pub(crate) async fn tick_at<F: Fleet>(
    store: &Store,
    fleet: &F,
    initiator: &str,
    now: u64,
    stall_after: u64,
    cooldown: &mut DeliveryCooldown,
) -> Vec<WfNote> {
    // The stall sweep FIRST, as its own function — the same sweep the
    // offline branch of the run loop calls (one implementation, two
    // callers: online rows and offline rows end with the same words).
    // The step loop re-loads: a swept row is ended and the list is
    // shorter.
    let mut events = sweep_stalled(store, now, stall_after);
    let active = match store.list_active() {
        Ok(a) => a,
        Err(e) => {
            tracing::warn!("drover tick: load workflows: {e:#}");
            return events;
        }
    };
    for wf in active {
        // Corrupt state row: not actionable — park it with a note (one write).
        let Some(state) = wf.state_of() else {
            let _ = store.set_note(&wf.id, "state unreadable — ignored by the engine");
            continue;
        };
        // The tick's shared hands: the journal mouth, the fire pacing and
        // the clock — rebuilt per row from the tick's own locals (the
        // map's entries SURVIVE rows: the pacing lives in the run loop's
        // map, this is only a fresh borrow each pass).
        let mut hands = TickHands {
            events: &mut events,
            cooldown: &mut *cooldown,
            now,
        };

        let res = match state {
            WfState::Armed => step_armed(store, fleet, &wf, initiator, &mut hands).await,
            WfState::Approved => step_approved(store, fleet, &wf, initiator, &mut hands).await,
            WfState::Fired => step_fired(store, fleet, &wf, initiator, &mut hands).await,
            WfState::Verifying => {
                // Resumed verify: the follow-up's own verdict is not in
                // hand here (no TaskGet on this path) — the note stays
                // silent about it rather than guessing.
                step_verify(store, fleet, &wf, initiator, None, &mut hands, false).await
            }
            WfState::NeedsHuman { .. } => Ok(()), // a human holds the next step
            WfState::Ended { .. } => Ok(()),      // filtered out, kept exhaustive
        };
        if let Err(e) = res {
            // The chain rides both mouths (the 1299 law: the cause must
            // not live only on the deeper level): a store failure wraps
            // its reason in context ("insert workflow" over the sqlite
            // word) — `{e:#}` is the whole chain, `{e}` would say only
            // "insert workflow" and leave the operator guessing.
            tracing::warn!("drover: workflow {}: {e:#}", wf.id);
            // The reason travels: the journal hears the tick error ONCE
            // per new reason (the tick re-errors every pass — a line per
            // tick would flood the journal; a changed reason speaks
            // again, and a success erases the note so the next failure
            // speaks from scratch).
            let note = format!("tick error: {e:#}");
            if wf.note.as_deref() != Some(note.as_str()) {
                hands.events.push(WfNote {
                    agent: Some(wf.dst_agent.clone()),
                    line: tick_error_line(&wf.name, &format!("{e:#}")),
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
            // The stop carrier of the letters' honesty (wave 1009): a
            // roster-PROVEN send-only dst can never receive the stop —
            // the sweep closes its arc with the roster's words instead
            // of knocking every tick forever. The task KEEPS RUNNING
            // there and the words must say so (the 744 honesty): the
            // host's own limits end it, or a hand stops it if the peer
            // rejoins command-capable. The row's verdict (ended:
            // cancelled) stands either way.
            if let Some(why) = fleet.delivery_refusal(&wf.dst_agent).await {
                let _ = store.record(
                    "task-cancel",
                    &wf.id,
                    &format!(
                        "the stop can never land on {}: {why} — the task keeps running there",
                        wf.dst_agent
                    ),
                );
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
                            &format!(
                                "the stop did not land on {}: {e:#} — retrying",
                                wf.dst_agent
                            ),
                        );
                        tracing::warn!("drover: workflow {}: task cancel: {e:#}", wf.id);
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
    deliver_envelopes(store, fleet, initiator, cooldown, now).await;
    collect_replies(store, fleet, cooldown, now).await;
    // Resume-tasks (BACKLOG #29): the same end-to-end honesty a fired task
    // gets — the journal speaks the start (once) and the end (status + tail);
    // the stall ceiling rides the same clock and budget (wave 1022).
    if let Err(e) = step_resume_tasks(store, fleet, &mut events, cooldown, now, stall_after).await {
        tracing::warn!("drover: resume tasks: {e:#}");
    }
    events
}

/// One engine pass with the board kept live DURING it (wave 1040): the
/// tick runs INLINE — a verify exec is bounded by the wire budget, not
/// by a blink — and a publish only after the pass would hide whatever
/// the store learned meanwhile. The live find: the board kept saying
/// `fired → local · task running` for the whole verify window while the
/// engine was verifying (the store said `verifying` from the transition
/// on) — the holder vocabulary (`→ verify`) was unreachable for any
/// verify longer than the publish gap. While the tick future is still
/// pending, `publish()` fires on `cadence`; the caller's own post-tick
/// publish stays (it is idempotent and carries the pass's aftermath).
/// The closure form keeps the room's publish (roster + journal) out of
/// tests: they pass a store-only painter instead.
pub(crate) async fn tick_published<F, P, Fut>(
    store: &Store,
    fleet: &F,
    initiator: &str,
    stall_after: u64,
    cooldown: &mut DeliveryCooldown,
    cadence: std::time::Duration,
    mut publish: P,
) -> Vec<WfNote>
where
    F: Fleet,
    P: FnMut() -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    let tick_fut = tick_at(
        store,
        fleet,
        initiator,
        crate::now_ms(),
        stall_after,
        cooldown,
    );
    tokio::pin!(tick_fut);
    loop {
        tokio::select! {
            events = &mut tick_fut => return events,
            () = tokio::time::sleep(cadence) => publish().await,
        }
    }
}

/// Deliver every queued envelope: message-wrapped prompt → `TaskDispatch` on the
/// destination. A dispatch failure keeps it queued (retry next tick); a
/// success marks it delivered with its task id.
async fn deliver_envelopes<F: Fleet>(
    store: &Store,
    fleet: &F,
    initiator: &str,
    cooldown: &mut DeliveryCooldown,
    now: u64,
) {
    let queued = match store.queued_envelopes() {
        Ok(q) => q,
        Err(e) => {
            tracing::warn!("drover: load envelopes: {e:#}");
            return;
        }
    };
    for env in queued {
        // The pacing: a failed destination is not knocked every tick —
        // the serial tick would starve behind each frozen wire call
        // (the wave-24 residual, softened here). The TICK's own clock
        // judges the window — the same injected `now` the fires and the
        // stall sweep ride (one clock per tick, the family's law).
        let earliest = cooldown.get(&env.id).copied().unwrap_or(0);
        if now < earliest {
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
                    Err(e) => tracing::warn!("drover: envelope {}: mark delivered: {e:#}", env.id),
                }
            }
            Ok(Err(e)) => {
                // Destination down / rejects: keep queued, retry after the
                // cooldown. The retry is recorded ONLY when the reason
                // differs from the newest event (the wave-81 dedup) — and
                // ONLY on a still-queued envelope: a withdrawn letter's
                // trail must not end with "retrying" (a promise nothing
                // keeps; the live find in wave 898).
                cooldown.insert(env.id.clone(), now + DELIVERY_RETRY_COOLDOWN_MS);
                if store.envelope_is_queued(&env.id).unwrap_or(false) {
                    let _ = store.record_new_only(
                        "message",
                        &env.id,
                        &format!("delivery retry: {e:#}"),
                    );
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
                cooldown.insert(env.id.clone(), now + DELIVERY_RETRY_COOLDOWN_MS);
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
async fn collect_replies<F: Fleet>(
    store: &Store,
    fleet: &F,
    cooldown: &mut DeliveryCooldown,
    now: u64,
) {
    let delivered = match store.delivered_envelopes() {
        Ok(d) => d,
        Err(e) => {
            tracing::warn!("drover: load delivered envelopes: {e:#}");
            return;
        }
    };
    // The reaper's knowledge for this tick: the boot reap is written once
    // at startup, before any tick — one read here, not one per letter.
    let boot_reap = store.last_boot_reap().ok().flatten();
    for env in delivered {
        let Some(task_id) = env.task_id.clone() else {
            let _ = store.set_envelope_failed(&env.id, "delivered without a task id");
            continue;
        };
        // The poll's pacing (the #83 family): a host that failed the last
        // probe is not re-probed every pass — the first poll rides at
        // once (the map is empty for a fresh letter).
        if !poll_knocks(cooldown, &env.id, now) {
            continue;
        }
        match probe(fleet, &env.to_agent, &task_id).await {
            Probe::Task(t) => match t.status {
                TaskStatus::Done => {
                    let reply = t.result.unwrap_or_default();
                    if let Err(e) = store.set_envelope_replied(&env.id, &reply) {
                        tracing::warn!("drover: envelope {}: record reply: {e:#}", env.id);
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
                // The reaper's third hand (the 1349 promise reaching the
                // letters): a letter delivered to `local` BEFORE the boot
                // reap ran under the reaped orphan companion — its executor
                // tree died with the group kill (/proc-proven), the answer
                // can never come, and the peer's registry may still call the
                // corpse `running` (#74). The console knows the death it
                // made: flip the row ✗ honestly now instead of holding the
                // letter hostage until the operator guesses. The stamp is
                // unknown (or missing) — nothing is proven, the plain wait
                // stands; a remote destination never was the local
                // companion's executor.
                TaskStatus::Queued | TaskStatus::Running => {
                    let reaped_executor =
                        if t.status == TaskStatus::Running && env.to_agent == "local" {
                            boot_reap.filter(|(_, reap_at)| {
                                env.delivered_at.is_some_and(|at| at > 0 && at < *reap_at)
                            })
                        } else {
                            None
                        };
                    if let Some((reap_pid, _reap_at)) = reaped_executor {
                        let why = format!(
                            "letter task {} died with the reaped orphan companion (pid {reap_pid}): the console restarted uncleanly and the boot reaped its executor — the answer cannot come",
                            short_id(&task_id),
                        );
                        let _ = store.set_envelope_failed(&env.id, &why);
                        tracing::info!(
                            "drover: message {} died with the reaped executor: {why}",
                            env.id
                        );
                        continue;
                    }
                }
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
                // The window arms on ANY unreachable answer — the wire
                // fact — while the WORD stays gated on a still-delivered
                // letter (the 898 rule: no promise after a verdict).
                poll_failed(cooldown, &env.id, now);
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
/// or dispatch. The wake condition ([`Workflow::wake_at`], drover's
/// "wake when time passes") fires the join even while sources are pending —
/// whatever finished rides along, everything else is marked `timeout` in the
/// context.
async fn step_armed<F: Fleet>(
    store: &Store,
    fleet: &F,
    wf: &Workflow,
    initiator: &str,
    hands: &mut TickHands<'_>,
) -> Result<()> {
    // The tick's hands, borrowed apart: the body keeps its own
    // dialect (events, cooldown, now) and `hands` rides onward.
    let TickHands {
        events,
        cooldown,
        now,
    } = &mut *hands;
    let now = *now;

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
        return join_met(store, fleet, wf, &[], false, initiator, hands).await;
    }

    let mut joined: Vec<(SourceRef, String, String)> = Vec::new();
    let mut failed: Option<(SourceRef, String)> = None;
    // EVERY failed source counts toward "terminal" in the waiting note:
    // the old count said `joined.len()` only, so a row with a failed
    // source read "0/2 sources terminal" while one had already failed —
    // and the wake fire then said "1/2 sources pending" about the SAME
    // row (the words contradicted each other across time; the 153/154
    // honesty class: the display never rounds the truth down).
    let mut failed_n: usize = 0;
    let mut pending: Vec<SourceRef> = Vec::new();
    // The honesty witness (the wave-969 class, the armed carrier of the
    // 732/968 silence family): the progress note must not read as "the
    // sources are still running" when the poll cannot even ASK (the host
    // unreachable) or the host answered the task is not there (missing).
    // The fired carrier speaks its unreachable the same way (the row's
    // note, `dst {agent} unreachable: {e}` — there the label is true:
    // that probe IS on the dst). One word per pass, the FIRST fact in
    // probe order; the note is a status, not an event — no journal line
    // rides it (no flood, the 81 rule).
    let mut unreachable: Option<(String, String)> = None; // (agent, err)
    let mut not_found: Option<(String, String)> = None; // (agent, id8)
    let mut ambiguous: Option<(String, String, usize)> = None; // (agent, id8, n)
                                                               // The read carrier of the letters' honesty (wave 1008): the roster
                                                               // PROVES a send-only host can never answer a probe — the wire is
                                                               // skipped for it and the witness says why. The wait is still the
                                                               // truth (a join may out-wait a roster: the host may rejoin
                                                               // command-capable, and the wake deadline keeps its escape — pending
                                                               // sources ride as timeout rows), so this is words, not a verdict.
    let mut refused: Option<(String, String)> = None; // (agent, why)
                                                      // The reaper's fifth hand (the 1349 law at the join): a source the
                                                      // workflow was ALREADY waiting on before the boot reap ran under the
                                                      // reaped orphan companion — its executor tree died with the group
                                                      // kill (/proc-proven), the source can never finish, and the peer's
                                                      // registry may still call the corpse `running` (#74). A source the
                                                      // row started waiting on after the reap is nobody's corpse; a remote
                                                      // source never was (its executor is the remote host's business).
    let reap = store.last_boot_reap()?;
    let mut corpses: Vec<SourceRef> = Vec::new();
    // The pacing's own witnesses: did ANY probe ride this pass (the
    // all-held pass is the window's silence — the row keeps its note as
    // it stands), and which source was HELD first (its stale fact speaks
    // when no fresh fact does — the note must not flicker its why off
    // between knocks, the 969 honesty class).
    let mut probed_any = false;
    let mut held: Option<String> = None;
    for src in &wf.sources {
        if let Some(why) = fleet.delivery_refusal(&src.agent).await {
            pending.push(src.clone());
            if refused.is_none() {
                refused = Some((src.agent.clone(), why));
            }
            continue;
        }
        // The pacing (BACKLOG #84, the fourth poll carrier): a source
        // host that FAILED the wire waits the house window before the
        // next knock — each probe stands the serial tick still for its
        // whole bound, so a dead source must not be re-asked every pass
        // (the same law the letters, the fires and the task polls ride).
        // A held knock produces no FRESH fact: the source rides pending,
        // the fresh witnesses keep their order — but the pass must not
        // read as if the host never spoke (the held word below carries
        // the stale fact; the window only arms on a FAILED probe, so
        // "held" implies "the last knock failed").
        let key = source_poll_key(&wf.id, &src.agent);
        if !poll_knocks(cooldown, &key, now) {
            pending.push(src.clone());
            if held.is_none() {
                held = Some(src.agent.clone());
            }
            continue;
        }
        probed_any = true;
        match lookup_source(fleet, &src.agent, &src.task).await {
            Ok(SrcHit::Task(t)) => match t.status {
                TaskStatus::Done => {
                    joined.push((src.clone(), "done".into(), t.result.unwrap_or_default()));
                }
                TaskStatus::Failed => {
                    failed_n += 1;
                    if failed.is_none() {
                        // §5: the failed gist travels to the board note, the
                        // journal and the follow-up context — it speaks the
                        // fired path's law (task_output): no escape codes,
                        // result/error precedence, and never a dangling
                        // "failed: " (the exit code speaks when the host
                        // delivered neither side).
                        failed = Some((src.clone(), task_output(&t)));
                    }
                }
                TaskStatus::Queued | TaskStatus::Running => {
                    // Only RUNNING is corpse evidence: a queued task may
                    // still be picked up by the fresh companion — no
                    // /proc-proven death (the 1349 law's shape).
                    if t.status == TaskStatus::Running
                        && src.agent == "local"
                        && reap
                            .as_ref()
                            .is_some_and(|(_, reap_at)| wf.state_changed_at < *reap_at)
                    {
                        corpses.push(src.clone());
                    }
                    pending.push(src.clone());
                }
            },
            Ok(SrcHit::Missing) => {
                pending.push(src.clone());
                if not_found.is_none() {
                    not_found = Some((src.agent.clone(), short_id(&src.task)));
                }
            }
            Ok(SrcHit::Ambiguous(n)) => {
                pending.push(src.clone());
                if ambiguous.is_none() {
                    ambiguous = Some((src.agent.clone(), short_id(&src.task), n));
                }
            }
            Err(e) => {
                pending.push(src.clone());
                // The wire failed: the window arms for THIS workflow's
                // probe on THIS host (the key independence law).
                poll_failed(cooldown, &key, now);
                if unreachable.is_none() {
                    unreachable = Some((src.agent.clone(), e));
                }
            }
        }
    }

    // The pacing's silent law, the source arm: when the window held
    // EVERY probe, the pass learned nothing new — the row's note already
    // carries its honest word (the first fact spoke when the probe
    // failed), and a rewrite would drop the witness for a bare
    // "waiting". The row holds. Two doors stay open: a fresh refusal is
    // a roster fact learned WITHOUT a probe (it must speak), and the
    // wake deadline keeps its escape (a woken row falls through and
    // fires with its timeout rows — pacing never delays the wake, the
    // 150 invariant).
    if !probed_any && refused.is_none() && !wf.wake_at.is_some_and(|t| now >= t) {
        return Ok(());
    }

    // The fifth hand's verdict — only where the wait is proven FOREVER.
    // An all-join holds on the corpse (one dead source is a barrier no
    // live source can carry); an any-join only when EVERY pending source
    // is a corpse (a live one may still win the race). The wake deadline
    // keeps its contract — the deadline is the join's own escape (the
    // 150 invariant): a row with one fires at it with the corpse as an
    // explicit timeout row, so the verdict must not preempt it.
    let never_met = !corpses.is_empty()
        && wf.wake_at.is_none()
        && match wf.join {
            crate::workflow::Join::All => true,
            crate::workflow::Join::Any => {
                // A MET join outranks the corpse: a source that already
                // finished (or failed) won the race — the corpse among
                // the losers holds nothing and the row fires with the
                // winner (the 1353 pin; the verdict must not preempt it).
                joined.is_empty() && failed.is_none() && corpses.len() == pending.len()
            }
        };
    if let Some((reap_pid, _reap_at)) = reap.filter(|_| never_met) {
        let short = short_id(&corpses[0].task);
        let note = format!(
            "source task {short} died with the reaped orphan companion (pid {reap_pid}): \
             the console restarted uncleanly and the boot reaped its executor — \
             the join can never be met; re-arm with live sources"
        );
        if store.set_ended(&wf.id, Ending::Failed, Some(&note))? {
            // agent: None — the orchestrator's own word about a source,
            // the blocked barrier's rule (wave 884).
            events.push(WfNote {
                agent: None,
                line: end_line_why(&wf.name, Ending::Failed.as_str(), &note),
            });
            tracing::info!("drover: workflow {} ended failed: {note}", wf.id);
        }
        return Ok(());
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
                        line: end_line_why(&wf.name, Ending::Blocked.as_str(), &note),
                    });
                    tracing::info!("drover: workflow {} blocked: {note}", wf.id);
                    return Ok(());
                }
                return join_met(store, fleet, wf, &joined, false, initiator, hands).await;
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
            join_met(store, fleet, wf, &ctx, true, initiator, hands).await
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
            join_met(store, fleet, wf, &ctx, false, initiator, hands).await
        }
        // Deadline passed with the join NOT met: fire anyway — every pending
        // source is an explicit `timeout` row in the context (drover wake).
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
            join_met(store, fleet, wf, &ctx, true, initiator, hands).await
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
            let witness = corpses
                .first()
                .map(|s| {
                    format!(
                        " — src {}#{} died with the reaped orphan companion — it can never finish",
                        s.agent,
                        short_id(&s.task)
                    )
                })
                .or_else(|| {
                    // A failed source is the barrier's news too (wave 1356):
                    // an ALL join will never be met without the deadline's
                    // escape — the operator reads WHY while it waits, not
                    // only at the fire. First failure speaks, briefly.
                    failed.as_ref().map(|(src, err)| {
                        format!(
                            " — src {}#{} failed: {}",
                            src.agent,
                            short_id(&src.task),
                            crate::workflow::truncate(err, 120)
                        )
                    })
                })
                .or_else(|| {
                    refused
                        .as_ref()
                        .map(|(agent, e)| format!(" — src {agent} can never answer a probe: {e}"))
                })
                .or_else(|| {
                    unreachable
                        .as_ref()
                        .map(|(agent, e)| format!(" — src {agent} unreachable: {e}"))
                })
                .or_else(|| {
                    not_found
                        .as_ref()
                        .map(|(agent, id8)| format!(" — src {agent}#{id8} not found on the host"))
                })
                .or_else(|| {
                    ambiguous.as_ref().map(|(agent, id8, n)| {
                        format!(" — src {agent}#{id8} names {n} tasks — name the full id")
                    })
                })
                .or_else(|| {
                    // The held source's stale fact (the window's law must
                    // not orphan the why): a key sits in the pacing map
                    // ONLY after its probe FAILED the wire, so "held"
                    // proves "the last knock failed" — the word says the
                    // state, the failing pass and the journal keep the
                    // error's own words. Stalest fact speaks LAST: a
                    // fresh fact above outranks it, and a successful
                    // probe kills the word (the key leaves the map).
                    held.as_ref().map(|agent| {
                        format!(
                            " — src {agent} unreachable — the last probe failed, \
                             the pacing window holds"
                        )
                    })
                })
                .unwrap_or_default();
            let _ = store.set_note(
                &wf.id,
                &format!(
                    "waiting: {}/{} sources terminal{deadline}{witness}",
                    joined.len() + failed_n,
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
    hands: &mut TickHands<'_>,
) -> Result<()> {
    // The tick's hands, borrowed apart: this leg speaks the park and
    // hands the fire onward — the pacing rides with `hands`.
    let TickHands { events, .. } = &mut *hands;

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
            let total = wf.sources.len();
            format!(
                "wake passed with {pending}/{} {} pending — approve to dispatch",
                total,
                crate::workflow::plural(total, "source", "sources")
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
    step_dispatch(store, fleet, wf, sources, initiator, hands).await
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
    hands: &mut TickHands<'_>,
) -> Result<()> {
    // The tick's hands, borrowed apart: the body keeps its own
    // dialect (events, cooldown, now) and `hands` rides onward.
    let TickHands {
        events,
        cooldown,
        now,
    } = &mut *hands;
    let now = *now;

    let mut sources: Vec<(SourceRef, String, String)> = Vec::new();
    let mut pending: Vec<SourceRef> = Vec::new();
    // The outage witness (BACKLOG #46): a probe that got NO answer (Err)
    // is the wire's silence, not the world's change — the host may be
    // mid-outage and answer on the next tick. Only an ANSWER can prove
    // the world moved (Missing/Ambiguous/non-terminal): those keep the
    // wave-879 re-park, never fire blind. A pure silence defers: the
    // approval SURVIVES the outage and the row says what holds the next
    // step (the run loop's tick-error carrier speaks it once per new
    // reason and the fire erases it on recovery).
    let mut proven_change = false;
    let mut unreachable: Option<(String, String)> = None; // (agent, err)
    for src in &wf.sources {
        // The SAME lookup the armed wait rode (the short-token fix): an
        // approval of a short-id source must not re-park because the
        // exact probe cannot see what the list resolves.
        //
        // The pacing rides it too (BACKLOG #84): a host that failed the
        // wire waits the house window. A held knock is PACING silence —
        // no fresh fact: no proven change, no unreachable word (the
        // skip must never read as the world moving).
        let key = source_poll_key(&wf.id, &src.agent);
        if !poll_knocks(cooldown, &key, now) {
            pending.push(src.clone());
            continue;
        }
        match lookup_source(fleet, &src.agent, &src.task).await {
            Ok(SrcHit::Task(t)) => match t.status {
                TaskStatus::Done => {
                    sources.push((src.clone(), "done".into(), t.result.unwrap_or_default()));
                }
                TaskStatus::Failed => {
                    sources.push((src.clone(), "failed".into(), t.error.unwrap_or_default()));
                }
                // The host ANSWERED with a live task — a proven shape
                // change (it was terminal at the park), not a silence.
                _ => {
                    pending.push(src.clone());
                    proven_change = true;
                }
            },
            // An ambiguous short id names several tasks — "changed shape"
            // is the honest family: unclear, never fire blind.
            Ok(SrcHit::Missing) | Ok(SrcHit::Ambiguous(_)) => {
                pending.push(src.clone());
                proven_change = true;
            }
            Err(e) => {
                pending.push(src.clone());
                // The wire failed: the window arms (the key independence
                // law — THIS workflow's probe on THIS host).
                poll_failed(cooldown, &key, now);
                if unreachable.is_none() {
                    unreachable = Some((src.agent.clone(), e));
                }
            }
        }
    }
    if !pending.is_empty() {
        let woken = wf.wake_at.is_some_and(|t| now >= t);
        if !woken {
            // The wire's silence holds the next step, not the world:
            // no proven change and at least one unanswered probe —
            // defer WITHOUT annulling the approval. The old road rode
            // every probe error into "sources changed" — an outage
            // re-parked the gate and lied that the world moved (the
            // operator re-approved a world that never changed, BACKLOG
            // #46). The deadline stays the escape (below).
            if !proven_change {
                if let Some((agent, e)) = &unreachable {
                    bail!("waiting for the wire — the room judges when it returns (src {agent} unreachable: {e})");
                }
                // The window held EVERY probe this pass: pacing silence,
                // not wire silence — no fresh fact to name and no word to
                // speak. The approval survives the window untouched: no
                // re-park (the skip must never read as "sources changed" —
                // that would void an approval the world never moved), no
                // bail (nothing new happened). The next pass past the
                // window re-probes.
                return Ok(());
            }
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
            &format!(
                "deadline passed with {pending_n} {} pending at approve — firing",
                crate::workflow::plural(pending_n, "source", "sources")
            ),
        )?;
    }
    step_dispatch(store, fleet, wf, &sources, initiator, hands).await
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
    hands: &mut TickHands<'_>,
) -> Result<()> {
    // The tick's hands, borrowed apart: the pacing judges the fire
    // here, the journal speaks the verdict, `now` is the tick's clock.
    let TickHands {
        events,
        cooldown,
        now,
    } = &mut *hands;
    let now = *now;

    let iteration = wf.iterations + 1;
    let prompt = follow_up_prompt(wf, sources, iteration, None);
    // The letters' two-layer honesty, second carrier (wave 1005): a
    // roster-PROVEN refusal — a send-only peer accepts no commands, runs
    // nothing — ends the workflow AT the fire moment with the roster's
    // words. The wire never sees a command it cannot receive, and the
    // row never re-errors every tick until the 6 h stalled backstop. An
    // UNKNOWN host is not provable absence (it may join before the next
    // tick — the letters' own rule): the wire stays the judge, the fire
    // retries. The wake deadline is a loophole for the JOIN, not for
    // physics: the timer may bring the fire moment, the roster still
    // refuses it honestly.
    if let Some(why) = fleet.delivery_refusal(&wf.dst_agent).await {
        let note =
            format!("{why} — the workflow can never fire there (pick a command-capable dst)");
        if store.set_ended(&wf.id, Ending::Failed, Some(&note))? {
            let _ = store.record("fire-refused", &wf.id, &why);
            events.push(WfNote {
                agent: Some(wf.dst_agent.clone()),
                line: fire_refusal_line(&wf.name, &why),
            });
            tracing::info!("drover: workflow {} fire refused: {why}", wf.id);
        }
        return Ok(());
    }
    // The letters' pacing at the fire (BACKLOG #83, found live in 1398):
    // a FAILED fire knocked the host every tick (~2 s) — against a wedged
    // host ("too many pending requests") the retries THEMSELVES kept the
    // queue saturated and the row sat approved forever. The knock now
    // waits the house DELIVERY_RETRY_COOLDOWN_MS (no new policy — the
    // letters' own constant) and the wait is SILENT: the row keeps the
    // real error's note, the journal already spoke it once per reason.
    // The clock is the TICK's injected now — the same wall-clock fact the
    // stall sweep judges (tests inject; the run loop passes real ms).
    let earliest = cooldown.get(&wf.id).copied().unwrap_or(0);
    if now < earliest {
        return Ok(());
    }
    // BOUNDED: a frozen dst cannot park the serial tick on the wire
    // timeout — the fire fails in probe time and retries after the
    // pacing (the wave-104 pattern, applied to the fire path).
    let fire = fleet.dispatch(&wf.dst_agent, &prompt, Some(initiator.to_string()));
    let task_id = match tokio::time::timeout(crate::peer::PROBE_TIMEOUT, fire).await {
        Ok(Ok(id)) => {
            cooldown.remove(&wf.id);
            id
        }
        Ok(Err(e)) => {
            cooldown.insert(wf.id.clone(), now + DELIVERY_RETRY_COOLDOWN_MS);
            return Err(e);
        }
        Err(_) => {
            cooldown.insert(wf.id.clone(), now + DELIVERY_RETRY_COOLDOWN_MS);
            bail!(
                "fire dispatch to {} timed out (probe) — retrying after the pacing",
                wf.dst_agent
            );
        }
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
            "the {what} lost the verdict race — stray task {} on {} KEEPS RUNNING ({e:#})",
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
    hands: &mut TickHands<'_>,
) -> Result<()> {
    // The tick's hands, borrowed apart: this leg polls and speaks —
    // the pacing and the clock ride with `hands`.
    let TickHands {
        events,
        cooldown,
        now,
    } = &mut *hands;
    let now = *now;

    let Some(task_id) = wf.fired_task.clone() else {
        // Corrupt row (fired without task id): recover by re-dispatching.
        tracing::warn!(
            "drover: workflow {}: fired without task id — re-dispatching",
            wf.id
        );
        return step_redispatch(store, fleet, wf, initiator, None, hands).await;
    };
    // The poll's pacing (the #83 family): a dst that failed the last
    // probe is not re-probed every pass — each frozen-host probe stands
    // the serial tick still for the probe's whole bound. The first poll
    // rides at once (the map is empty); the note carries the real
    // error's words while the row waits.
    if !poll_knocks(cooldown, &wf.id, now) {
        return Ok(());
    }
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
                line: end_line_why(&wf.name, Ending::Failed.as_str(), &note),
            });
            return Ok(());
        }
        Probe::Unreachable(e) => {
            poll_failed(cooldown, &wf.id, now);
            let _ = store.set_note(&wf.id, &format!("dst {} unreachable: {e}", wf.dst_agent));
            return Ok(()); // retry after the pacing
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
                    line: end_line_why(&wf.name, ending.as_str(), &note),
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
                    hands,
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
        //
        // The reaper's second hand (the 1349 promise): a task fired BEFORE
        // the boot reap ran under the reaped orphan companion — its
        // executor tree died with the group kill (/proc-proven), the task
        // can never finish, and the peer's registry may still call the
        // corpse `running` (the #74 hole). The console knows the death
        // it made: end the row honestly now instead of begging the corpse
        // for the 6h ceiling. A task fired after the reap is nobody's
        // corpse — and a remote dst never was.
        TaskStatus::Queued | TaskStatus::Running => {
            if task.status == TaskStatus::Running {
                if let Some((reap_pid, reap_at)) = store.last_boot_reap()? {
                    if wf.dst_agent == "local" && wf.state_changed_at < reap_at {
                        let note = format!(
                            "follow-up task {} died with the reaped orphan companion (pid {reap_pid}): the console restarted uncleanly and the boot reaped its executor — re-arm to continue",
                            short_id(&task_id),
                        );
                        if store.set_ended(&wf.id, Ending::Failed, Some(&note))? {
                            events.push(WfNote {
                                agent: Some(wf.dst_agent.clone()),
                                line: end_line_why(&wf.name, Ending::Failed.as_str(), &note),
                            });
                            tracing::info!("drover: workflow {} ended failed: {note}", wf.id);
                        }
                        return Ok(());
                    }
                }
            }
            let word = status_word(task.status);
            if wf.fired_task_status.as_deref() != Some(word) {
                store.set_fired_task_status(&wf.id, word)?;
            }
            // The poll SUCCEEDED — the wire to dst works NOW: a break
            // word the row still wears ("dst X unreachable: …" from the
            // failed poll, a tick-error from a failed re-fire) is stale —
            // it lies about a RUNNING task, and it would outlive its own
            // contradicting answer forever (the poll success changes no
            // state and writes no word, so nothing else clears it). NULL
            // like every recovery (set_fired's own law). The failed poll's
            // pacing skip never reaches this: a held knock is not a
            // recovery, the word stands while we have not asked since.
            if wf.note.as_deref().is_some_and(|n| {
                n.starts_with("tick error: ")
                    || n.starts_with(&format!("dst {} unreachable: ", wf.dst_agent))
            }) {
                store.clear_note(&wf.id)?;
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
    hands: &mut TickHands<'_>,
    followup_failed: bool,
) -> Result<()> {
    // The tick's hands, borrowed apart: this leg speaks the verify and
    // hands the re-fire onward — the pacing rides with `hands`.
    let TickHands { events, .. } = &mut *hands;
    let Some(verify) = &wf.verify else {
        // No verify step recorded but we are verifying: treat as done.
        store.set_ended(&wf.id, Ending::Done, Some("verified (no verify step)"))?;
        events.push(WfNote {
            agent: Some(wf.dst_agent.clone()),
            line: end_line_why(&wf.name, Ending::Done.as_str(), "verified (no verify step)"),
        });
        return Ok(());
    };
    // The letters' two-layer honesty at the verify (wave 1007): the
    // verify exec is a command too — a PROVEN send-only verifier can
    // never run it, so the workflow ends failed with the roster's words
    // instead of re-erroring every tick down to the stalled backstop.
    // An unknown host is not provable absence: the bounded exec below
    // retries next tick, the wire stays the judge.
    if let Some(why) = fleet.delivery_refusal(&verify.agent).await {
        let note =
            format!("{why} — the verify can never run there (pick a command-capable verifier)");
        if store.set_ended(&wf.id, Ending::Failed, Some(&note))? {
            let _ = store.record("verify-refused", &wf.id, &why);
            events.push(WfNote {
                agent: Some(wf.dst_agent.clone()),
                line: verify_refusal_line(&wf.name, &why),
            });
            tracing::info!("drover: workflow {} verify refused: {why}", wf.id);
        }
        return Ok(());
    }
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
            line: end_line_why(&wf.name, Ending::Done.as_str(), &note),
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
        let note = format!(
            "verify failed after {} {}: {tail}",
            wf.iterations,
            crate::workflow::plural(wf.iterations as usize, "iteration", "iterations")
        );
        store.set_ended(&wf.id, Ending::Exhausted, Some(&note))?;
        events.push(WfNote {
            agent: Some(wf.dst_agent.clone()),
            line: end_line_why(&wf.name, Ending::Exhausted.as_str(), &note),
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
    step_redispatch(store, fleet, wf, initiator, Some(&tail), hands).await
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
    hands: &mut TickHands<'_>,
) -> Result<()> {
    // The tick's hands, borrowed apart: the pacing judges the fire
    // here, the journal speaks the verdict, `now` is the tick's clock.
    let TickHands {
        events,
        cooldown,
        now,
    } = &mut *hands;
    let now = *now;

    let iteration = wf.iterations + 1;
    let prompt = follow_up_prompt(wf, &[], iteration, previous);
    // The letters' two-layer honesty at the re-fire (wave 1007): the
    // verify-loop's retry and the crash recovery both enter here, and a
    // PROVEN send-only dst ends the workflow failed with the roster's
    // words — exactly like the first fire (wave 1005, whose "all fire
    // entries" claim this gate makes true). Without it the retry
    // re-errors every tick down to the 6 h stalled backstop. The wire
    // never sees a command the dst cannot receive.
    if let Some(why) = fleet.delivery_refusal(&wf.dst_agent).await {
        let note = format!("{why} — the retry can never fire there (pick a command-capable dst)");
        if store.set_ended(&wf.id, Ending::Failed, Some(&note))? {
            let _ = store.record("fire-refused", &wf.id, &why);
            events.push(WfNote {
                agent: Some(wf.dst_agent.clone()),
                line: fire_refusal_line(&wf.name, &why),
            });
            tracing::info!("drover: workflow {} re-fire refused: {why}", wf.id);
        }
        return Ok(());
    }
    // The SAME pacing the first fire rides (BACKLOG #83): a failed re-fire
    // waits the house cooldown instead of knocking the wedged host every
    // tick — silent (the row's note already carries the real error), and a
    // success clears the wait. The tick's injected clock judges the wait
    // (the stall sweep's clock family).
    let earliest = cooldown.get(&wf.id).copied().unwrap_or(0);
    if now < earliest {
        return Ok(());
    }
    // BOUNDED (the wave-104 pattern): the re-fire fails in probe time on
    // a frozen dst and the verify loop retries after the pacing.
    let fire = fleet.dispatch(&wf.dst_agent, &prompt, Some(initiator.to_string()));
    let task_id = match tokio::time::timeout(crate::peer::PROBE_TIMEOUT, fire).await {
        Ok(Ok(id)) => {
            cooldown.remove(&wf.id);
            id
        }
        Ok(Err(e)) => {
            cooldown.insert(wf.id.clone(), now + DELIVERY_RETRY_COOLDOWN_MS);
            return Err(e);
        }
        Err(_) => {
            cooldown.insert(wf.id.clone(), now + DELIVERY_RETRY_COOLDOWN_MS);
            bail!(
                "re-fire dispatch to {} timed out (probe) — retrying after the pacing",
                wf.dst_agent
            );
        }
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

/// The source lookup's verdict: a task in hand, an authoritative miss,
/// or a short token that names several tasks at once.
enum SrcHit {
    Task(AutonomousTask),
    Missing,
    Ambiguous(usize),
}

/// Resolve ONE source against its host. The wire matches FULL ids
/// exactly (`WHERE id = ?` in the peer's task store), but the console's
/// id vocabulary is the id8 — notes, `drover log`, transcript titles all
/// speak `4fbd9df1` — and a free-typed short token probed Missing
/// forever on a LIVE task (the wave-1038 live find: the letter's own
/// task, its id8 in the log, named as a source → "not found on the
/// host", and with no wake deadline the wait had no escape). A token
/// shorter than any full id is a prefix by intent: it resolves against
/// the host's task list — ONE bounded TaskList per tick per short
/// source, the same single-call cost the exact TaskGet had, so a typo
/// does not amplify the wire. The unique prefix wins; several matches
/// speak (`Ambiguous`) and stay pending. `Err` = the host could not be
/// asked (the unreachable witness, the 969 family). Both roads ride
/// `probe`'s short deadline — one dead host must not stall a tick.
async fn lookup_source<F: Fleet>(fleet: &F, agent: &str, token: &str) -> Result<SrcHit, String> {
    if token.len() >= 32 {
        // A full id: the wire's exact match, the old road.
        return match probe(fleet, agent, token).await {
            Probe::Task(t) => Ok(SrcHit::Task(t)),
            Probe::Missing => Ok(SrcHit::Missing),
            Probe::Unreachable(e) => Err(e),
        };
    }
    let listed = tokio::time::timeout(crate::peer::PROBE_TIMEOUT, fleet.task_list(agent)).await;
    let tasks = match listed {
        Ok(Ok(tasks)) => tasks,
        Ok(Err(e)) => return Err(e.to_string()),
        Err(_) => return Err("probe timed out".into()),
    };
    let hits: Vec<&AutonomousTask> = tasks.iter().filter(|t| t.id.starts_with(token)).collect();
    match hits.len() {
        1 => Ok(SrcHit::Task(hits[0].clone())),
        0 => Ok(SrcHit::Missing),
        n => Ok(SrcHit::Ambiguous(n)),
    }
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

/// Journal row for a fire the roster refuses before the wire (wave 1005,
/// the letters' two-layer honesty at its second carrier): the dst is
/// PROVABLY unable to receive work — a send-only peer accepts no
/// commands, runs nothing — so the workflow ends at once with the
/// roster's words instead of re-erroring every tick.
#[must_use]
pub fn fire_refusal_line(name: &str, why: &str) -> String {
    format!(
        "workflow {name} fire refused — {}",
        crate::workflow::truncate(why, 200)
    )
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

/// Journal row for a verify the roster refuses before the wire (wave
/// 1007): a send-only verifier can never run the check — the workflow
/// ends at once with the roster's words, the same honesty as the fire
/// refusal.
#[must_use]
pub fn verify_refusal_line(name: &str, why: &str) -> String {
    format!(
        "workflow {name} verify refused — {}",
        crate::workflow::truncate(why, 200)
    )
}

/// Journal row for a terminal ending. Pure (unit-tested).
#[must_use]
pub fn end_line(name: &str, ending: &str) -> String {
    format!("workflow {name} ended {ending}")
}

/// The WHY tail of an end row: the note the store keeps, flattened the
/// resume family's way (`strip_ansi`, whitespace-flat, 200-char head —
/// wave 19 made the journal long-line-friendly, hscroll carries the
/// rest). Pure (unit-tested).
fn end_tail(note: &str) -> String {
    let flat = crate::workflow::strip_ansi(note.trim())
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    flat.chars().take(200).collect()
}

/// Journal row for a terminal ending WITH its why (the 1434 find: every
/// end site computed a note, fed it to `set_ended` — the board's row —
/// and dropped it at the journal mouth; `ended done` alone says WHAT and
/// the operator made a second trip to the board to learn WHY, while the
/// resume family spoke `task … ended <status> — <tail>` all along). The
/// tail rides the row it belongs to; an empty note keeps the bare row.
/// BOTH mouths of a verdict — the engine's own end, the foreign diff
/// (`foreign_end_notes`), the operator's press (`confirm.rs`) — build
/// THE SAME WORDS from the same (name, ending, note): the journal's
/// dedupe catches twins by words, not ids. Pure (unit-tested).
#[must_use]
pub fn end_line_why(name: &str, ending: &str, note: &str) -> String {
    let tail = end_tail(note);
    if tail.is_empty() {
        end_line(name, ending)
    } else {
        format!("workflow {name} ended {ending} — {tail}")
    }
}

/// The engine's memory of ends across passes: workflow id → the ending
/// word it carried at the last sighting (`foreign_end_notes`).
pub(crate) type EndsSeen = std::collections::HashMap<String, String>;

/// Boot memory: every row ALREADY ended when this engine starts is
/// history, not news (the 983 rule — a boot never re-announces). The seed
/// marks those rows so the first pass's diff cannot speak them.
pub(crate) fn seed_seen_ends(store: &Store, ends_seen: &mut EndsSeen) {
    let Ok(rows) = store.list() else {
        return;
    };
    for wf in rows {
        if let Some(WfState::Ended { ending }) = wf.state_of() {
            ends_seen.insert(wf.id, ending.as_str().to_string());
        }
    }
}

/// Ends this console did NOT cause, announced once (wave 1016): the CLI's
/// `cancel`, another console's `x→y` — every verdict that lands in the
/// store while this engine is between ticks. The press's own console
/// speaks at the press (1015, the confirm's journal row); this diff is how
/// the verdict reaches every OTHER reader of the F3 journal — the store's
/// row alone was silent there, and the 884 promise covers ends, not only
/// the engine's own ends. `ends_seen` turns the pass into an edge detector
/// (active → ended, or one verdict re-labelled by the engine's own
/// newest-wins race — both speak once). `spoken` carries the words this
/// console already holds — the tick's own `events` and the board journal,
/// where the 1015 press-rows land between ticks: a line that exists is not
/// re-announced (the journal dedupes by `(t, agent, line)`, and `t`
/// differs on every pass — only the words can catch a twin). A life born
/// and ended between two passes speaks its end (the 983 born-dead rule:
/// history is silence is how a verdict dies unheard — the row itself is
/// news, its life just had no between-tick sighting). Rows the store
/// pruned (history cap) drop out of the memory — a re-armed life gets a
/// fresh id anyway.
pub(crate) fn foreign_end_notes(
    store: &Store,
    ends_seen: &mut EndsSeen,
    spoken: &[String],
) -> Vec<WfNote> {
    let rows = match store.list() {
        Ok(r) => r,
        Err(_) => return Vec::new(),
    };
    let mut notes = Vec::new();
    let mut ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    for wf in &rows {
        ids.insert(wf.id.clone());
        let Some(WfState::Ended { ending }) = wf.state_of() else {
            continue;
        };
        let word = ending.as_str().to_string();
        // MSRV 1.80 keeps map_or's sugar (is_none_or) out: the match is
        // the honest shape — absent memory = first sighting.
        let fresh = match ends_seen.get(&wf.id) {
            Some(prev) => prev != &word,
            None => true,
        };
        ends_seen.insert(wf.id.clone(), word.clone());
        let line = end_line_why(&wf.name, &word, wf.note.as_deref().unwrap_or(""));
        if fresh && !spoken.iter().any(|s| s == &line) {
            // agent None — the operator's word, like the stall line: no
            // host holds a verdict that already landed.
            notes.push(WfNote { agent: None, line });
        }
    }
    ends_seen.retain(|id, _| ids.contains(id));
    notes
}

/// The birth half of the 1016 machine (the 1420 live observation): a
/// workflow armed OUTSIDE this console — the CLI's `arm`, a declared file
/// the loader picked up, another hand — lands in the store between passes.
/// The board paints it within a tick, but the F3 journal stayed silent
/// about the birth, and the lifecycle the journal promised ("fired → …,
/// ended …, stalled") began mid-story. The memory is the edge detector
/// ([`ArmsSeen`]): an id speaks on its FIRST alive sighting — a row
/// already ended at its first sighting is born-dead (the 983 rule: the
/// verdict is the row's only voice) and its end speaks via
/// [`foreign_end_notes`] alone. Deliberately NO word-guard (the ends'
/// `spoken` half): a re-arm is a NEW life with the same words (1418 —
/// twins are legal, the newest serves), and the board journal's history
/// would swallow every legitimate repeat — the id memory is the honest
/// dedup for births. Boot seeds the memory (`seed_seen_arms` — history is
/// not news), and the memory lives across reconnects beside `ends_seen`:
/// an arm that lands while the link is down is still news when the link
/// returns.
pub(crate) type ArmsSeen = std::collections::HashSet<String>;

/// Journal row for a birth the console did not cause — the board's arrow
/// grammar (the holder word the operator already reads). Pure (unit-tested).
#[must_use]
pub fn arm_line(name: &str, dst: &str) -> String {
    format!("workflow {name} armed → {dst}")
}

/// Boot memory for births: every row ALREADY in the store when this engine
/// starts is history, not news (the 983 rule beside [`seed_seen_ends`]).
pub(crate) fn seed_seen_arms(store: &Store, arms_seen: &mut ArmsSeen) {
    let Ok(rows) = store.list() else {
        return;
    };
    for wf in rows {
        arms_seen.insert(wf.id);
    }
}

/// Arms this console did NOT cause, announced once — the 1016 diff
/// machine's birth half. A row the store gained between passes speaks
/// [`arm_line`] once; the store is the only input (no roster, no wire),
/// so a row born and recovered inside one tick window still speaks its
/// birth if the recovery has not ended it yet. Rows the store pruned
/// (history cap, the broom) drop out of the memory — a re-armed life
/// gets a fresh id anyway, and a fresh id speaks.
pub(crate) fn foreign_arm_notes(store: &Store, arms_seen: &mut ArmsSeen) -> Vec<WfNote> {
    let rows = match store.list() {
        Ok(r) => r,
        Err(_) => return Vec::new(),
    };
    let mut notes = Vec::new();
    let mut ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    for wf in &rows {
        ids.insert(wf.id.clone());
        // A row already ended at its first sighting is born-dead: the
        // verdict is the row's only voice (the 983 rule) — the end speaks
        // through foreign_end_notes, the birth stays silent.
        if wf.state_of().is_some_and(|s| s.is_ended()) {
            continue;
        }
        let line = arm_line(&wf.name, &wf.dst_agent);
        if arms_seen.insert(wf.id.clone()) {
            // agent None — the operator's word, like the verdict's
            // column: no host holds a birth that has not touched the
            // wire yet.
            notes.push(WfNote { agent: None, line });
        }
    }
    arms_seen.retain(|id| ids.contains(id));
    notes
}

/// The sweep's own verdicts are remembered, not re-spoken. Every stalled
/// row in this store was ended by THIS engine's sweep (the only writer
/// of `Ending::Stalled`), and its carrier already spoke — the online
/// pass's own event line, or the offline branch's journal merge (1228:
/// F3 hears offline). The once-only law (983/1016) leaked there:
/// `foreign_end_notes` twin-guards by WORDS, and the sweep's line
/// (`workflow w stalled`) is not the verdict grammar (`workflow w ended
/// stalled`) — so every stall spoke twice, live at the rejoin seam
/// (wave 1230: the offline line at 1m44s AND `ended stalled` at 1m0s,
/// against ONE store transition). Recording the sweep's verdicts in the
/// same memory the detector reads turns it silent about them — a stall
/// speaks once, in the online pass itself and across a link flap.
/// Foreign ends (a cancel between passes) never carry this word and
/// keep speaking.
pub(crate) fn remember_own_stalls(store: &Store, ends_seen: &mut EndsSeen) {
    let Ok(rows) = store.list() else {
        return;
    };
    for wf in rows {
        if let Some(WfState::Ended {
            ending: Ending::Stalled,
        }) = wf.state_of()
        {
            ends_seen.insert(wf.id, Ending::Stalled.as_str().to_string());
        }
    }
}

/// Journal row for a stall (the orchestrator's own decision — no host).
#[must_use]
pub fn stall_line(name: &str) -> String {
    format!("workflow {name} stalled")
}

/// The stall row WITH its why — the same mouth law as
/// [`end_line_why`]: the sweep computes the note for the store and
/// tracing; the journal row carries it too. Pure (unit-tested).
#[must_use]
pub fn stall_line_why(name: &str, note: &str) -> String {
    let tail = end_tail(note);
    if tail.is_empty() {
        stall_line(name)
    } else {
        format!("workflow {name} stalled — {tail}")
    }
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

/// Journal row for a resume the orchestrator gave up on — the stall
/// ceiling's word (the sibling of the workflow's [`stall_line`]): a task
/// whose status word has not moved for the ceiling is a hung runner or a
/// dead host, and the poll stops there. The orchestrator's own decision,
/// not the host's. Pure (unit-tested).
#[must_use]
pub fn resume_stall_line(task_id: &str, agent: &str) -> String {
    format!("task {} on {agent} stalled", short_id(task_id))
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
    cooldown: &mut DeliveryCooldown,
    now: u64,
    stall_after: u64,
) -> Result<()> {
    for rt in store.live_resume_tasks()? {
        if !rt.announced {
            events.push(WfNote {
                agent: Some(rt.agent.clone()),
                line: resume_start_line(&rt.dialog, &rt.agent, &rt.task_id),
            });
            store.mark_resume_task_announced(rt.id)?;
        }
        // The stall ceiling (the fired task's 6h honesty reaching the
        // resume leg, wave 1022): a row whose status word has not moved
        // for `stall_after` ends `stalled` — the peer that never
        // transitions (a hung runner — live-found: the resume path ran
        // `opencode run` on a never-EOF stdin — or a dead host) must not
        // burn a probe every tick forever. Fires on the row's OWN age
        // since its last seen transition; the probe is not spent on a
        // row that cannot move.
        if now.saturating_sub(rt.status_word_at) >= stall_after {
            let age = fmt_age(now.saturating_sub(rt.status_word_at));
            store.end_resume_task(rt.id, "stalled")?;
            let _ = store.record(
                "resume-ended",
                &rt.task_id,
                &format!(
                    "resumed \"{}\" on {} — stalled (no change for {age})",
                    rt.dialog, rt.agent
                ),
            );
            events.push(WfNote {
                agent: Some(rt.agent.clone()),
                line: resume_stall_line(&rt.task_id, &rt.agent),
            });
            tracing::warn!(
                "drover: resume task {} on {} stalled: no change for {age}",
                rt.task_id,
                rt.agent
            );
            continue;
        }
        // The poll's pacing (the #83 family): a host that failed the last
        // probe is not re-probed every pass — the first poll rides at
        // once, the silence stays silent (the stall ceiling owns the
        // row's words).
        if !poll_knocks(cooldown, &rt.task_id, now) {
            continue;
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
                    // The reaper's fourth hand (the 1349 promise reaching
                    // the resumes): a dialog resumed on `local` BEFORE the
                    // boot reap ran under the reaped orphan companion — its
                    // executor tree died with the group kill, the task can
                    // never finish, and the registry may still call the
                    // corpse `running` (#74). End the row honestly now
                    // instead of burning the 6h ceiling on a corpse; a
                    // resume queued after the reap is nobody's corpse — and
                    // a remote host never was.
                    if t.status == TaskStatus::Running && rt.agent == "local" {
                        if let Some((reap_pid, reap_at)) = store.last_boot_reap()? {
                            if rt.created_at < reap_at {
                                let note = format!(
                                    "resumed \"{}\" on {} — task {} died with the reaped orphan companion (pid {reap_pid}): the console restarted uncleanly and the boot reaped its executor — resume again to continue",
                                    rt.dialog, rt.agent,
                                    short_id(&rt.task_id),
                                );
                                store.end_resume_task(rt.id, "failed")?;
                                let _ = store.record("resume-ended", &rt.task_id, &note);
                                events.push(WfNote {
                                    agent: Some(rt.agent.clone()),
                                    line: format!(
                                        "task {} on {} died with the reaped orphan companion (pid {reap_pid})",
                                        short_id(&rt.task_id),
                                        rt.agent
                                    ),
                                });
                                tracing::warn!(
                                    "drover: resume task {} on {} died with the reaped executor",
                                    short_id(&rt.task_id),
                                    rt.agent
                                );
                                continue;
                            }
                        }
                    }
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
            Probe::Unreachable(_) => {
                poll_failed(cooldown, &rt.task_id, now); // retry after the pacing — not news yet
            }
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
    /// once a minute; this is the manual "go look again". The Ok reply
    /// carries the SAME verdict words the journal row speaks
    /// ([`scan_words`]) — the outcome toast is the journal's twin, one
    /// fact at both mouths, never a bare "done" without the counts.
    Rescan {
        agent: String,
        reply: oneshot::Sender<std::result::Result<String, String>>,
    },
    /// One READ-ONLY diagnostics probe on a host — the console's `D` on a
    /// tree row. A static compound command (uptime / memory / disk), never
    /// interpolated: the operator's question is "why is this host flaky",
    /// and the answer rides the same exec the auto-scan uses. The reply
    /// carries the honest report text (the wire's round-trip time leads).
    Diag {
        agent: String,
        reply: oneshot::Sender<std::result::Result<String, String>>,
    },
}

/// The diagnostics probe: one static read-only shell line. `;` separators —
/// a missing tool (no `free` on mac) leaves an honest gap instead of killing
/// the whole answer. NEVER interpolate: the probe is fixed by design. The
/// tmux tail reads ONLY the fleet's dedicated `ra` session (the container
/// the host's agent itself uses for panes — same socket, whatever env
/// says): the owner's own sessions are never named.
pub(crate) const DIAG_SCRIPT: &str = "uptime; echo; free -m 2>/dev/null | head -4; echo; df -h . 2>/dev/null | tail -2; echo; tmux list-windows -t =ra -F '#{window_name}  #{pane_current_command}' 2>/dev/null | head -8";

/// The exec bound for the probe (the tui worker waits longer and says so).
pub(crate) const DIAG_TIMEOUT_MS: u64 = 6_000;

/// Shape the probe's answer into the report the modal shows: the wire's
/// round-trip time LEADS (it is the diagnostic for "why is this host slow"),
/// a non-zero exit is named, the body rides verbatim.
pub(crate) fn diag_report(out: &ExecOut, took: std::time::Duration) -> String {
    let mut head = format!("wire answered in {} ms", took.as_millis());
    if out.exit_code != 0 {
        head.push_str(&format!(" · probe exited {}", out.exit_code));
    }
    let body = out.stdout.trim_end();
    if body.is_empty() {
        format!("{head}\n\n(the host answered with no output)")
    } else {
        format!("{head}\n\n{body}")
    }
}

impl UiRequest {
    /// The host this request rides to (per-agent lane routing).
    fn agent(&self) -> &str {
        match self {
            UiRequest::Cmd { agent, .. } => agent,
            UiRequest::Rescan { agent, .. } => agent,
            UiRequest::Diag { agent, .. } => agent,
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
            UiRequest::Diag { reply, .. } => {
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
            UiRequest::Diag { reply, .. } => {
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

/// The engine tick's length in seconds — the board's repaint cadence: a
/// [`crate::board::Board`] snapshot is published after every pass, so a
/// row written by an OUTSIDE hand (a script's `drover arm`/`cancel` into
/// the same store) becomes visible on the console board within one tick.
/// The tick's two pulses (wave 1436, BACKLOG #57): wall-clock stamps of
/// the last moment the engine loop was verifiably ALIVE, kept as atomics
/// — the stamped path must never queue on a lock the wedge may hold.
/// Two, because two stalls look different from outside:
/// - **breath** — the loop is scheduled and spinning: stamped at every
///   pass start, every paint (the select loop breathes every TICK even
///   while a pass holds a 10-minute verify), and every offline-branch
///   lap. A gap here is a wedged TASK, the whole 1435 shape.
/// - **pass** — the tick actually completed and stepped workflows:
///   stamped when `tick_published` returns and in the offline lap (an
///   offline stretch is duty, not a stall). A gap here is a tick that
///   never comes back — possibly standing forever on one wire call.
pub(crate) struct TickPulse {
    breath: std::sync::atomic::AtomicU64,
    pass: std::sync::atomic::AtomicU64,
}

impl TickPulse {
    #[must_use]
    pub fn new() -> Self {
        Self {
            breath: std::sync::atomic::AtomicU64::new(crate::now_ms()),
            pass: std::sync::atomic::AtomicU64::new(crate::now_ms()),
        }
    }
    /// The loop breathed.
    pub fn stamp_breath(&self) {
        self.breath
            .store(crate::now_ms(), std::sync::atomic::Ordering::Relaxed);
    }
    /// A pass completed (or the offline lap did its duty).
    pub fn stamp_pass(&self) {
        self.pass
            .store(crate::now_ms(), std::sync::atomic::Ordering::Relaxed);
    }
    /// How long since the last breath, ms.
    pub fn gap_breath_ms(&self) -> u64 {
        crate::now_ms().saturating_sub(self.breath.load(std::sync::atomic::Ordering::Relaxed))
    }
    /// How long since the last completed pass, ms.
    pub fn gap_pass_ms(&self) -> u64 {
        crate::now_ms().saturating_sub(self.pass.load(std::sync::atomic::Ordering::Relaxed))
    }
}

impl Default for TickPulse {
    fn default() -> Self {
        Self::new()
    }
}

/// The watch's edge, one poll (the pure half): does this gap speak, and
/// what does the watch remember after. ONE word per stall — the wedge
/// needs a sentence, not a flood; breathing back under the threshold
/// re-arms silently, so the NEXT stall speaks again.
fn watch_step(gap_ms: u64, threshold_ms: u64, spoken: bool) -> (bool, bool) {
    if gap_ms < threshold_ms {
        (false, false)
    } else if spoken {
        (false, true)
    } else {
        (true, true)
    }
}

/// The engine's watch (the GapWatch family's tick sibling — 1104 watched
/// the trace stream, this watches the loop's breath): a SEPARATE task
/// that speaks when the tick stops breathing or stops completing passes.
/// Wave 1435's wedge froze passes for hours while the UI and the TCP
/// both looked alive, and nothing in the product named the gap — the
/// operator stared at a console that lied by looking normal. The watch
/// never stands in the loop's way: atomic stamps, its own timer, and a
/// `try_write` journal mouth (a word that queued behind the wedged
/// board lock would never land — the very thing it reports would hold
/// it; tracing carries the word regardless).
async fn tick_watch(board: crate::board::SharedBoard, pulse: std::sync::Arc<TickPulse>) {
    let mut breath_spoken = false;
    let mut pass_spoken = false;
    loop {
        tokio::time::sleep(TICK_WATCH_POLL).await;
        let (speak, after) = watch_step(pulse.gap_breath_ms(), TICK_STALL_AFTER_MS, breath_spoken);
        breath_spoken = after;
        if speak {
            let line = format!(
                "engine tick stalled: no breath for {}s — the loop wedged; the UI and the wire may still look alive",
                pulse.gap_breath_ms() / 1000
            );
            tracing::error!("drover: {line}");
            speak_watch_word(&board, &line).await;
        }
        let (speak, after) = watch_step(pulse.gap_pass_ms(), PASS_STALL_AFTER_MS, pass_spoken);
        pass_spoken = after;
        if speak {
            let line = format!(
                "engine tick stalled: no completed pass for {}m — the tick stopped stepping (a long wire call or a wedge)",
                pulse.gap_pass_ms() / 60_000
            );
            tracing::error!("drover: {line}");
            speak_watch_word(&board, &line).await;
        }
    }
}

/// The watch's F3 mouth: merge the word into the board journal with
/// `try_write` and short retries — never an `.await` on the write lock
/// the wedged pass may hold. If the lock never frees, the word lives on
/// in the log alone (the second mouth), never behind the wedge.
async fn speak_watch_word(board: &crate::board::SharedBoard, line: &str) {
    for _ in 0..10 {
        if let Ok(mut b) = board.try_write() {
            b.journal = crate::board::merge_journal(
                &b.journal,
                &[crate::board::JournalLine {
                    t: crate::now_ms(),
                    agent: None,
                    line: line.to_string(),
                }],
                crate::board::JOURNAL_BOARD_CAP,
            );
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Console-side actions wake the loop instantly (`ui.wake`), and the `r`
/// key forces a tick now. ONE source of truth: the loop's `TICK` and the
/// F4 settings row (BACKLOG #58's honest word) both read this.
pub const BOARD_TICK_SECS: u64 = 2;

/// The headless live re-scan cadence, in ticks: the README promises
/// ~10 s between fleet re-scans in `--headless` mode, and the promise is
/// kept in TICKS so the scan cadence rides the tick constant — change
/// one, the other retells itself (the pinned arithmetic in
/// `engine/tests.rs` holds the product at the promise).
pub const DECLARED_RESCAN_TICKS: u64 = 5;

/// The breath threshold (wave 1436, BACKLOG #57): how long the engine
/// loop may skip its breath before the watch speaks. A healthy loop
/// stamps every pass AND every paint (the select loop breathes every
/// TICK even under a long verify), so a gap this size is a wedged loop —
/// the 1435 shape: the console froze silently for hours while the UI
/// and the TCP both looked alive.
pub const TICK_STALL_AFTER_MS: u64 = 60_000;

/// The progress threshold: how long a pass may fail to COMPLETE before
/// the watch speaks its second word. The arithmetic is the engine's own
/// budget, not a wish — one full verify wire budget (the longest legal
/// single wire call a pass stands on) plus one breath window. A fleet
/// holding SEVERAL verifies in one pass can outgrow it; the word is
/// hedged for exactly that ("a long wire call or a wedge").
pub const PASS_STALL_AFTER_MS: u64 = VERIFY_WIRE_TIMEOUT_MS + TICK_STALL_AFTER_MS;

/// How often the watch looks. The word lands within
/// `threshold + this` of the stall it reports.
const TICK_WATCH_POLL: Duration = Duration::from_secs(5);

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
    declared_dir: Option<std::path::PathBuf>,
) {
    const TICK: Duration = Duration::from_secs(BOARD_TICK_SECS);
    // The headless live re-scan cadence: the README promises ~10 s, and
    // `DECLARED_RESCAN_TICKS` (module level, pinned against the README
    // promise) holds it in ticks as the tick moves. `None` = the caller
    // owns the scan (the console's tick, wave 199 — its toasts read
    // their own result; the loop never double-scans).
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
    // The engine's memory of ends: seeded once at boot (983 — history is
    // not news), edge-detected every pass (`foreign_end_notes`), kept
    // ACROSS reconnects — a verdict that lands while the link is down is
    // still news when the link returns.
    let mut ends_seen: EndsSeen = std::collections::HashMap::new();
    seed_seen_ends(&store, &mut ends_seen);
    // The births' memory beside the ends' (the 1016 machine's birth half,
    // the 1420 observation): same 983 seed, same edge detector, kept
    // ACROSS reconnects — an arm that lands while the link is down is
    // still news when the link returns.
    let mut arms_seen: ArmsSeen = std::collections::HashSet::new();
    seed_seen_arms(&store, &mut arms_seen);
    // The pacing map lives for the WHOLE PROCESS, beside `ends_seen`: the
    // letters' and the fires' house cooldown only holds if the same map
    // rides pass after pass. Declared inside the pass loop it was rebuilt
    // every tick — the #83 law pinned at `tick_at` (whose tests pass ONE
    // map across passes) was dead in this, its only production carrier:
    // the wedged host was knocked every ~2 s again. Per-process pacing,
    // not durability (a restart forgets; the store trail still speaks).
    let mut cooldown: DeliveryCooldown = DeliveryCooldown::default();
    // The offline arc's memory (wave 1307): the LAST connect failure's
    // word. The journal speaks it only when it CHANGES — a steady backoff
    // retry must not flood F3 (one word per cause, not one per attempt),
    // and the online leg says when the arc closed.
    let mut last_offline_word: Option<String> = None;
    // The breath + its watch (wave 1436, BACKLOG #57): the loops below
    // stamp every pass, every paint and every offline lap; the watch
    // speaks when the stamping stops. Spawned once for the process — it
    // survives reconnects, the wedge it hunts sits in the loops.
    let pulse = std::sync::Arc::new(TickPulse::new());
    tokio::spawn(tick_watch(board.clone(), pulse.clone()));
    loop {
        let peer = match crate::peer::Peer::connect(&cfg).await {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!("drover: connect failed: {e:#}");
                board.write().await.connected = false;
                // The word rides the journal when it is NEWS (the edge
                // fn): `offline: relay auth failed: …` vs
                // `offline: connect relay: …` — the 652 debug loop died
                // on exactly this ambiguity, and the log alone was not
                // enough (the F3 journal is the in-product mouth).
                if let Some(line) = offline_word_line(&mut last_offline_word, format!("{e:#}")) {
                    let t = crate::now_ms();
                    let mut b = board.write().await;
                    b.journal = crate::board::merge_journal(
                        &b.journal,
                        &[crate::board::JournalLine {
                            t,
                            agent: None,
                            line,
                        }],
                        crate::board::JOURNAL_BOARD_CAP,
                    );
                }
                // The board still reads the store while offline (see
                // refresh_store_sections): the dial keeps its backoff, the
                // store view keeps the tick pace.
                let dial_at = tokio::time::Instant::now() + backoff;
                loop {
                    // The offline lap breathes too (its duty is the
                    // store's): both stamps ride, or hours offline
                    // would word the progress watch.
                    pulse.stamp_breath();
                    pulse.stamp_pass();
                    let now = tokio::time::Instant::now();
                    if now >= dial_at {
                        break;
                    }
                    // The stall sweep ticks offline (BACKLOG #46's remainder,
                    // the owner's «тик офлайн» word): the deadline is a
                    // wall-clock fact, not a wire fact — a row past its budget
                    // ends `stalled` while the link is down instead of lying
                    // 'armed' until the relay returns; needs_human still never
                    // stalls. Park/fire/verify STAY online-only (offline
                    // probes would void approvals and re-judge verdicts on a
                    // dead wire) — the wire-holds word keeps speaking for rows
                    // that wait on the link. The verdict is a STORE word, so
                    // the journal hears it here (the room's own words stay
                    // frozen offline; the store's move).
                    let mut stalls = sweep_stalled(&store, crate::now_ms(), STALL_AFTER_MS);
                    // The store's other offline fact: a gated arm with no
                    // sources is vacuously met — the gate parks it and the
                    // `!! N needs you` badge speaks without the network.
                    stalls.extend(park_vacuous_offline(&store));
                    if !stalls.is_empty() {
                        let t = crate::now_ms();
                        let lines: Vec<crate::board::JournalLine> = stalls
                            .into_iter()
                            .map(|n| crate::board::JournalLine {
                                t,
                                agent: n.agent,
                                line: n.line,
                            })
                            .collect();
                        let mut b = board.write().await;
                        b.journal = crate::board::merge_journal(
                            &b.journal,
                            &lines,
                            crate::board::JOURNAL_BOARD_CAP,
                        );
                        // The verdict is spoken above — remember it so the
                        // rejoin's edge detector does not announce it again
                        // under the verdict grammar (the wave-1230 seam:
                        // the same stall spoke twice against one store
                        // transition).
                        remember_own_stalls(&store, &mut ends_seen);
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
            // The arc closed: an offline word was speaking, the link came
            // back — say so once (the F3 story of a flapping link reads
            // `offline: …` then `online: room … · session …`, no gap).
            if last_offline_word.take().is_some() {
                b.journal = crate::board::merge_journal(
                    &b.journal,
                    &[crate::board::JournalLine {
                        t: crate::now_ms(),
                        agent: None,
                        line: format!(
                            "online: room {} · session {}",
                            cfg.room,
                            short_id(peer.session())
                        ),
                    }],
                    crate::board::JOURNAL_BOARD_CAP,
                );
            }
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
            Err(e) => tracing::warn!("drover: load cached sessions: {e:#}"),
        }
        // First snapshot + auto-scan kick off immediately, not after one tick.
        publish(&board, &peer, &store).await;
        // The needs-you word announces its FIRST state here: a console that
        // wakes with parked rows (restart, or an arm from a previous life)
        // speaks before any transition could (1287).
        let mut announced_needs: Vec<String> = Vec::new();
        announce_needs_you(&store, &peer, &mut announced_needs).await;
        let mut scanned: std::collections::HashMap<String, std::time::Instant> =
            std::collections::HashMap::new();
        auto_scan(&board, &peer, &store, &mut scanned, RESCAN_EVERY).await;
        let mut pass: u64 = 0;
        loop {
            tokio::select! {
                () = tokio::time::sleep(TICK) => {},
                Some(()) = wake.recv() => {},
                // A dead link fails its requests and reconnects.
                else => break,
            }
            pass += 1;
            // The breath: the loop got to run. The debug line is the
            // 1435 instrument — with drover_core=debug the log shows
            // exactly when passes stopped, the word names the gap.
            pulse.stamp_breath();
            tracing::debug!(pass, "tick pass");
            // The headless live re-scan (wave 1115): a dropped declared file
            // arms without a restart on the always-on daemon too, not just
            // under the console's tick. Runs BEFORE the liveness check — the
            // store is the truth offline (the 908 board): the workflow arms
            // and waits for the link like any row.
            if pass % DECLARED_RESCAN_TICKS == 0 {
                if let Some(dir) = &declared_dir {
                    crate::declare::rescan_declared(&store, dir);
                }
            }
            if !peer.alive() {
                tracing::warn!("drover: relay link lost — reconnecting");
                peer.note(None, "relay link lost — reconnecting".into())
                    .await;
                break;
            }
            // The words' silence (wave 1454, the #85 live pain): the frames
            // flow (keepalives keep `alive` true) but the room stopped
            // answering our words — a twin identity's routing hijack, or a
            // relay holding a pending-cap against us. The console looks
            // alive while every wire word dies and the strip freezes on its
            // last honest frame. A redial is the only cure the console
            // owns: a fresh connect re-registers the identity and the
            // routing follows it.
            if peer.word_lane_dead_now() {
                tracing::warn!("drover: wire words go unanswered — redialing");
                peer.note(None, "wire words go unanswered — redialing".into())
                    .await;
                break;
            }
            // Wave 1040: the board paints what the store knows WHEN the
            // store knows it — the verify exec rides inside the tick, and
            // the `verifying` state reaches the board while it runs (the
            // live find: `fired → local` for the whole verify window).
            let events = tick_published(
                &store,
                &peer,
                &cfg.id,
                STALL_AFTER_MS,
                &mut cooldown,
                TICK,
                // The paint breathes: the select loop inside stamps
                // every cadence even while the pass holds a long
                // verify — the breath is the select's, not the pass's.
                || {
                    pulse.stamp_breath();
                    publish(&board, &peer, &store)
                },
            )
            .await;
            // A pass COMPLETED: the tick stepped (progress stamp — the
            // second watch's line is for a tick that never comes back).
            pulse.stamp_breath();
            pulse.stamp_pass();
            // Ends this console did not cause (the CLI's cancel, another
            // console's x→y) speak once here — the press's own console
            // already spoke at the press (1015), so `spoken` carries both
            // this pass's own lines and the board journal's press-rows.
            let spoken: Vec<String> = {
                let b = board.read().await;
                events
                    .iter()
                    .map(|e| e.line.clone())
                    .chain(b.journal.iter().map(|l| l.line.clone()))
                    .collect()
            };
            // The sweep's own verdicts are already spoken (the tick's
            // events carry the stall line; offline, the journal merge
            // does): remember them so the edge detector never re-speaks
            // a stall under the verdict grammar — once-only across
            // grammars (see remember_own_stalls).
            remember_own_stalls(&store, &mut ends_seen);
            for ev in foreign_end_notes(&store, &mut ends_seen, &spoken) {
                peer.note(ev.agent, ev.line).await;
            }
            // Births this console did not cause (the CLI's arm, a declared
            // file) speak once here — the F3 lifecycle story starts at the
            // beginning, not at the first fire.
            for ev in foreign_arm_notes(&store, &mut arms_seen) {
                peer.note(ev.agent, ev.line).await;
            }
            for ev in events {
                // Workflow lifecycle (fires, ends, stalls) → the console
                // journal, through the same `note` path as scans. The
                // journal is THIS console's own story — its store rows,
                // its relay link, its peers (the room hears the needs-you
                // tags, not these lines: `Peer::note` writes the local
                // journal, the wire carries no journal channel).
                peer.note(ev.agent, ev.line).await;
            }
            publish(&board, &peer, &store).await;
            announce_needs_you(&store, &peer, &mut announced_needs).await;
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
    // The overflow bumps' per-lane cooldown (wave 1454): a lane whose head
    // is stuck sheds EVERY new request at the door — the door must not feed
    // the watch per request, only per sustained overflow (one bump per lane
    // per 30 s reaches the redial in ~90 s and cannot flap on a single slow
    // call).
    let mut overflow_at: std::collections::HashMap<String, std::time::Instant> = Default::default();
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
        let agent_key = req.agent().to_string();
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
        if !router.route(req, spawn_lane) {
            // The lane overflowed at the door (wave 1454): the SAME
            // word-lane silence the peer's own timeouts speak, only
            // faster — requests that never reach a wire call must still
            // count, or the watch stays blind to the exact wedge it
            // exists for.
            let now = std::time::Instant::now();
            let due = overflow_at.get(&agent_key).map_or(true, |t| {
                now.duration_since(*t) >= std::time::Duration::from_secs(30)
            });
            if due {
                overflow_at.insert(agent_key, now);
                if let Some(peer) = peer_rx.borrow().as_ref() {
                    peer.note_word_fail();
                }
            }
        }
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
/// Returns the verdict words the journal row carries — the manual rescan's
/// reply rides them so its toast speaks the same fact (the twins law).
async fn scan_agent(
    board: crate::board::SharedBoard,
    peer: crate::peer::Peer,
    store: std::sync::Arc<Store>,
    agent: String,
) -> String {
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
                .insert(agent.clone(), cmd_err_words(e));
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
    let words = scan_words(n_clis, n_dialogs, n_active);
    peer.note(Some(name), words.clone()).await;
    words
}

/// The scan's verdict words — ONE constructor for both mouths (wave 1439):
/// the journal note and the manual rescan's reply read the same fact, so
/// the operator's toast and the F3 row can never disagree about what a
/// scan found. A failed scan honestly reads "0 clis · 0 dialogs" (the
/// host answered with nothing) instead of vanishing.
#[must_use]
pub fn scan_words(n_clis: usize, n_dialogs: usize, n_active: usize) -> String {
    format!("scanned · {n_clis} clis · {n_dialogs} dialogs · {n_active} live")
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

/// The dst's EARLY word (the per-field half of the 1041 family, wave
/// 1042): a PROVEN send-only destination can never receive the fire —
/// the exact words the submit toast carries and the 1005 boundary
/// enforces. `None` = the roster proves nothing (capable or unknown:
/// presence, never absence — the resolve_target rule).
#[must_use]
pub fn dst_roster_words(roster: &[remote_agents_shared::AgentInfo], dst: &str) -> Option<String> {
    send_only_words(roster, dst).map(|why| format!("{why} — the fire will refuse there"))
}

/// The verify step's EARLY word: a PROVEN send-only verifier can never
/// run the verify — the 1007 boundary's grammar, with the advice. A
/// send-only dst speaks ALONE: its fire refusal makes every later step
/// moot (one warning on the earliest impossibility, not a lecture about
/// steps that never run). Unknown names ride silent — the roster proves
/// presence, never absence.
#[must_use]
pub fn verify_roster_words(
    roster: &[remote_agents_shared::AgentInfo],
    dst: &str,
    verify: Option<&crate::workflow::VerifyStep>,
) -> Option<String> {
    if dst_roster_words(roster, dst).is_some() {
        return None;
    }
    let v = verify?;
    send_only_words(roster, &v.agent).map(|why| {
        format!("{why} — the verify will refuse there (pick a command-capable verifier)")
    })
}

/// The roster's EARLY words for an arm contract (wave 1041): a PROVEN
/// send-only dst or verifier can never receive the fire / the verify —
/// the engine refuses at the wire boundary (the 1005/1007 gates), but
/// the arm surface that HOLDS the roster (the console's form) says it
/// NOW, before a follow-up task burns on a contract that cannot
/// complete (the live find: an arm with a send-only verifier spent a
/// whole task to learn what the roster already knew). These words are
/// a snapshot WARNING, not a refusal: the workflow arms, the wire stays
/// the judge (the roster may change before the fire/verify runs); an
/// unknown name rides as typed — the roster proves presence, never
/// absence (the resolve_target rule). A send-only dst speaks alone:
/// its fire refusal makes every later step moot. The per-field halves
/// ([`dst_roster_words`], [`verify_roster_words`]) are the SAME words
/// on the form's own rows (wave 1042) — one detector, two fronts (the
/// submit toast and the field while you fill it).
#[must_use]
pub fn arm_roster_words(
    roster: &[remote_agents_shared::AgentInfo],
    dst: &str,
    verify: Option<&crate::workflow::VerifyStep>,
) -> Vec<String> {
    dst_roster_words(roster, dst)
        .into_iter()
        .chain(verify_roster_words(roster, dst, verify))
        .collect()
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

/// The wire reply's error words: the WHOLE chain, not the bare outer
/// context (the 1299 law at the flatten). Every wire toast, verdict and
/// note reads this String downstream — a chain lost here is lost
/// everywhere ("relay writer is gone" without its io word tells the
/// operator nothing). Pure (unit-tested).
#[must_use]
pub fn cmd_err_words(e: anyhow::Error) -> String {
    format!("{e:#}")
}

async fn serve(
    peer: &crate::peer::Peer,
    board: &crate::board::SharedBoard,
    store: &Arc<Store>,
    req: UiRequest,
) {
    match req {
        UiRequest::Cmd { agent, cmd, reply } => {
            let res = peer.command(&agent, cmd).await.map_err(cmd_err_words);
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
            let words = scan_agent(board.clone(), peer.clone(), store.clone(), target).await;
            let _ = reply.send(Ok(words));
        }
        UiRequest::Diag { agent, reply } => {
            // The same gate the scan rides: a send-only peer runs nothing —
            // the probe would park its lane for the peer's command timeout.
            let roster = peer.roster().await;
            if let Err(text) = rescan_gate(&roster, &agent) {
                let _ = reply.send(Err(text));
                return;
            }
            let started = std::time::Instant::now();
            match peer.exec(&agent, DIAG_SCRIPT, DIAG_TIMEOUT_MS).await {
                Ok(out) => {
                    let _ = reply.send(Ok(diag_report(&out, started.elapsed())));
                }
                Err(e) => {
                    let _ = reply.send(Err(format!(
                        "the probe never came back in {} ms: {e:#}",
                        started.elapsed().as_millis()
                    )));
                }
            }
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
    // Other consoles' needs-you words ride the roster's self-tags (wave
    // 1287) — derived fresh every publish, so a peer that leaves takes
    // its word with it (presence, not a synced board).
    let foreign = crate::board::foreign_needs(&roster, peer.info().id.as_str());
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
    b.foreign_needs = foreign;
    b.retain_roster_hosts(&ids);
    // P2 #9 dobór: the board ACCUMULATES the journal across reconnects —
    // a fresh peer's empty window no longer wipes the F3 history.
    b.journal = crate::board::merge_journal(&b.journal, &events, crate::board::JOURNAL_BOARD_CAP);
    b.workflows = workflows;
    b.envelopes = envelopes;
    b.updated_at = crate::now_ms();
}

/// The offline word's journal edge (wave 1307): the connect failure's
/// own word journals ONLY when it CHANGES — a steady backoff retry must
/// not flood F3 (one word per cause, not one per attempt; the 30 s
/// cadence × hours = noise), and a CHANGED word is news (auth refused →
/// unreachable = the world moved; the 652 debug loop died on exactly
/// this ambiguity). Char-safe truncation keeps a hostile io chain from
/// carrying the board (the 1292 law). `None` = nothing to say.
fn offline_word_line(last: &mut Option<String>, word: String) -> Option<String> {
    let word = crate::workflow::truncate(&word, 200);
    if last.as_deref() == Some(word.as_str()) {
        return None;
    }
    *last = Some(word.clone());
    Some(format!("offline: {word}"))
}

/// The tags announcing the store's needs-you board right now (the pure
/// half; the announce shell below is the thin wire side). `Some(empty)`
/// when nothing parks on a human — the PROVEN zero; `None` when the
/// store read failed — the blind mouth fabricates neither data nor the
/// zero: announcing an empty set on an unreadable store would CLEAR the
/// room's word while the park still shouts here (the 1287 word is the
/// room's, not just this console's board).
fn desired_needs_tags(store: &Store) -> Option<Vec<String>> {
    let parked: Vec<crate::needs_you::ParkedWf> = store
        .list()
        .ok()?
        .iter()
        .filter(|w| w.is_needs_human())
        .map(|w| {
            (
                w.id.chars().take(8).collect(),
                w.name.chars().take(40).collect(),
            )
        })
        .collect();
    Some(crate::needs_you::needs_you_tags(&parked))
}

/// Announce the board's needs-you tags when the WORD changed: the store's
/// parked set is diffed against the last announced tags — a steady state
/// sends nothing (no roster churn), a transition (park / unpark / a
/// restart that wakes with parked rows) sends once. The word lives on the
/// roster as this peer's self-tags; another console renders it as `!! N
/// on <peer>` (wave 1287). A failed send keeps the old word — the next
/// tick's diff retries with the then-current state. A failed READ keeps
/// the old word too: the blind mouth announces nothing, so the room
/// keeps its last proven truth until the mouth heals and the next
/// proven diff corrects it (a park that ended unseen clears once, a
/// park that persists stays steady) — a fabricated zero would retract a
/// live shout the store still holds (the wave-1366 law: "I don't know"
/// is not the zero).
async fn announce_needs_you(store: &Store, peer: &crate::peer::Peer, announced: &mut Vec<String>) {
    let Some(tags) = desired_needs_tags(store) else {
        return;
    };
    if &tags == announced {
        return;
    }
    if let Err(e) = peer.announce(tags.clone()).await {
        tracing::warn!("drover: announce needs-you tags: {e}");
        return;
    }
    *announced = tags;
}

/// The room is down, the store is not: the board still reads the store's
/// own truth while offline. Without this the board froze at its last
/// online snapshot — a workflow armed offline (a LOCAL store write) never
/// reached [2] and a queued letter never reached the inbox, while the arm
/// toast promised what the board denied (`drover list` agreed with the
/// store, the screen did not). Only the store-backed sections move: the
/// roster is the room's word (offline it keeps its last state) and
/// `connected` stays false — the honest offline marker. The caller's
/// offline pass also runs the stall sweep (the store's own clock) and
/// merges its verdicts into the journal — a store truth, not a room word.
/// The machine's wire legs (park/fire/verify) stay online-only: offline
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
// Tests: the families live in FILES beside the code they guard (the
// 992 move, engine edition) — `crate::engine::tests` and
// `crate::engine::roster_tests` are the SAME modules the inline mods
// used to be; the product spine above this seam is untouched.
// ============================================================================

#[cfg(test)]
mod tests;

#[cfg(test)]
mod roster_tests;

// The 0.12 law, engine edition continued (wave 1284): the test families
// live in FILES beside the code they guard; the shared harness (FakeFleet,
// the resume fleets, task/tmp_store/wf_all/state) stays in `tests` with
// pub(crate) fixtures the siblings import. The module path of the old
// inline mods does not change.
#[cfg(test)]
mod send_only_tests;

#[cfg(test)]
mod offline_tests;

#[cfg(test)]
mod mail_tests;

#[cfg(test)]
mod sources_tests;

#[cfg(test)]
mod stop_tests;

#[cfg(test)]
mod lifecycle_tests;
