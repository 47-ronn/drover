//! Detached wire jobs and their drains (0.12 slice 2): every send/read
//! leaves the UI thread at once (cmd_bg 2 s / detached workers) and its
//! completion lands here — identity-guarded so a closed or re-aimed surface
//! never resurrects (the invisible-modal class, by construction).

use super::*;

impl Ui {
    /// Background wire read (1 Hz pane/screen peeks, pane lists): same
    /// send-only guard, but a SHORT reply bound. Background data is worth
    /// one small bounded wait per call — a host that went silent keeps the
    /// console responsive (stale screen/state until it answers), instead of
    /// parking the UI thread for the full 30 s per pane (the wave-21
    /// intermittent console freeze: `drover-console` in `futex_do_wait`).
    /// BACKLOG #15: pane SENDS (direct-mode typing, compose ⏎) take the same
    /// short bound — a send is fire-and-ack, and its failure toast is the
    /// honest "host not answering".
    pub(crate) fn cmd_bg(
        &self,
        agent: &str,
        cmd: drover_core::remote_agents_shared::Command,
    ) -> Result<drover_core::remote_agents_shared::CommandResult> {
        self.send_only_check(agent)?;
        models::run_bounded(&self.req, agent, cmd, BG_CMD_TIMEOUT)
    }

    /// Enqueue one user-initiated pane verb OFF the console thread (wave
    /// 745): the keypress returns at once; the ack speaks in the drain with
    /// the verb's own words. Send-only hosts still fail at the door (roster
    /// check, no thread — the same instant toast as before); a host that
    /// stopped answering fills the bounded queue and further sends drop
    /// with an honest toast instead of piling up — and a queue whose
    /// worker died (shutdown, or a crashed sender) refuses just as loudly:
    /// feedback never hides a fault.
    pub(crate) fn send_detached(
        &mut self,
        agent: &str,
        kind: SendKind,
        cmd: drover_core::remote_agents_shared::Command,
    ) {
        if let Err(e) = self.send_only_check(agent) {
            self.send_failed(&kind, &format!("{e:#}"), agent);
            return;
        }
        match self.send_tx.try_send(SendJob {
            agent: agent.to_string(),
            cmd,
            kind,
        }) {
            Ok(()) => {}
            Err(std::sync::mpsc::TrySendError::Full(job)) => self.send_failed(
                &job.kind,
                "the host stopped answering — the send queue is full, this one was dropped",
                agent,
            ),
            Err(std::sync::mpsc::TrySendError::Disconnected(job)) => {
                self.send_failed(&job.kind, "the send worker is gone — dropped", agent)
            }
        }
    }

    /// Enqueue one detached pane READ (wave 748): the switch fill, the
    /// kill follow-up and the tick's peek/poll all leave the console
    /// thread here. Send-only hosts refuse at the door (roster check, no
    /// thread — the §5 instant-fail invariant). A full read queue is "no
    /// news" (the poll's rule): the surface keeps its last honest frame
    /// and the tick re-asks — reads are freshness, never commands, so a
    /// silent host must not toast the operator every second.
    pub(super) fn read_detached(
        &mut self,
        agent: &str,
        cmd: drover_core::remote_agents_shared::Command,
        kind: ReadKind,
    ) {
        if self.send_only_check(agent).is_err() {
            return;
        }
        let _ = self.read_tx.try_send(ReadJob {
            agent: agent.to_string(),
            cmd,
            kind,
        });
    }

    /// The tick's screen poll, detached (wave 745): the loop asks the
    /// worker for a fresh text of the visible pane and NEVER waits for it —
    /// on a silenced host the old inline read cost one 2-s bound per tick
    /// (4 Hz in direct mode: the console parking continuously, exactly the
    /// live repro this wave fixes). Background honesty rules (the
    /// poll_panes precedent): a poll that fails to enqueue, or fails on
    /// the wire, is NO NEWS — the screen keeps its last honest frame,
    /// nothing toasts.
    pub(crate) fn poll_screen_detached(&mut self) {
        let Some(p) = self.pane() else { return };
        let id = self.agent_id();
        if id.is_empty() || self.send_only_check(&id).is_err() {
            return;
        }
        let history = if self.scroll > 0 || self.copy.is_some() {
            self.scrolled_history()
        } else {
            0
        };
        let target = p.target.clone();
        let _ = self.send_tx.try_send(SendJob {
            agent: id,
            cmd: drover_core::remote_agents_shared::Command::PaneRead {
                target: target.clone(),
                history,
            },
            kind: SendKind::ScreenRead { target, history },
        });
    }

    /// The Err side of every send verb, in one place — the handler's own
    /// words and side effects, unchanged (only the thread moved). The
    /// withdraw is its own dialect: the wave-744 outcome words, the journal
    /// line, the row flip.
    pub(super) fn send_failed(&mut self, kind: &SendKind, e: &str, _agent: &str) {
        match kind {
            SendKind::Withdraw {
                task,
                host,
                envelope,
            } => self.finish_withdraw(
                Err(anyhow!("{e}")),
                task.clone(),
                host.clone(),
                envelope.clone(),
            ),
            other => {
                let (prefix, leaves_direct) = match other {
                    SendKind::Direct | SendKind::DirectKey => ("direct", true),
                    SendKind::DirectPaste => ("paste", true),
                    SendKind::Compose { .. } => ("send", false),
                    SendKind::KillPane { .. } => ("kill pane", false),
                    // A background screen poll never reaches the words:
                    // the drain keeps it silent (no news), and
                    // poll_screen_detached never routes failures here.
                    SendKind::ScreenRead { .. } => ("screen", false),
                    SendKind::ResumeStop { .. } => ("stop", false),
                    SendKind::Withdraw { .. } => unreachable!("handled above"),
                };
                if leaves_direct {
                    self.direct = false;
                }
                toast(self, format!("{prefix}: {e}"), true);
            }
        }
    }

