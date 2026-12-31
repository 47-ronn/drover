//! The pane strip's lifecycle (0.12 slice 3): the event-driven refresh
//! CLEARS (the caller was authoritative), the tick poll KEEPS (one silent
//! probe = no news, wave 725), a pending start gets an honest verdict from
//! the next pane list (wave 783), and a dead pane announces through the
//! same announcer as the peeks (wave 789).

use super::*;

impl Ui {
    /// Refresh the pane list for the selected agent. EVENT-driven (boot):
    /// a failed probe CLEARS the list — the caller just did something
    /// authoritative, stale panes must not survive it. The ONLY inline
    /// caller left is the boot's first paint (pre-loop, no keypress);
    /// every switch/landing/poll since wave 748 rides the read worker
    /// ([`Self::switch_refresh`] / [`Self::landing_refresh`] /
    /// [`Self::poll_panes`]).
    pub(crate) fn refresh_panes(&mut self) {
        let id = self.agent_id();
        if id.is_empty() {
            self.panes.clear();
            self.pane_idx = 0;
            // The boot window (wave 1420, live): a restored place aims by
            // ADDRESS before the roster seats the index, so the empty id
            // here is "no seat YET", not "no aim" — the pin must ride the
            // window or it can never land when the strip arrives (the
            // restart landed on the roster's first pane, and the flush
            // then wrote that wrong pane over the file: the place a
            // restart keeps was lost by the restart itself). A genuinely
            // empty address (never aimed; a roster loss clears sel_id
            // before this can run) still unpins.
            if self.sel_id.is_empty() {
                self.pane_sel = None;
            }
            self.screen.clear();
            return;
        }
        match self.cmd_bg(&id, drover_core::remote_agents_shared::Command::PaneList) {
            Ok(drover_core::remote_agents_shared::CommandResult::PaneList { panes }) => {
                self.apply_pane_list(panes);
                self.strip_host = Some(id.clone());
            }
            _ => {
                self.panes.clear();
            }
        }
        self.prune_pane_activity(&id);
    }

    /// The TICK's pane-list poll (BACKLOG #20, found live in 724): the
    /// strip's LIST must age with reality, not only on events — a pane
    /// killed outside (`tmux kill-window`, a dead host) used to hang with
    /// `✓` until an agent switch, and a pane started by someone else never
    /// appeared. Since wave 748 the probe ENQUEUES (the read worker parks
    /// on the reply bound off the console thread). The difference from the
    /// switch's authoritative fill: a failed probe KEEPS the list — one
    /// silent poll is no news, not "no panes" (the strip must not flash
    /// empty on a flaky host).
    pub(crate) fn poll_panes(&mut self) {
        let id = self.agent_id();
        if id.is_empty() {
            return;
        }
        self.read_detached(
            &id,
            drover_core::remote_agents_shared::Command::PaneList,
            ReadKind::List,
        );
    }

    /// Merge a fresh PaneList: the selection follows ITS pane (the
    /// wave-746 roster lesson, pane edition — a pane dying above or a new
    /// one starting above must not slide the cursor onto a neighbor: the
    /// screen and the typing stay with the aimed pane); a pane gone from
    /// the host unpins and the cursor clamps in range. Then a pending
    /// start gets its verdict (wave 783: the list is the judge — a fresh
    /// name aims, a name that was already there corrects the success
    /// toast, a name that never shows up speaks after two silent checks),
    /// and the console's own pty is filtered (the wave-31 mirror loop).
    pub(super) fn apply_pane_list(
        &mut self,
        panes: Vec<drover_core::remote_agents_shared::PaneInfo>,
    ) {
        self.panes = filter_own_panes(panes, self.own_session.as_deref());
        match self.pane_sel.clone() {
            Some(t) => match self.panes.iter().position(|p| p.target == t) {
                Some(i) => self.pane_idx = i,
                None => {
                    self.pane_sel = None;
                    self.pane_idx = self.pane_idx.min(self.panes.len().saturating_sub(1));
                }
            },
            None => {
                // Consult the memory: the operator LEFT this host aiming
                // a pane — the return aims it again instead of sliding
                // onto index 0 (a phantom pane or a neighbor nobody
                // called; the 784/1324 family, pane edition). The list is
                // the judge: a remembered target that is gone (the pane
                // died while away) drops the entry and the cursor clamps
                // honestly at the head.
                if let Some(host) = self.strip_host.clone() {
                    if let Some(remembered) = self.last_pane_sel.remove(&host) {
                        if let Some(i) = self.panes.iter().position(|p| p.target == remembered) {
                            self.pane_idx = i;
                            self.pane_sel = Some(remembered);
                        }
                    }
                }
                self.pane_idx = self.pane_idx.min(self.panes.len().saturating_sub(1));
            }
        }
        // The verdict consumes the ask only on the pane's OWN host's list
        // (strip_host names the list self.panes holds). A pending for
        // another host rides until THAT host's list arrives (the 895 rule:
        // the aimed host's lists must not say "never" about a pane that
        // lives elsewhere).
        let pending_here = self
            .pending_pane
            .as_ref()
            .is_some_and(|p| Some(p.agent.as_str()) == self.strip_host.as_deref());
        if pending_here {
            let panes = self.panes.clone();
            self.resolve_pending_start(&panes, true);
        }
        // The merge reshaped the tree's pane rows (the focused host's
        // subtree) — the tree cursor follows ITS row, not its place
        // (wave 784; the tick alone left a whole poll-cadence window where
        // the card named a neighbor).
        let board = self.board.blocking_read().clone();
        self.retarget_tree(&board);
    }

