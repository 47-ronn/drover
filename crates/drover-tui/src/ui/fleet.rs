//! The fleet roster's identity and its bounded peeks (0.12 slice 2): who is
//! here, what each host runs, and the send-only guard — every wire call
//! rides the UiRequest channel with its short bound (the wave-22/24 lesson).

use super::*;

impl Ui {
    pub(crate) fn agents(&self) -> Vec<drover_core::AgentInfo> {
        self.board.blocking_read().agents.clone()
    }
    pub(crate) fn agent(&self) -> Option<drover_core::AgentInfo> {
        self.agents().get(self.agent_idx).cloned()
    }
    pub(crate) fn agent_name(&self) -> String {
        self.agent().map(|a| a.name).unwrap_or_default()
    }
    /// The aimed agent's ID — the ADDRESS everything the spine does rides
    /// on (the wave-909 rule, console edition): reads, peeks, typing and
    /// the caches speak ids, so two same-named hosts stay two hosts. The
    /// name ([Self::agent_name]) stays for words.
    pub(crate) fn agent_id(&self) -> String {
        self.agent().map(|a| a.id).unwrap_or_default()
    }
    /// The words' name for an address: the roster's name for that id, or
    /// the raw id when nobody carries it any more (the host left — the
    /// words stay honest even then). Never an address: compare ids, print
    /// this.
    pub(crate) fn display_name(&self, id: &str) -> String {
        self.agents()
            .iter()
            .find(|a| a.id == id)
            .map(|a| a.name.clone())
            .unwrap_or_else(|| id.to_string())
    }
    /// Normalize a job-carried host string to its id (the wave-909
    /// resolver): an id passes through, a UNIQUE name resolves, an unknown
    /// string rides (the relay names the miss). Ambiguous names never
    /// reach the drains — the wire refused the job and Err outcomes skip
    /// every cache — so the Err path falls back to the raw string and the
    /// comparison simply misses. This is what keeps ONE keyspace: jobs
    /// spawned from names (the modal verbs) and jobs spawned from ids (the
    /// spine) land in the same id-keyed caches.
    pub(super) fn canon(&self, agent: &str) -> String {
        drover_core::peer::resolve_target(&self.agents(), agent).unwrap_or_else(|_| agent.into())
    }
    pub(crate) fn pane(&self) -> Option<drover_core::remote_agents_shared::PaneInfo> {
        self.panes.get(self.pane_idx).cloned()
    }
    /// Detected state of a pane (P1.2), if we have seen its screen. The
    /// agent argument is the host's ID (the wave-912 address truth): two
    /// same-named hosts keep their pane states apart.
    pub(crate) fn pane_state(&self, agent: &str, target: &str) -> Option<AgentState> {
        if target.is_empty() {
            return None;
        }
        self.pane_activity
            .get(&pane_key(agent, target))
            .map(|a| a.state)
    }

    /// The agent's aggregate word (waves 1410/1411): the states its panes
    /// already speak — the AIMED agent's live strip, the fleet cache for
    /// the others (the same merge the navigator, the sidebar and the tree
    /// speak — one source of truth per host). The console's own pty never
    /// votes (the wave-31 rule: the pane you sit in is not a voice — a
    /// foreign host's cached list may still name it); unseen panes don't
    /// vote ([`AgentState::aggregate`]); a send-only peer (no list
    /// anywhere) never grows a glyph. ONE derivation, three faces: the
    /// screen sidebar's agent rows, the hosts tree's host rows, and any
    /// future surface that asks "does this host hold a question".
    pub(crate) fn pane_aggregate(&self, agent_id: &str, aimed_id: &str) -> Option<AgentState> {
        let own = self.own_session.as_deref().unwrap_or_default();
        let own_prefix = if own.is_empty() {
            String::new()
        } else {
            format!("{own}:")
        };
        let panes = if agent_id == aimed_id {
            Some(&self.panes)
        } else {
            self.fleet.cached_panes().get(agent_id)
        }?;
        let states: Vec<Option<AgentState>> = panes
            .iter()
            .filter(|p| own_prefix.is_empty() || !p.target.starts_with(&own_prefix))
            .map(|p| {
                if p.dead {
                    Some(AgentState::Dead)
                } else {
                    self.pane_state(agent_id, &p.target)
                }
            })
            .collect();
        AgentState::aggregate(&states)
    }
    /// Record a freshly read screen for a pane and re-detect its state.
    /// The agent argument is the host's ID (the activity map's key). Waves
    /// 787/789: the transition INTO waiting announces itself quiet, the
    /// transition INTO dead announces LOUD — see `announce_pane_state`.
    pub(super) fn note_pane_text(
        &mut self,
        agent: &str,
        target: &str,
        command: &str,
        text: &str,
        dead: bool,
    ) {
        let key = pane_key(agent, target);
        let prev = self.pane_activity.get(&key).map(|a| a.state);
        let changed = self
            .pane_activity
            .get(&key)
            .is_some_and(|a| a.last_text != text);
        let state = agent_state::detect_active(text, command, dead, changed);
        self.pane_activity.insert(
            key,
            PaneActivity {
                state,
                last_text: text.to_string(),
            },
        );
        self.announce_pane_state(agent, target, prev, state);
    }