    /// The withdraw's second half (the wave-744 contract, drain-driven
    /// now): the cancel's REAL outcome decides the words, the journal
    /// carries the evidence, and the open inbox row flips. A closed inbox
    /// keeps the store-side flip only — the modal is never resurrected
    /// (the invisible-modal bug class).
    pub(super) fn finish_withdraw(
        &mut self,
        cancel: Result<drover_core::remote_agents_shared::CommandResult>,
        task: String,
        host: String,
        envelope: String,
    ) {
        let (words, is_err, journal) = crate::inbox::withdraw_outcome(&cancel, &task, &host);
        toast(self, words, is_err);
        let _ = self.store.record("message", &envelope, &journal);
        if let Some(Modal::Inbox { mail, .. }) = &mut self.modal {
            if let Some(row) = mail.iter_mut().find(|m| m.id == envelope) {
                row.state = "failed".into();
            }
        }
        // The quiet-set membership was taken at the PRESS (the board's
        // delivered → failed transition rides the wake, faster than this
        // cancel's round trip — the 961 ghost window); this drain only
        // speaks the cancel's verdict and flips the open row.
    }

    /// Deliver finished async user-verb jobs (BACKLOG #15) to the modal that
    /// started them. Job ids must match: a result for a closed or replaced
    /// modal is dropped — a closed modal is never resurrected (the
    /// invisible-modal bug class, by construction).
    pub(crate) fn drain_jobs(&mut self) {
        while let Ok(done) = self.jobs.try_recv() {
            match done {
                JobDone::Models {
                    job,
                    current,
                    list,
                    err,
                } => self.fill_models(job, current, list, err),
                JobDone::Clis {
                    job,
                    agent,
                    clis,
                    err,
                } => self.fill_pane_form_clis(job, agent, clis, err),
                JobDone::ModelSet {
                    kind,
                    model,
                    outcome,
                } => match outcome {
                    Ok(()) => toast(self, format!("{} model → {model}", kind.as_str()), false),
                    Err(e) => toast(self, format!("set model: {e}"), true),
                },
                JobDone::KeySet {
                    kind,
                    provider,
                    masked,
                    outcome,
                } => match outcome {
                    Ok(()) => toast(
                        self,
                        format!("{} {provider} key → {masked}", kind.as_str()),
                        false,
                    ),
                    Err(e) => toast(self, format!("set key: {e}"), true),
                },
                JobDone::Task { job, task } => self.fill_task(job, task),
                JobDone::Sent {
                    kind,
                    agent,
                    result,
                    screen,
                } => self.drain_sent(kind, agent, result, screen),
                JobDone::Resumed {
                    agent,
                    title,
                    outcome,
                } => self.drain_resumed(agent, title, outcome),
                JobDone::Searched {
                    agent,
                    query,
                    outcome,
                } => self.drain_searched(agent, query, outcome),
                JobDone::FleetPiece {
                    agent,
                    query,
                    outcome,
                } => self.drain_fleet_piece(agent, query, outcome),
                JobDone::HostTasks { agent, outcome } => self.drain_host_tasks(agent, outcome),
                JobDone::Cited {
                    agent,
                    session_id,
                    seq,
                    outcome,
                } => self.drain_cited(agent, session_id, seq, outcome),
                JobDone::FleetCited {
                    session_id,
                    seq,
                    outcome,
                } => self.drain_fleet_cited(session_id, seq, outcome),
                JobDone::PaneStarted {
                    agent,
                    name,
                    cli,
                    outcome,
                } => self.drain_pane_started(agent, name, cli, outcome),
                JobDone::Read {
                    kind,
                    agent,
                    outcome,
                } => self.drain_read(kind, agent, outcome),
                JobDone::Scanned { host, words, err } => self.drain_scanned(host, words, err),
                JobDone::Diag { job, res } => {
                    // Fill the OPEN modal whose job matches — a closed or
                    // re-aimed one is never resurrected (the 822 contract).
                    if let Some(Modal::HostDiag {
                        job: j, res: slot, ..
                    }) = &mut self.modal
                    {
                        if *j == job {
                            *slot = Some(res);
                        }
                    }
                }
            }
        }
    }

    /// The `d` re-scan's outcome (wave 1440): the host's "scan of X
    /// started" toast is RETIRED before the outcome speaks — success,
    /// verbatim error or the still-running note all END the started
    /// promise. The old append-only drain stacked the verdict next to the
    /// stale start-fact, and the frame claimed a scan was on its way that
    /// had already landed.
    pub(super) fn drain_scanned(&mut self, host: String, words: String, err: bool) {
        let started = format!("scan of {host} started");
        self.toasts.retain(|t| t.text != started);
        toast(self, words, err);
    }