    /// The pending-start verdict against a pane list. `aim` = the strip
    /// holds THIS host's list and the cursor may drop on the appeared
    /// pane; from a foreign list (the pane's own host answered while the
    /// operator aims elsewhere) appearing consumes the ask silently —
    /// the acceptance toast already spoke, the strip shows the aimed
    /// agent's panes by design.
    pub(super) fn resolve_pending_start(
        &mut self,
        panes: &[drover_core::remote_agents_shared::PaneInfo],
        aim: bool,
    ) {
        let Some(pending) = self.pending_pane.take() else {
            return;
        };
        match pending_verdict(pending, panes) {
            PendingVerdict::AimedNew(i) => {
                if aim {
                    self.aim_pending_pane(i);
                }
            }
            PendingVerdict::AimedExisting(i) => {
                // The host answered Ok but listed nothing new: the
                // acceptance toast spoke too early — correct it.
                let window = panes.get(i).map(|p| p.window.clone()).unwrap_or_default();
                let word = if aim {
                    format!("pane '{window}' was already listed — no new window; aimed at it")
                } else {
                    format!("pane '{window}' was already listed — no new window")
                };
                toast(self, word, true);
                if aim {
                    self.aim_pending_pane(i);
                }
            }
            PendingVerdict::Still(p) => self.pending_pane = Some(p),
            PendingVerdict::Never(name) => {
                toast(
                    self,
                    format!(
                        "pane '{name}' never appeared ({PENDING_PANE_POLLS} pane lists) — the host may have refused the name"
                    ),
                    true,
                );
            }
        }
    }

    /// The verdict's aim: the resolved pane takes the cursor and the pin
    /// (ordinary merges keep the re-aim's verdict above, including the
    /// honest unpin).
    pub(super) fn aim_pending_pane(&mut self, i: usize) {
        self.pane_idx = i;
        self.pane_sel = self.panes.get(i).map(|p| p.target.clone());
        self.remember_pane_sel();
    }

    /// Record the aim under the CURRENT host: every `pane_sel` writer
    /// goes through here, so an agent switch can hand the aim back on
    /// the return ([`Self::last_pane_sel`]). Called where the strip
    /// describes the aimed agent's own list — the only world where the
    /// aim is an aim.
    pub(crate) fn remember_pane_sel(&mut self) {
        let id = self.agent_id();
        if id.is_empty() {
            return;
        }
        if let Some(t) = self.pane_sel.clone() {
            self.last_pane_sel.insert(id, t);
        }
    }

    /// Forget activity for panes that vanished; dead panes say so (P1.2).
    /// The argument is the host's ID (the activity map's key, wave 912).
    pub(super) fn prune_pane_activity(&mut self, name: &str) {
        let prefix = format!("{name}\u{0}");
        let live: std::collections::HashSet<&str> =
            self.panes.iter().map(|p| p.target.as_str()).collect();
        // A target that LEFT the list while we still held its state is a
        // VANISHED pane — the common real death (`kill-window`/`exit`
        // destroy the window outright, so tmux never reports dead=true;
        // found live: the kill announced nothing). The vanish speaks
        // through the same announcer as every other death; a pane whose
        // state was already Dead speaks once, here or in the peek — never
        // twice.
        let vanished: Vec<(String, AgentState)> = self
            .pane_activity
            .iter()
            .filter(|(k, _)| k.starts_with(&prefix) && !live.contains(&k[prefix.len()..]))
            .map(|(k, v)| (k[prefix.len()..].to_string(), v.state))
            .collect();
        self.pane_activity
            .retain(|k, _| !k.starts_with(&prefix) || live.contains(&k[prefix.len()..]));
        for (target, prev) in vanished {
            self.announce_pane_state(name, &target, Some(prev), AgentState::Dead);
        }
        let dead_targets: Vec<String> = self
            .panes
            .iter()
            .filter(|p| p.dead)
            .map(|p| p.target.clone())
            .collect();
        for target in dead_targets {
            let key = pane_key(name, &target);
            let prev = self.pane_activity.get(&key).map(|a| a.state);
            self.pane_activity.insert(
                key,
                PaneActivity {
                    state: AgentState::Dead,
                    last_text: String::new(),
                },
            );
            // The list can be the first to know the pane is gone —
            // the death announces through the SAME announcer as the
            // peek's (wave 789); a repeat pin (prev already Dead) is
            // silence by policy.
            self.announce_pane_state(name, &target, prev, AgentState::Dead);
        }
        // An agent with no panes must not keep showing the previous agent's
        // screen (found live: the title said `local` over `kkk`'s output).
        if self.panes.is_empty() {
            self.screen.clear();
            self.scroll = 0;
            self.history = 0;
            self.direct = false;
            self.direct_buf.clear();
        }
    }
}