    /// The single announcer behind the pane states (waves 787/789): the
    /// transition into waiting speaks QUIET (a question is worth knowing,
    /// not alarming — the loud red stays NEEDS YOU); the transition into
    /// dead speaks LOUD (a workflow waiting on a dead pane would
    /// otherwise stall silently for hours). Both state writers feed it —
    /// the peek's `note_pane_text` AND the pane-list's dead pins in
    /// `prune_pane_activity` — so a death reported by the list first is
    /// never missed: the old silent pin set `prev` to Dead and swallowed
    /// the peek's announce forever. The agent argument is the host's ID;
    /// the words carry the roster's NAME for it ([Self::display_name]).
    pub(super) fn announce_pane_state(
        &mut self,
        agent: &str,
        target: &str,
        prev: Option<AgentState>,
        state: AgentState,
    ) {
        let watching = self.view == View::Screen
            && self.agent_id() == agent
            && self.pane().is_some_and(|p| p.target == target);
        let Some(spoke) = agent_state::announce_transition(prev, state, watching) else {
            return;
        };
        // The 975 grammar, arc edition (982): the bell says come back, the
        // words say what to press. The waiting announce has a dedicated
        // hand — ctrl+n, the 791 last mile, one press from any view; a
        // death's hand is a fresh pane ([1] then ctrl+p — the strip's own
        // "start one" verb; the pane on screen is gone, and a workflow
        // waiting on it speaks its own stalled chain later). One sentence,
        // both mouths — the toast and the pulse ride the same string (the
        // 978 share).
        let (mark, word, loud, hand) = match spoke {
            AgentState::Waiting => ("◐", "waits for you", false, "ctrl+n goes there"),
            _ => ("✝", "died", true, "[1] then ctrl+p starts a fresh pane"),
        };
        let host = self.display_name(agent);
        // The sentence (both mouths share it — the 978 share); the glyph is
        // the toast's mark, the pulse payload stays plain words (the shape
        // it always had).
        let words = format!("{target} ({host}) {word} — {hand}");
        toast(self, format!("{mark} {words}"), loud);
        emit_terminal_notification(
            self.notify_mode,
            self.term_caps,
            &format!("drover: {words}"),
        );
    }
    /// 1 Hz peek at every pane of the selected agent (not just the visible
    /// one), so `● working / ◐ waiting / ✓ idle` is honest across the strip
    /// and the tree. Same wired `PaneRead` as the screen view — but since
    /// wave 748 the reads ENQUEUE (one per pane, at most
    /// [`Self::PEEK_PER_TICK`] per pass, round-robin from `ticks`) and the
    /// `drover-reads` worker parks on the reply bounds off the console
    /// thread: even a silent host costs the loop only the enqueue
    /// (it used to sweep every pane serially at the full 30 s bound each:
    /// minutes of frozen UI, wave 21).
    const PEEK_PER_TICK: usize = 2;

    /// The pane-LIST poll cadence in ticks (250 ms each): ~10 s. The strip's
    /// list ages with reality even when nothing happens in the console
    /// (BACKLOG #20: a pane killed outside dropped only on an agent switch).
    pub(super) const PANE_LIST_TICKS: u32 = 40;