    /// The detached send speaks (wave 745): the verb's own words and side
    /// effects — what the key handler did inline before, minus the park.
    /// The compose echo applies only while the operator is STILL on that
    /// agent's pane: a switch during the reply bound must not hang another
    /// agent's screen under their header (the stale-screen bug class).
    pub(super) fn drain_sent(
        &mut self,
        kind: SendKind,
        agent: String,
        result: std::result::Result<drover_core::remote_agents_shared::CommandResult, String>,
        screen: Option<(String, u32, String)>,
    ) {
        // The withdraw speaks through its own dialect (the wave-744 words)
        // for BOTH outcomes — success ("cancelled on <host>") as much as
        // failure ("the cancel did not land").
        if let SendKind::Withdraw {
            task,
            host,
            envelope,
        } = kind
        {
            let cancel = result.map_err(anyhow::Error::msg);
            self.finish_withdraw(cancel, task, host, envelope);
            return;
        }
        // The resume stop speaks the wave-744 contract's words (both
        // outcomes): "stop sent" only on a CONFIRMED TaskCancel — a down
        // host must not be told dead. The task's END is a separate honest
        // event: the engine's resume poll flips the journal row to
        // `ended <status>` when the host reports it.
        if let SendKind::ResumeStop { task, host } = kind {
            let short: String = task.chars().take(8).collect();
            match result {
                Ok(_) => toast(
                    self,
                    format!("stop sent — task {short} on {host}; the journal speaks its end"),
                    false,
                ),
                Err(e) => toast(self, format!("stop did not land ({e})"), true),
            }
            return;
        }
        // A background screen poll speaks only in pixels: a fresh text IS
        // the update, a failed read is no news — never a toast.
        if let SendKind::ScreenRead { .. } = kind {
            let agent = self.canon(&agent);
            self.apply_screen_echo(&agent, screen);
            return;
        }
        match result {
            Err(e) => self.send_failed(&kind, &e, &agent),
            Ok(_) => match kind {
                SendKind::KillPane {
                    agent: kill_agent,
                    target,
                } => {
                    // The job's host string canonizes to its id (the
                    // wave-912 keyspace): a name-spawned kill (the modal
                    // verbs keep names) and an id-spawned one land in the
                    // same comparisons.
                    let kill_agent = self.canon(&kill_agent);
                    let host = self.display_name(&kill_agent);
                    toast(self, format!("killed {target} on {host}"), false);
                    // OUR action's direct effect (wave 857, live find): the
                    // ack is the fact — drop the pane locally NOW and let
                    // the wire's pane-list that follows merely confirm.
                    // The refresh alone raced a real corner: the last
                    // pane's kill exits the host's tmux server, every
                    // later pane-list errs, and the poll's keep-on-error
                    // rule (725) kept the ghost and its aim alive forever
                    // — the strip advertised a pane that was gone.
                    if self.agent_id() == kill_agent {
                        self.panes.retain(|p| p.target != target);
                        self.pane_sel = None;
                        self.pane_idx = self.pane_idx.min(self.panes.len().saturating_sub(1));
                        if self.panes.is_empty() {
                            self.screen.clear();
                        }
                        self.prune_pane_activity(&kill_agent);
                    }
                    // The strip (and the screen that follows it) learn about
                    // the kill from the read worker (wave 748): the old
                    // inline refresh parked the drain — and the whole
                    // console loop — for 2×2 s on a host that stopped
                    // answering.
                    self.read_detached(
                        &kill_agent,
                        drover_core::remote_agents_shared::Command::PaneList,
                        ReadKind::List,
                    );
                }
                SendKind::Compose { .. } => {
                    let agent = self.canon(&agent);
                    self.apply_screen_echo(&agent, screen)
                }
                _ => {} // direct keys and pastes: success IS the pane itself
            },
        }
    }

    /// Apply a fresh pane text that came back from the worker (the compose
    /// echo, the tick's screen poll): the pane's activity note always
    /// lands (per-agent data, honestly attributed); the SCREEN itself only
    /// while the operator is still on that agent's pane — a switch during
    /// the reply bound must not hang another agent's screen under their
    /// header (the stale-screen bug class). The agent argument is the
    /// host's ID (callers canonize job strings).
    pub(super) fn apply_screen_echo(&mut self, agent: &str, screen: Option<(String, u32, String)>) {
        let Some((target, want, text)) = screen else {
            return;
        };
        let pane = self
            .panes
            .iter()
            .find(|p| p.target == target)
            .map(|p| (p.command.clone(), p.dead));
        if let Some((command, dead)) = pane {
            self.note_pane_text(agent, &target, &command, &text, dead);
        }
        let on_it =
            self.agent_id() == agent && self.pane().map(|p| p.target == target).unwrap_or(false);
        // Copy mode pins its snapshot: a read that was already in flight
        // when the mode was entered must not swap the text under the
        // cursor (wave 748 — in-flight reads are the norm now, the pin
        // needs its own guard, not just the tick's enqueue guards).
        if on_it && self.copy.is_none() {
            // The history window must still match what the surface wants
            // NOW (wave 749): a scrolled read that lands after the
            // operator snapped back to live (End, another crossing) would
            // hang history text under the live cursor. Detaching the
            // scroll read opened this window; the guard closes it for
            // EVERY Screen landing. The marks above still take the fresh
            // text — pane text is pane text whatever the window.
            let want_now = if self.scroll > 0 {
                self.scrolled_history()
            } else {
                0
            };
            if want == want_now {
                // THE PIN (herdr's "stays pinned when you navigate into
                // history"): a scrolled landing keeps the rows the
                // operator reads — the raw bottom-distance would slide the
                // window forward by every line the agent printed under it.
                // Only a SCROLLED old frame pins: the crossing's first
                // landing (old frame live, history 0) keeps the raw
                // distance it always had, and live (scroll 0) keeps
                // following the tail. Copy mode never lands here.
                if self.scroll > 0 && self.history > 0 {
                    self.scroll = crate::screen::pinned_scroll(
                        &self.screen,
                        &text,
                        self.scroll,
                        self.screen_h,
                    );
                }
                self.screen = text;
                self.history = want;
            }
        }
    }

    // === detached user verbs (wave 747) ===================================
    // Each speaks with the verb's own words — the ones its sync call used
    // to say inline — and drops what has nothing to land on (a closed or
    // replaced surface is never resurrected; the invisible-modal bug class,
    // by construction).

    /// Resume: the form closed at submit; wherever the operator is now, the
    /// toast is the true answer about THAT dispatch. The queued task is
    /// also TRACKED (BACKLOG #29): the row lands in the store, the engine
    /// polls it to the end, and the F3 journal speaks the end the toast
    /// used to swallow (a local SQLite write — microseconds, no wire).
    pub(super) fn drain_resumed(
        &mut self,
        agent: String,
        title: String,
        outcome: std::result::Result<drover_core::remote_agents_shared::CommandResult, String>,
    ) {
        match outcome {
            Ok(drover_core::remote_agents_shared::CommandResult::TaskQueued { id: task }) => {
                drover_core::tasks::track_resume(&self.store, &agent, &title, &task);
                toast(
                    self,
                    format!(
                        "resumed \"{}\" on {agent} → task {}",
                        shorten(&title, 30),
                        task.chars().take(8).collect::<String>()
                    ),
                    false,
                );
            }
            Ok(_) => toast(self, "resume queued".into(), false),
            Err(e) => toast(self, format!("resume: {e}"), true),
        }
    }

