//! Selection that survives roster churn (0.12 slice 3): keyed by name,
//! re-seated every tick — the roster-drop and re-aim family (waves 746/915).

use super::*;

impl Ui {
    /// Select an agent by index: rebinds panes/screen, always back to live.
    pub(crate) fn select_agent(&mut self, idx: usize) {
        // The jump-back record (ctrl+o): a move that changes the HOST
        // snapshots where the console stands before the switch overwrites
        // it. A re-pick of the same host (a verb that cannot move, a
        // re-click) moves nothing — the record must not flip onto the
        // standing place. An empty sel_id (boot, or the roster just lost
        // the watched host) snaps to nothing and the old record survives.
        let moving = self.agents().get(idx).map(|a| a.id.as_str()) != Some(self.sel_id.as_str());
        if moving {
            self.snap_prev_aim();
        }
        // The LEAVING host keeps its pane aim (the 784/1324 family, pane
        // edition): an agent round-trip restores the pane the operator
        // aimed, instead of landing on index 0 — a stranger nobody
        // called. Recorded under the id BEFORE it is reassigned; the pin
        // itself still dies below (it belonged to this host's list).
        let leaving_id = self.sel_id.clone();
        if let Some(t) = self.pane_sel.take() {
            if !leaving_id.is_empty() {
                self.last_pane_sel.insert(leaving_id, t);
            }
        }
        // Direct mode is bound to the pane you aimed at: flush what was typed
        // into it, then leave the mode before the target changes.
        self.flush_direct();
        self.direct = false;
        self.agent_idx = idx;
        self.record_sel(idx);
        self.copy = None; // copy mode pins a snapshot; a new pane isn't it
        self.mouse_sel = None; // a drag belongs to the pane it was drawn on
        self.mouse_gest = Default::default();
        self.link_hover = None; // a link belongs to the pane it was read on
        self.scroll = 0;
        self.history = 0;
        self.pane_idx = 0;
        self.pane_sel = None; // the pin belonged to the previous host's list
                              // A pending start belongs to the agent it was asked on.
        self.pending_pane = None;
        // A cross-agent jump belongs to the move it announced: a manual
        // switch outranks it (wave 876).
        self.fleet.pending_jump = None;
        self.switch_refresh();
    }

    /// The authoritative switch's refresh, OFF the console thread (wave
    /// 748, the wave-747 tail): the press CLEARS at once — another agent's
    /// panes or screen must never sit under the new header even for the
    /// reply bound (the "alien screen under a new header" class) — and the
    /// fresh pane list lands from the read worker. A send-only host (or an
    /// empty name): the clear IS the whole answer, no job. A host that
    /// stopped answering: the strip/screen stay honestly empty until the
    /// next tick poll — the old code parked the keypress 2×2 s to learn
    /// the same thing.
    pub(crate) fn switch_refresh(&mut self) {
        let id = self.agent_id();
        self.panes.clear();
        self.screen.clear();
        self.strip_host = Some(id.clone());
        if id.is_empty() || self.send_only_check(&id).is_err() {
            return;
        }
        self.read_detached(
            &id,
            drover_core::remote_agents_shared::Command::PaneList,
            ReadKind::List,
        );
    }

    /// Aim the BOARD cursor at a row, recording WHICH workflow it points
    /// at: rows re-sort on every publish (state sections move), so a bare
    /// index slides onto a different workflow while the operator is aiming
    /// — `y` would approve a stranger. Every wf_idx writer goes through
    /// here; the tick re-aims by the recorded id ([Self::retarget_workflow]).
    pub(crate) fn record_wf_sel(&mut self, board: &Board, idx: usize) {
        self.wf_idx = idx;
        self.wf_sel_id = crate::workflows::wf_rows(board, self)
            .get(idx)
            .map(|(w, _)| w.id.clone())
            .unwrap_or_default();
    }

    /// The KEYBOARD landing on the board (Tab into the `[2]` view, the
    /// digit `2`)
    /// aims the highlighted row as a real selection: the ▸ the operator
    /// reads IS the aim, and rows re-sort on every publish — a workflow
    /// arming above the cursor between the landing and the first movement
    /// slid the bare index onto a stranger (the record_wf_sel law's own
    /// words: `y` would approve it). The journal's ⏎-door (879), the
    /// needs-you overflow door and every board click already record; the
    /// two keyboard landings join them. Empty board: nothing to pin —
    /// record_wf_sel stores the empty identity and retarget's bail stands.
    pub(crate) fn land_workflows(&mut self, board: &Board) {
        let n = crate::workflows::wf_rows(board, self).len();
        self.record_wf_sel(board, self.wf_idx.min(n.saturating_sub(1)));
    }