    pub(super) fn peek_panes(&mut self) {
        let id = self.agent_id();
        if id.is_empty() {
            return;
        }
        // In screen view the visible pane is read separately (with scrollback).
        let skip = if self.view == View::Screen {
            self.pane().map(|p| p.target.clone())
        } else {
            None
        };
        let panes: Vec<_> = self.panes.iter().filter(|p| !p.dead).cloned().collect();
        let n = panes.len();
        if n == 0 {
            return;
        }
        // Round-robin base: every pass peeks the next slice of the strip, so
        // all panes stay fresh (within ceil(n/PEEK_PER_TICK) ticks) without
        // a per-pass sweep — and without extra Ui state to reset.
        let start = (self.ticks as usize) % n;
        let mut peeked = 0;
        for i in 0..n {
            if peeked >= Self::PEEK_PER_TICK {
                break;
            }
            let p = &panes[(start + i) % n];
            if skip.as_deref() == Some(p.target.as_str()) {
                continue;
            }
            self.read_detached(
                &id,
                drover_core::remote_agents_shared::Command::PaneRead {
                    target: p.target.clone(),
                    history: 0,
                },
                ReadKind::Peek {
                    target: p.target.clone(),
                },
            );
            peeked += 1;
        }
    }

    /// The foreign agents worth polling (wave 876): roster order, the
    /// aimed agent excluded (BY ID — the wave-912 address truth: a same-
    /// named twin stays in the walk), send-only peers excluded (they run
    /// nothing — the send-only door would refuse every call). `aimed` is
    /// the aimed agent's ID. Pure — pins feed it.
    pub(crate) fn fleet_roster<'a>(
        roster: &'a [drover_core::remote_agents_shared::AgentInfo],
        aimed: &str,
    ) -> Vec<&'a drover_core::remote_agents_shared::AgentInfo> {
        roster
            .iter()
            .filter(|a| a.id != aimed && a.accepts_commands)
            .collect()
    }

    /// The foreign panes worth peeking (wave 876): roster order, then each
    /// agent's cached list order — dead panes skipped (nothing asks there
    /// any more; death stays the aimed agent's list duty), and the
    /// console's OWN session's panes skipped (the wave-31 rule: the
    /// console's own pty is never a pane to drive — a peer that shares
    /// this tmux socket still lists it, and peeking the console's own
    /// screen feeds the state machine its own TUI). The cache and the
    /// returned pairs speak IDS (the wave-912 keyspace): a twin's cached
    /// list is its own. Pure — pins feed it.
    pub(crate) fn fleet_peek_targets(
        &self,
        roster: &[drover_core::remote_agents_shared::AgentInfo],
        aimed: &str,
    ) -> Vec<(String, String)> {
        let own = self
            .own_session
            .as_ref()
            .map(|s| format!("{s}:"))
            .unwrap_or_default();
        let mut out = Vec::new();
        for a in Ui::fleet_roster(roster, aimed) {
            if let Some(ps) = self.fleet.panes.get(&a.id) {
                out.extend(
                    ps.iter()
                        .filter(|p| !p.dead)
                        .filter(|p| own.is_empty() || !p.target.starts_with(&own))
                        .map(|p| (a.id.clone(), p.target.clone())),
                );
            }
        }
        out
    }

    /// The slow foreign LIST poll (wave 876): one foreign agent's pane
    /// list per [`Ui::PANE_LIST_TICKS`] ticks — the cache the foreign
    /// peek walks. Agents that left the roster drop from the cache in the
    /// same breath (their panes are nobody's business any more). The poll
    /// and the cache speak IDS: the list lands for the host the id names,
    /// never for whichever twin the name hits first.
    pub(crate) fn poll_fleet(&mut self, roster: &[drover_core::remote_agents_shared::AgentInfo]) {
        let aimed = self.agent_id();
        // A BLANK roster (the reconnect blink between publishes) is not a
        // departure: pruning against it would wipe the whole cache and
        // blind the foreign walk until the lists re-land (wave 877).
        if roster.is_empty() {
            return;
        }
        self.fleet
            .panes
            .retain(|id, _| roster.iter().any(|a| &a.id == id));
        let others = Ui::fleet_roster(roster, &aimed);
        if others.is_empty() {
            return;
        }
        self.fleet.poll_cursor %= others.len();
        let id = others[self.fleet.poll_cursor].id.clone();
        self.fleet.poll_cursor = (self.fleet.poll_cursor + 1) % others.len();
        self.read_detached(
            &id,
            drover_core::remote_agents_shared::Command::PaneList,
            ReadKind::FleetList,
        );
    }

    /// The foreign peek (wave 876): ONE state read per tick, round-robin
    /// over every cached foreign pane — a question on any agent is heard,
    /// not only on the aimed one. The aimed agent's own peeks keep their
    /// cadence; a big fleet costs one cheap read per idle tick, not a
    /// sweep. Targets carry IDS (the wave-912 keyspace): the read goes to
    /// the host the cache named.
    pub(crate) fn peek_fleet(&mut self, roster: &[drover_core::remote_agents_shared::AgentInfo]) {
        let aimed = self.agent_id();
        let targets = self.fleet_peek_targets(roster, &aimed);
        if targets.is_empty() {
            return;
        }
        self.fleet.peek_cursor %= targets.len();
        let (id, target) = targets[self.fleet.peek_cursor].clone();
        self.fleet.peek_cursor = (self.fleet.peek_cursor + 1) % targets.len();
        self.read_detached(
            &id,
            drover_core::remote_agents_shared::Command::PaneRead {
                target: target.clone(),
                history: 0,
            },
            ReadKind::FleetPeek { target },
        );
    }

    /// The first question held OUTSIDE the aimed agent (wave 876): roster
    /// order, then each agent's cached list order — the same walk the
    /// foreign peek rides. `None` = nobody waits anywhere the console can
    /// see. The pair carries the waiting host's ID (the wave-912 keyspace)
    /// — the jump lands on THAT host, not on the first name-twin.
    pub(crate) fn first_fleet_waiting(
        &self,
        roster: &[drover_core::remote_agents_shared::AgentInfo],
        aimed: &str,
    ) -> Option<(String, String)> {
        for (id, target) in self.fleet_peek_targets(roster, aimed) {
            if self.pane_state(&id, &target) == Some(AgentState::Waiting) {
                return Some((id, target));
            }
        }
        None
    }

    /// A host that accepts no commands never answers a wire call, so waiting
    /// would freeze the console for the reply bound. Fail fast instead:
    /// selecting such a host is a no-op, not a hang. Found live: clicking
    /// drover in the sidebar deadlocked the UI for a minute.
    /// The address is the resolver's truth (`peer::resolve_target`, the
    /// wave-909 rule): a UNIQUE send-only name (or an exact id) refuses
    /// before the wire; an AMBIGUOUS name is not a proven send-only (one
    /// of the twins may run) — the wire judges and its words come back;
    /// an unknown name rides — the relay names the miss.
    pub(crate) fn send_only_check(&self, agent: &str) -> Result<()> {
        let agents = self.agents();
        if let Ok(target) = drover_core::peer::resolve_target(&agents, agent) {
            if let Some(a) = agents.iter().find(|a| a.id == target) {
                if !a.accepts_commands {
                    return Err(anyhow!("{} is send-only (it runs nothing)", a.name));
                }
            }
        }
        Ok(())
    }

    /// The resume door's roster truth (wave 1010): a dialog resumes only
    /// on a host whose agent runs AUTONOMOUS (`SessionResume` → an
    /// autonomous task). The peer's own index marks sessions resumable
    /// by PROVIDER support, and its wire refuses later — found live: the
    /// form opened, the prompt was typed, and the answer came back
    /// "autonomous mode is not enabled on this host". The roster
    /// self-reports the flag (the card's caps line shows it) — the
    /// Appendix law: capabilities come from the roster, not assumptions.
    /// The send-only check rides first (a host that accepts no commands
    /// resumes nothing either); an unknown name rides — the wire stays
    /// the judge past this gate, its words come back with the drain.
    pub(crate) fn resume_check(&self, agent: &str) -> Result<()> {
        self.send_only_check(agent)?;
        let agents = self.agents();
        if let Ok(target) = drover_core::peer::resolve_target(&agents, agent) {
            if let Some(a) = agents.iter().find(|a| a.id == target) {
                if !a.autonomous {
                    return Err(anyhow!("resume needs autonomous mode — off on {}", a.name));
                }
            }
        }
        Ok(())
    }
}