    /// History search: the form the answer belongs to must STILL be open,
    /// same host, same query — an edited query means a newer search is due
    /// (its own answer will replace this one's slot honestly).
    pub(super) fn drain_searched(
        &mut self,
        agent: String,
        query: String,
        outcome: std::result::Result<
            Vec<drover_core::remote_agents_shared::SessionSearchHit>,
            String,
        >,
    ) {
        let same = matches!(
            &self.modal,
            Some(Modal::SearchForm { agent: a, query: q })
                if *a == agent && q.as_str() == query
        );
        // The answer clears the wait it belongs to (wave 1313): hit
        // list, honest empty, or wire error — the ask is FINISHED, the
        // form must not keep saying "searching". A mismatched answer
        // (another agent, another query) is somebody else's wait.
        if self
            .search_pending
            .as_ref()
            .is_some_and(|(a, q)| *a == agent && *q == query)
        {
            self.search_pending = None;
        }
        if !same {
            return;
        }
        match outcome {
            Ok(hits) if hits.is_empty() => {
                self.modal = Some(Modal::Info {
                    title: " history search ".into(),
                    body: format!("no hits for {query:?} on {agent}"),
                    scroll: 0,
                    filter: None,
                    applied: String::new(),
                });
            }
            Ok(hits) => {
                self.modal = Some(Modal::SearchHits {
                    agent,
                    hits,
                    cursor: 0,
                    win: 0, // fresh open: the const applies until the first paint
                });
            }
            Err(e) => toast(self, format!("search: {e}"), true),
        }
    }

    /// One host's answer in the fleet search (wave 786). The same-query
    /// fleet form must still be open — a retyped query means a newer search
    /// is due, a closed form is never resurrected. The last piece merges
    /// every host's answer in roster order (the asked order, not arrival).
    pub(super) fn drain_fleet_piece(
        &mut self,
        agent: String,
        query: String,
        outcome: std::result::Result<
            Vec<drover_core::remote_agents_shared::SessionSearchHit>,
            String,
        >,
    ) {
        let same = matches!(
            &self.modal,
            Some(Modal::FleetSearchForm { query: q })
                if q.as_str() == query
        ) && self.fleet_search.as_ref().is_some_and(|p| p.query == query);
        if !same {
            return;
        }
        let Some(p) = &mut self.fleet_search else {
            unreachable!("checked above");
        };
        p.answers.push((agent, outcome));
        if !p.ready() {
            return; // still waiting for the rest of the fleet
        }
        let pending = self.fleet_search.take().expect("checked above");
        let pieces: Vec<_> = pending
            .asked
            .iter()
            .map(|a| {
                pending
                    .answers
                    .iter()
                    .find(|(x, _)| x == a)
                    .cloned()
                    .expect("ready means every asked host answered")
            })
            .collect();
        let (rows, notes) = crate::fleet_search::fleet_merge(&pieces);
        if rows.is_empty() {
            // Honest empty answer — and the failed hosts still speak.
            let mut body = format!(
                "no hits for {:?} across {} hosts",
                pending.query,
                pending.asked.len()
            );
            for n in &notes {
                body.push_str(&format!("\n{n}"));
            }
            self.modal = Some(Modal::Info {
                title: " fleet history search ".into(),
                body,
                scroll: 0,
                filter: None,
                applied: String::new(),
            });
        } else {
            self.modal = Some(Modal::FleetHits {
                rows,
                cursor: 0,
                notes,
                win: 0, // fresh open: the const applies until the first paint
            });
        }
    }

    /// The fleet cited-context jump (wave 786): the fleet hits must still
    /// be open with the cursor on the cited hit — a moved cursor means the
    /// operator is reading another row. An answer without a transcript
    /// keeps the hits (the per-host drain's shape).
    pub(super) fn drain_fleet_cited(
        &mut self,
        session_id: String,
        seq: u32,
        outcome: std::result::Result<
            Option<Vec<drover_core::remote_agents_shared::SessionMessage>>,
            String,
        >,
    ) {
        // The answer ends the wait wherever it lands (wave 1315, the
        // family law): transcript, honest no-transcript, or wire error —
        // the ask is FINISHED, the view must not keep saying "fetching".
        if self
            .cited_pending
            .as_ref()
            .is_some_and(|(_, s, q)| *s == session_id && *q == seq)
        {
            self.cited_pending = None;
        }
        let still = matches!(
            &self.modal,
            Some(Modal::FleetHits { rows, cursor, .. })
                if rows
                    .get(*cursor)
                    .is_some_and(|r| r.hit.session_id == session_id && r.hit.seq == seq)
        );
        if !still {
            return;
        }
        let Some(Modal::FleetHits {
            rows,
            cursor,
            notes,
            win,
        }) = self.modal.take()
        else {
            unreachable!("matched above");
        };
        match outcome {
            Ok(Some(messages)) => {
                self.modal = Some(Modal::FleetTranscript {
                    rows,
                    cursor,
                    notes,
                    messages,
                });
            }
            Ok(None) => {
                // The host answered without a transcript: the view stays.
                self.modal = Some(Modal::FleetHits {
                    rows,
                    cursor,
                    notes,
                    win,
                });
            }
            Err(e) => {
                toast(self, format!("transcript: {e}"), true);
                self.modal = Some(Modal::FleetHits {
                    rows,
                    cursor,
                    notes,
                    win,
                });
            }
        }
    }