    /// The board re-aim (the tick, right after [`Self::retarget_agent`]):
    /// the cursor follows ITS workflow through a re-sort. The mapping runs
    /// through the SAME rows the cursors speak (wf_rows — the wave-780
    /// currency); a filter that hides the watched row leaves the narrowed
    /// list alone (the identity stays recorded for when the filter
    /// clears); a workflow gone from the board leaves the cursor clamped
    /// in range and unpins. Silent by design — rows shifting is ambient,
    /// not an event.
    pub(crate) fn retarget_workflow(&mut self, board: &Board) {
        if self.wf_sel_id.is_empty() {
            return;
        }
        let rows = crate::workflows::wf_rows(board, self);
        if let Some(i) = rows.iter().position(|(w, _)| w.id == self.wf_sel_id) {
            self.wf_idx = i;
            return;
        }
        if self.wf_filter.is_off() {
            self.wf_sel_id.clear();
            let n = rows.len();
            self.wf_idx = self.wf_idx.min(n.saturating_sub(1));
        }
    }

    /// The VIEW landing's refresh (\[1] re-entered from the lists, same
    /// cursor): if the strip still describes the selected agent, nothing
    /// is stale enough to clear — the frame on display is this agent's
    /// own, real data — so no flash; a fresh list and a fresh screen ride
    /// the read worker and replace it in place. If the strip belongs to
    /// ANOTHER agent (the hosts-view wheel moved the cursor without a
    /// refresh), this IS a switch: clear at press — another agent's panes
    /// must never sit under the new header even for the reply bound.
    pub(crate) fn landing_refresh(&mut self) {
        let id = self.agent_id();
        if id.is_empty() {
            return;
        }
        if self.strip_host.as_deref() != Some(id.as_str()) {
            // Alien strip: the wheel moved the selection under it. Clear,
            // take ownership, and let the list land from the worker. The
            // leaving host keeps its pane aim (the 784/1324 family) —
            // recorded under the strip's own owner before the drop.
            if let Some(old) = self.strip_host.clone() {
                if let Some(t) = self.pane_sel.take() {
                    self.last_pane_sel.insert(old, t);
                }
            }
            self.panes.clear();
            self.screen.clear();
            self.pane_idx = 0;
            self.pane_sel = None; // the pin belonged to the other host's list
            self.strip_host = Some(id.clone());
        }
        if self.send_only_check(&id).is_err() {
            return;
        }
        self.read_detached(
            &id,
            drover_core::remote_agents_shared::Command::PaneList,
            ReadKind::List,
        );
        if let Some(p) = self.pane() {
            let want = if self.scroll > 0 {
                self.scrolled_history()
            } else {
                0
            };
            self.read_detached(
                &id,
                drover_core::remote_agents_shared::Command::PaneRead {
                    target: p.target.clone(),
                    history: want,
                },
                ReadKind::Screen {
                    target: p.target.clone(),
                    history: want,
                },
            );
        }
    }

    /// Aim at an agent WITHOUT the event-driven refresh: the send-only
    /// branch clears the strip itself (no panes will ever come), and the
    /// hosts-view wheel just moves the cursor. The name rides along — the
    /// roster re-aim ([Self::retarget_agent]) is keyed on it, so a roster
    /// change under a cursor-moved selection still lands on the same host.
    pub(crate) fn point_agent(&mut self, idx: usize) {
        self.agent_idx = idx;
        self.record_sel(idx);
        self.link_hover = None; // the pointed surface is not the read one
    }

    /// Record WHAT the selection points at: the id (the re-aim's address,
    /// [Self::retarget_agent]) and the name (words only — the gone-toast
    /// needs it after the roster lost the host). Every selection writer
    /// goes through here.
    pub(super) fn record_sel(&mut self, idx: usize) {
        match self.agents().get(idx) {
            Some(a) => {
                self.sel_id = a.id.clone();
                self.sel_name = a.name.clone();
            }
            None => {
                self.sel_id.clear();
                self.sel_name.clear();
            }
        }
    }

    /// Snapshot the CURRENT place into the jump-back record (ctrl+o): the
    /// id is the address, the name rides for the refusal's words, the aimed
    /// pane's target rides for the pane-level flip. An empty id (boot, or
    /// the roster just lost the watched host) is no place — the snap is
    /// skipped and the old record survives.
    pub(super) fn snap_prev_aim(&mut self) {
        let id = self.sel_id.clone();
        let name = self.sel_name.clone();
        let pane = self.panes.get(self.pane_idx).map(|p| p.target.clone());
        if let Some(prev) = crate::jump_back::PrevAim::snap(&id, &name, pane.as_deref()) {
            self.prev_aim = Some(prev);
        }
    }

    /// Re-aim the tree cursor by ITS row (wave 784, the pane-merge and
    /// tick reshape): the tree's rows rebuild from the roster, the pane
    /// list and the folds — the index follows the identity or keeps its
    /// clamped place ([retarget_tree_idx]).
    pub(crate) fn retarget_tree(&mut self, board: &Board) {
        let rows = hosts_tree(board, self);
        let key = self.tree_sel.clone();
        let (idx, sel) = retarget_tree_idx(&rows, board, self.tree_idx, key.as_deref());
        self.tree_idx = idx;
        self.tree_sel = sel;
    }