    /// The src picker's task list. Two landing spots: the OPEN picker for
    /// that host (the Tab case) refills; the arm form the operator is IN
    /// gains the picker over its CURRENT editors (wave 1316 — the clone
    /// dispatch keeps them live; the landing is gated on the wait still
    /// being THIS ask's, so a submitted/escaped form's late answer lands
    /// nowhere).
    pub(super) fn drain_host_tasks(
        &mut self,
        agent: String,
        outcome: std::result::Result<drover_core::remote_agents_shared::CommandResult, String>,
    ) {
        // The wait's liveness BEFORE the answer clears it (wave 1316):
        // the landing may only speak for the form whose ask is still
        // outstanding.
        let wait_live = self.src_pending.as_deref() == Some(agent.as_str());
        // The answer ends the wait wherever it lands (wave 1314, the 1313
        // law): task list, honest "old host?", or wire error — the ask is
        // FINISHED, the form must not keep saying "fetching".
        if wait_live {
            self.src_pending = None;
        }
        let tasks = match outcome {
            Ok(drover_core::remote_agents_shared::CommandResult::TaskList { tasks }) => Some(tasks),
            Ok(_) => None, // the host answered without a list: "old host?" below
            Err(e) => {
                // Words about the wire are honest wherever they land (the
                // 800 rule keeps the live surface); the carried-form
                // re-put died with the snapshot (wave 1316).
                toast(self, format!("{agent}: {e}"), true);
                return;
            }
        };
        // Peek first, act after: the modal identity decides the landing
        // spot, and each spot takes/replaces the modal once.
        let in_picker = matches!(
            &self.modal,
            Some(Modal::SrcPicker(p)) if p.agent == agent
        );
        if in_picker {
            let Some(Modal::SrcPicker(p)) = &mut self.modal else {
                unreachable!("matched above");
            };
            if let Some(tasks) = tasks {
                p.tasks = tasks;
                p.cursor = 0;
                // The query survives the refill (the family: the filter is
                // part of the picker's state, a Tab to the next host keeps
                // the intent) — reseat the cursor onto the shown set so the
                // landing names a visible row (the 802 pre-step rule).
                let shown = crate::src_picker::shown(&p.tasks, p.query.as_str());
                p.cursor = crate::wf_filter::shown_reseat(&shown, 0);
            } else {
                // The picker's host stopped listing tasks: say it, keep what
                // the picker had (the Tab words, verbatim).
                toast(self, format!("{agent}: no task list (old host?)"), true);
            }
            return;
        }
        // The open path lands the picker over the form the operator is IN:
        // the CURRENT form's editors are the truth of what was typed, and
        // the wait must still be THIS ask's (a form that submitted or
        // escaped since ended its wait — its late answer lands nowhere).
        if wait_live {
            if let Some(Modal::ArmForm(f)) = &self.modal {
                let form = f.clone();
                match tasks {
                    Some(tasks) => open_src_picker_with_tasks(self, form, &agent, tasks),
                    None => {
                        toast(
                            self,
                            format!("{agent}: no task list (old host?) — arm via --src a:t"),
                            true,
                        );
                    }
                }
            }
        }
        // else: closed/replaced/wait spent — never resurrected.
    }

    /// The cited-context jump: the hits view must still be open, and the
    /// cursor still ON the hit that was cited — a moved cursor means the
    /// operator is reading another row; ⏎ again re-asks. An answer without
    /// a transcript keeps the hits silently (the old `Ok(_) => {}`).
    pub(super) fn drain_cited(
        &mut self,
        agent: String,
        session_id: String,
        seq: u32,
        outcome: std::result::Result<
            Option<Vec<drover_core::remote_agents_shared::SessionMessage>>,
            String,
        >,
    ) {
        // The answer ends the wait wherever it lands (wave 1315, the
        // family law): transcript, honest no-transcript, or wire error —
        // the ask is FINISHED, the view must not keep saying "fetching".
        if self
            .cited_pending
            .as_ref()
            .is_some_and(|(a, s, q)| *a == agent && *s == session_id && *q == seq)
        {
            self.cited_pending = None;
        }
        let still = matches!(
            &self.modal,
            Some(Modal::SearchHits { agent: a, hits, cursor, .. })
                if *a == agent
                    && hits
                        .get(*cursor)
                        .is_some_and(|h| h.session_id == session_id && h.seq == seq)
        );
        if !still {
            return;
        }
        let Some(Modal::SearchHits {
            agent,
            hits,
            cursor,
            win,
        }) = self.modal.take()
        else {
            unreachable!("matched above");
        };
        match outcome {
            Ok(Some(messages)) => {
                self.modal = Some(Modal::TranscriptView {
                    agent,
                    hits,
                    cursor,
                    messages,
                });
            }
            Ok(None) => {
                // The host answered without a transcript: the view stays.
                self.modal = Some(Modal::SearchHits {
                    agent,
                    hits,
                    cursor,
                    win,
                });
            }
            Err(e) => {
                toast(self, format!("transcript: {e}"), true);
                self.modal = Some(Modal::SearchHits {
                    agent,
                    hits,
                    cursor,
                    win,
                });
            }
        }
    }

    /// Pane start: the toast is the answer (the verb's own words); the
    /// started pane is aimed at (wave 703) the moment a pane list lands it.
    pub(super) fn drain_pane_started(
        &mut self,
        agent: String,
        name: String,
        cli: usize,
        outcome: std::result::Result<drover_core::remote_agents_shared::CommandResult, String>,
    ) {
        // The job's host string canonizes to its id (the wave-912 keyspace):
        // the pending start, the follow-up list and the strip compare ids.
        let agent = self.canon(&agent);
        match outcome {
            Ok(_) => {
                let host = self.display_name(&agent);
                toast(
                    self,
                    format!("pane '{name}' ({}) on {host}", crate::ui::cli_label(cli)),
                    false,
                );
                // The before-state at the ask: while the strip holds THIS
                // agent's list we can tell a new window from a name that
                // was already there (the duplicate refusal of #31) — from
                // anywhere else presence is the verdict's whole evidence.
                let was_listed = self.strip_host.as_deref() == Some(agent.as_str())
                    && self.panes.iter().any(|p| p.window == name);
                self.pending_pane = Some(PendingStart {
                    agent: agent.clone(),
                    name: name.clone(),
                    was_listed,
                    polls: 0,
                });
                // The pane's OWN host refreshes off-thread — ALWAYS, not
                // only while the operator sits there (the 895 rule: the
                // verdict rides that host's list, wherever the operator
                // aims meanwhile). The console never waits for it (wave
                // 748: it rides the read worker like every other pane
                // read).
                self.read_detached(
                    &agent,
                    drover_core::remote_agents_shared::Command::PaneList,
                    ReadKind::List,
                );
            }
            Err(e) => toast(self, format!("start pane: {e}"), true),
        }
    }

    /// A detached pane list for the host a pane was just started on: same
    /// authority as the event-driven refresh (apply), but a failure is the
    /// poll's "no news" — the tick re-checks in ~10 s, the strip must not
    /// flash empty behind a pane that was just asked for.
    pub(super) fn drain_panes(
        &mut self,
        agent: String,
        panes: std::result::Result<Vec<drover_core::remote_agents_shared::PaneInfo>, String>,
    ) {
        // The job's host string canonizes to its id (the wave-912 keyspace):
        // every comparison and cache write below speaks ids.
        let agent = self.canon(&agent);
        // A foreign list still flows when a pending start lives on THAT
        // host (the 895 rule: the verdict consumes the pane's own host's
        // lists — the aimed host's lists must not judge a pane that
        // landed elsewhere).
        let pending_host = self.pending_pane.as_ref().is_some_and(|p| p.agent == agent);
        if self.agent_id() != agent && !pending_host {
            return;
        }
        let Ok(list) = panes else {
            return;
        };
        // BACKLOG #81 (found live in 1397): ONE empty Ok collapsed the
        // aimed host's whole subtree and the list never recovered — the
        // same lie as an Err, one door later. While a pending start rides
        // on THIS host the emptiness is no-news: the strip keeps its last
        // honest frame and the ask keeps riding (its patience counts
        // healthy lists — a refused name still speaks its word). With no
        // ask riding, the emptiness is authoritative: the panes really
        // died (a kill-session from outside) and the strip follows
        // reality.
        if list.is_empty() && pending_host {
            return;
        }
        if self.agent_id() == agent {
            // The fleet cache keeps the aimed agent's list too (wave 876):
            // the moment this agent is no longer aimed, its cached targets
            // are already fresh — the foreign peek never starts blind.
            self.fleet.panes.insert(agent.clone(), list.clone());
            self.apply_pane_list(list);
            // A ctrl+n cross-agent jump (wave 876): the console landed on
            // THIS agent for an announced question. When the pane is in
            // the strip, the cursor drops on it; if it is gone already,
            // the words say so. The resolution waits for the strip (the
            // jump set the selection state), never guesses before it.
            if let Some((jump_agent, target)) = self.fleet.pending_jump.clone() {
                if jump_agent == agent {
                    self.fleet.pending_jump = None;
                    let jump_host = self.display_name(&jump_agent);
                    match self.panes.iter().position(|p| p.target == target) {
                        Some(i) => {
                            // The landing, not a new move: the record was
                            // taken at the operator's press (select_agent)
                            // — select_pane_landed re-aims without
                            // flipping the jump-back record onto the
                            // destination.
                            self.select_pane_landed(i);
                            toast(self, format!("→ {target} ({jump_host})"), false);
                        }
                        None => {
                            toast(self, format!("{target} ({jump_host}) is gone"), true);
                        }
                    }
                }
            }
            self.strip_host = Some(agent.clone());
            self.prune_pane_activity(&agent);
            // The screen follows its list (wave 748): a switch cleared it
            // at press — when the strip came back with a pane, the read
            // worker fetches that pane's text. Only an EMPTY screen asks:
            // a periodic poll landing on a live screen would only pile
            // redundant reads on the worker (the tick's own poll already
            // keeps the screen fresh), and copy mode's pin is not touched.
            if self.view == View::Screen
                && self.copy.is_none()
                && self.screen.is_empty()
                && self.pane().is_some()
            {
                let p = self.pane().unwrap().target.clone();
                self.read_detached(
                    &agent,
                    drover_core::remote_agents_shared::Command::PaneRead {
                        target: p.clone(),
                        history: 0,
                    },
                    ReadKind::Screen {
                        target: p,
                        history: 0,
                    },
                );
            }
        } else {
            // The pending pane's OWN host answered while the operator aims
            // elsewhere: only the verdict consumes this list — the strip
            // keeps showing the aimed agent's panes (by design), the aim
            // arms stay quiet (nothing to aim at from a foreign list).
            self.resolve_pending_start(&list, false);
        }
    }