    /// Re-aim the agent selection by ITS ID after the roster moved under
    /// it (wave 745 live find; the id is the wave-912 address truth). The
    /// roster is the engine's — sorted in publish, managed hosts first —
    /// so a peer leaving or a host joining shifts rows while `agent_idx`
    /// keeps pointing at the PLACE: the local strip and its screen hung
    /// under the drover header, and ctrl+k built "kill on drover" out of
    /// local's panes (the "alien screen under a new header" class, 729's
    /// sibling). Same agent at a new index: move the index only — the
    /// panes and the screen stay truthful. The match is by ID, not by
    /// name: two hosts may share a name (two consoles grow two companions
    /// named `local`), and a name-match would silently re-aim onto the
    /// FIRST twin — the exact non-address the wire's resolver refuses
    /// (wave 909). The agent gone from the roster: the explicit-switch
    /// semantics ([Self::select_agent] resets panes/screen/copy), plus a
    /// toast naming the departed (the name rides in [Self::sel_name] —
    /// the roster can no longer resolve it) — feedback is never invisible
    /// (wave 134). And even when the agent is where it was, the TREE rows
    /// may have reshaped under the cursor (its panes polled, a sibling
    /// host's subtree recounted) — the tree re-aim runs either way (wave
    /// 784: the early return used to skip it).
    pub(crate) fn retarget_agent(&mut self, board: &Board) {
        // The roster's arrival marks the console: from here on an empty
        // roster is a REAL loss, not the boot's quiet (the 745 speak).
        if !board.agents.is_empty() {
            self.roster_seen = true;
        }
        let id_at = board.agents.get(self.agent_idx).map(|a| a.id.as_str());
        if id_at == Some(self.sel_id.as_str()) {
            self.retarget_tree(board);
            return;
        }
        if let Some(i) = board.agents.iter().position(|a| a.id == self.sel_id) {
            self.agent_idx = i;
            // The tree cursor is a ROW index and the rows moved with the
            // roster — re-seat it on the same host (the hosts.rs reseat
            // rule: the card and the verbs must name what the cursor is on).
            self.retarget_tree(board);
            return;
        }
        // An empty roster BEFORE the first publish proves nothing gone —
        // the boot, where a restored place (wave 1153) holds an id the
        // roster has not delivered yet. Hold the selection; the publish
        // seats it. A NAMED-and-seen selection on an empty roster is the
        // live loss (every peer left): the gone-branch below speaks, as
        // it always has.
        if board.agents.is_empty() && !self.roster_seen {
            return;
        }
        // The watched host is no longer in the roster.
        let gone = std::mem::take(&mut self.sel_name);
        self.sel_id.clear();
        self.select_agent(0);
        if !gone.is_empty() {
            toast(
                self,
                format!("{gone} left the roster — screen reset"),
                false,
            );
        }
    }

    /// Select a pane of the current agent: new screen, back to live.
    pub(crate) fn select_pane(&mut self, idx: usize) {
        // The jump-back record (ctrl+o), pane edition: a move that changes
        // the PANE snapshots the place (the same-agent flip lives on this
        // record). The async landing of a pending jump must NOT re-record —
        // it is the completion of a move already recorded at the operator's
        // press — so the landing calls [Self::select_pane_landed] directly.
        let moving = self.panes.get(idx).map(|p| p.target.clone()) != self.pane().map(|p| p.target);
        if moving {
            self.snap_prev_aim();
        }
        self.select_pane_landed(idx);
    }

    /// The pane re-aim WITHOUT the jump-back record: the async landing of a
    /// pending jump ([`Ui::drain_panes`]) runs this — the record was taken
    /// when the operator pressed the jump; the strip's arrival is that same
    /// move finishing, and recording here would flip the record onto the
    /// destination (the way home would be lost).
    pub(crate) fn select_pane_landed(&mut self, idx: usize) {
        // Direct mode is bound to the pane you aimed at: flush what was
        // typed into it, then leave the mode before the target changes.
        self.flush_direct();
        self.direct = false;
        self.pane_idx = idx;
        self.pane_sel = self.panes.get(idx).map(|p| p.target.clone());
        self.remember_pane_sel();
        self.copy = None; // copy mode pins a snapshot; a new pane isn't it
        self.mouse_sel = None; // a drag belongs to the pane it was drawn on
        self.mouse_gest = Default::default();
        self.link_hover = None; // a link belongs to the pane it was read on
        self.scroll = 0;
        self.history = 0;
        // Another pane's text must not sit under this pane's header even
        // for the reply bound: clear at press, the fresh screen lands from
        // the read worker (wave 748; the old inline read parked the key
        // 2 s on a silent host).
        self.screen.clear();
        let name = self.agent_name();
        if let Some(p) = self.pane() {
            self.read_detached(
                &name,
                drover_core::remote_agents_shared::Command::PaneRead {
                    target: p.target.clone(),
                    history: 0,
                },
                ReadKind::Screen {
                    target: p.target.clone(),
                    history: 0,
                },
            );
        }
    }
}