    /// One detached read landed (wave 748): each kind applies by its own
    /// rules — the list through drain_panes, a peek into the activity
    /// marks, a screen only while the operator is still on that pane (and
    /// never under copy mode's pin). A failed read is "no news": the
    /// surface keeps its last honest frame, the tick re-asks.
    pub(super) fn drain_read(
        &mut self,
        kind: ReadKind,
        agent: String,
        outcome: std::result::Result<drover_core::remote_agents_shared::CommandResult, String>,
    ) {
        // The job's host string canonizes to its id (the wave-912 keyspace).
        let agent = self.canon(&agent);
        match kind {
            ReadKind::List => {
                let panes = outcome.and_then(|res| match res {
                    drover_core::remote_agents_shared::CommandResult::PaneList { panes } => {
                        Ok(panes)
                    }
                    _ => Err("no pane list".into()),
                });
                self.drain_panes(agent, panes);
            }
            ReadKind::Peek { target } => {
                // Freshness for the activity marks: the pane must still be
                // in THIS agent's strip (its command/dead labels live
                // there); a peek for a host the operator already left is
                // dropped — switching back re-peeks.
                let Ok(drover_core::remote_agents_shared::CommandResult::PaneText { text }) =
                    outcome
                else {
                    return;
                };
                if self.agent_id() != agent {
                    return;
                }
                if let Some(p) = self.panes.iter().find(|p| p.target == target) {
                    let (pane_target, command, dead) =
                        (p.target.clone(), p.command.clone(), p.dead);
                    self.note_pane_text(&agent, &pane_target, &command, &text, dead);
                }
            }
            ReadKind::FleetList => {
                // The fleet cache takes EVERY polled agent's list (wave
                // 876) — the foreign peek walks it. No vanish handling:
                // death stays the aimed agent's list duty (the 789
                // contract), a foreign vanish just stops being peeked.
                if let Ok(drover_core::remote_agents_shared::CommandResult::PaneList { panes }) =
                    outcome
                {
                    // The stale-state sweep (wave 877): a foreign note can
                    // outlive its pane — the state map holds Waiting for a
                    // pane the list no longer has, and a RE-ASK on a
                    // reincarnated target would then ride prev==Waiting
                    // into silence (a missed question). The list landing
                    // is the authoritative moment: entries of THIS agent
                    // whose pane is gone drop silently (no ✝ — the
                    // foreign cut holds; the aimed agent's prune keeps
                    // its own announce).
                    let targets: std::collections::HashSet<&str> =
                        panes.iter().map(|p| p.target.as_str()).collect();
                    let prefix = format!("{agent}\0");
                    self.pane_activity.retain(|key, _| {
                        let Some(t) = key.strip_prefix(&prefix) else {
                            return true; // another agent's entry
                        };
                        targets.contains(t)
                    });
                    self.fleet.panes.insert(agent, panes);
                }
            }
            ReadKind::FleetPeek { target } => {
                // A foreign pane's state note (wave 876): the same detect
                // + announce path — `watching` is false by definition
                // (the pane belongs to another agent than the aimed one).
                // Errors stay silent: a slow host is "no news", not a
                // death (the honest 732/738 words belong where a human
                // waits on them).
                if let Ok(drover_core::remote_agents_shared::CommandResult::PaneText { text }) =
                    outcome
                {
                    let (command, dead) = self
                        .fleet
                        .panes
                        .get(&agent)
                        .and_then(|ps| ps.iter().find(|p| p.target == target))
                        .map(|p| (p.command.clone(), p.dead))
                        .unwrap_or_default();
                    self.note_pane_text(&agent, &target, &command, &text, dead);
                }
            }
            ReadKind::Screen { target, history } => {
                let text = match outcome {
                    Ok(drover_core::remote_agents_shared::CommandResult::PaneText { text }) => {
                        Some(text)
                    }
                    _ => None, // no news: the last honest frame stands
                };
                if let Some(text) = text {
                    self.apply_screen_echo(&agent, Some((target, history, text)));
                }
            }
        }
    }

    /// Test-only: drain jobs until a toast containing `needle` shows up —
    /// the detached sends' acks arrive one frame after the keypress — with
    /// a deadline so a broken worker fails fast instead of hanging.
    #[cfg(test)]
    pub(crate) fn drain_until_toast(&mut self, needle: &str) {
        self.drain_until(&|ui| ui.toasts.iter().any(|t| t.text.contains(needle)));
    }

    /// Drain jobs until `ready` holds (the detached user verbs land one
    /// frame after the keypress) — with a deadline so a broken worker fails
    /// instead of hanging the test. The patience is storm-tolerant: a
    /// loaded machine schedules the fake engine late, and the deadline
    /// must survive that (the 2026-12-22 compile storm blew the old 5 s
    /// red and cost a wave to a false gate). 30 s still bounds the red.
    #[cfg(test)]
    pub(crate) fn drain_until(&mut self, ready: &impl Fn(&Ui) -> bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while std::time::Instant::now() < deadline {
            self.drain_jobs();
            if ready(self) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!(
            "the ready condition never held within the deadline; modal={:?} toasts={:?}",
            self.modal.is_some(),
            self.toasts
        );
    }
    /// Fill the open model picker from its job. The picker that started the
    /// job upgrades; anything else (esc'd, swapped, a NEWER picker) drops the
    /// result.
    /// The pane form's CLI probe landed (wave 822): patch the OPEN form's
    /// carried list — identity-guarded on the job id and the agent word, a
    /// closed or re-aimed form is never resurrected (the invisible-modal
    /// class, by construction). A failed probe keeps the shell-only
    /// snapshot and says so once — the form works, shell is always offered.
    pub(super) fn fill_pane_form_clis(
        &mut self,
        job: u64,
        agent: String,
        clis: Vec<usize>,
        err: Option<String>,
    ) {
        let verdict = {
            let Some(Modal::PaneForm {
                job: j,
                agent: form_agent,
                clis: form_clis,
                ..
            }) = &mut self.modal
            else {
                return;
            };
            if *j != Some(job) || form_agent.as_str() != agent {
                return;
            }
            *j = None; // the probe answered — done, whatever it said
            match err {
                Some(e) => Err(e), // keep the [0] snapshot — the probe said "no news"
                None => {
                    *form_clis = clis;
                    Ok(())
                }
            }
        };
        if let Err(e) = verdict {
            toast(self, format!("clis: {e} — shell offered"), true);
        }
    }

    pub(super) fn fill_models(
        &mut self,
        job: u64,
        current: Option<String>,
        list: Vec<String>,
        err: Option<String>,
    ) {
        let Some(Modal::ModelPicker(crate::model_picker::ModelPickerState {
            job: j,
            agent,
            kind,
            path,
            query,
            typing,
            ..
        })) = self.modal.clone()
        else {
            return;
        };
        if j != Some(job) {
            return;
        }
        if let Some(e) = err {
            // The probe never answered: a silent host. Say it and close —
            // don't fall back to the free-text form for a host that isn't
            // there (it would look like the key "worked").
            self.modal = None;
            toast(self, format!("models: {e}"), true);
            return;
        }
        if list.is_empty() {
            // A host that answered but has no model list (CLI without one):
            // the free-text form, prefilled with the current model. The
            // WHERE word rides the swap (the 1031 contract, model half) —
            // the form says where its ⏎ writes.
            self.modal = Some(Modal::ModelForm {
                agent,
                kind,
                value: TextEditor::new(current.as_deref().unwrap_or(""), true),
                path,
            });
        } else {
            let cursor = current
                .as_ref()
                .and_then(|c| list.iter().position(|m| m == c))
                .unwrap_or(0);
            // A query pre-typed while the list loaded applies now; the
            // cursor reseats onto a shown model (an applied filter that
            // hides the current model never strands the cursor).
            let shown = crate::model_picker::shown_models(&list, query.as_str());
            let cursor = crate::wf_filter::shown_reseat(&shown, cursor);
            self.modal = Some(Modal::ModelPicker(crate::model_picker::ModelPickerState {
                agent,
                kind,
                job: None,
                models: list,
                current,
                cursor,
                path,
                query,
                typing,
                win: 0, // fresh open: the const applies until the first paint
            }));
        }
    }

    /// Fill the open task transcript from its job: the task, a "task not
    /// found" toast, or the wire error — only for the modal that started
    /// it. Wave 798: the job may also be the live refresher's re-fetch on
    /// a HELD snapshot — then "not found"/error must not close the
    /// reading surface: the snapshot stays as the honest last-known state
    /// and the polling stops (the 639/797 rule — a reading surface never
    /// closes itself). Only the initial fill answers hard.
    pub(super) fn fill_task(
        &mut self,
        job: u64,
        task: std::result::Result<
            Option<drover_core::remote_agents_shared::AutonomousTask>,
            String,
        >,
    ) {
        let Some(Modal::TaskTranscript {
            job: j,
            wf_name,
            agent,
            scroll,
            hx,
            at_tail,
            verify,
            wf_id,
            verify_ts,
            receipt,
            task: held,
            restore,
            filter,
            applied,
            history,
            hcur,
        }) = self.modal.clone()
        else {
            return;
        };
        if j != Some(job) {
            return;
        }
        match task {
            Ok(Some(t)) => {
                // The ride (wave 1225, the 1155 family): a reader sitting
                // on the tail follows the grown body — `usize::MAX` and
                // the paint's clamp land them on the NEW tail; a reader
                // scrolled into history keeps their offset (the
                // top-anchored scroll pins by construction).
                let scroll = crate::transcript::follow_tail(at_tail, scroll);
                self.modal = Some(Modal::TaskTranscript {
                    wf_name,
                    agent,
                    task: Some(t),
                    scroll,
                    hx,
                    at_tail,
                    verify,
                    wf_id,
                    verify_ts,
                    receipt,
                    job: None,
                    restore,
                    // The narrowing rides the refetch: a running task's
                    // ~2s refresh must not silently lift the reader's
                    // filter (the вчерашнее-состояние class).
                    filter,
                    applied,
                    history,
                    hcur,
                });
            }
            Ok(None) => {
                // A resume modal carries the store's receipt (wave 771):
                // the host forgetting the task is not a dead end — the
                // receipt IS the honest answer, the modal stays. A board
                // transcript closes with the toast, as before — but a
                // REFRESH on a held snapshot keeps the snapshot (wave 798).
                if receipt.is_some() || held.is_some() {
                    self.modal = Some(Modal::TaskTranscript {
                        wf_name,
                        agent,
                        task: held,
                        scroll,
                        hx,
                        at_tail,
                        verify,
                        wf_id,
                        verify_ts,
                        receipt,
                        job: None,
                        restore,
                        filter,
                        applied,
                        history,
                        hcur,
                    });
                } else {
                    self.modal = None;
                    toast(
                        self,
                        format!("task not found on {agent} (host restarted?)"),
                        true,
                    );
                }
            }
            Err(e) => {
                // The initial fill failing is the honest dead end; a
                // refresh failing (host blinked mid-read) just stops the
                // polling — the held snapshot is what the reader has.
                if held.is_none() {
                    self.modal = None;
                    toast(self, format!("transcript: {e}"), true);
                } else {
                    self.modal = Some(Modal::TaskTranscript {
                        wf_name,
                        agent,
                        task: held,
                        scroll,
                        hx,
                        at_tail,
                        verify,
                        wf_id,
                        verify_ts,
                        receipt,
                        job: None,
                        restore,
                        filter,
                        applied,
                        history,
                        hcur,
                    });
                }
            }
        }
    }

    /// Wave 798: the open transcript's quiet re-fetch. Called every idle
    /// tick; [`crate::transcript::refresh_due`] gates it to ~2 s and to a
    /// held queued/running snapshot with nothing in flight. Spawns the
    /// same detached bounded `TaskGet` worker as the open (BACKLOG #15) —
    /// the console never waits on the wire.
    pub(super) fn refresh_transcript(&mut self, ticks: u32) {
        use drover_core::remote_agents_shared::Command;
        let (agent, task_id) = match &self.modal {
            Some(Modal::TaskTranscript {
                task: Some(t),
                agent,
                job,
                receipt,
                ..
            }) => {
                if !crate::transcript::refresh_due(ticks, Some(t), job.is_some(), receipt.is_some())
                {
                    return;
                }
                (agent.clone(), t.id.clone())
            }
            _ => return,
        };
        let job = next_job_id();
        let tx = self.job_tx.clone();
        let req = self.req.clone();
        std::thread::spawn(move || {
            let res = models::task_get_outcome(
                models::run_bounded(
                    &req,
                    &agent,
                    Command::TaskGet {
                        id: task_id.clone(),
                    },
                    drover_core::models::CMD_REPLY_TIMEOUT,
                ),
                &task_id,
            );
            let _ = tx.send(JobDone::Task { job, task: res });
        });
        if let Some(Modal::TaskTranscript { job: j, .. }) = &mut self.modal {
            *j = Some(job);
        }
    }
}
