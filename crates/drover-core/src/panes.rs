//! The pane poller (the fleet tree's dots).
//!
//! The roster says a host EXISTS; the tree must say what it is DOING. The
//! console's pane strip detects with `agent_state::detect_active` on the
//! visible screen (`PaneRead`, history 0); every front runs the SAME
//! detector over the SAME wire path — the `UiRequest` channel only, never
//! a private socket — with the console's bounds (2 s per call): a silent
//! host costs its bound, never the front. Send-only hosts are never
//! polled (they run nothing — the peer model's honest flag).
//!
//! Cadence (the console's freeze lessons, waves 22/23): a 1 s tick, one
//! `PaneList` per host every ~5 s (staggered across hosts), and a
//! round-robin peek of at most 2 panes per tick — a fleet with many panes
//! converges in a couple of seconds instead of serializing into stalls.
//!
//! (Moved from the axum front in the Tauri turn: one detector, one
//! policy, every front — the console may adopt it later.)

use crate::{
    agent_state::{self, AgentState},
    board::SharedBoard,
    remote_agents_shared::{Command, CommandResult, PaneInfo},
    signals::StopFlag,
    UiRequest,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc::Sender;

/// One wire-call bound, same as the console's `cmd_bg`.
const CMD_TIMEOUT: Duration = Duration::from_secs(2);
/// Ticks between `PaneList` refreshes of one host.
const LIST_EVERY: u64 = 5;
/// Panes peeked per tick (round-robin across the whole fleet).
const PEAKS_PER_TICK: usize = 2;

/// One pane for the tree: tmux facts + the detected dot.
#[derive(Debug, Clone, PartialEq)]
pub struct CachedPane {
    pub target: String,
    pub window: String,
    pub command: String,
    /// `None` = not peeked yet (alive per tmux, screen unseen — honest
    /// absence, never a fabricated dot).
    pub state: Option<AgentState>,
    /// Last screen text seen — the `changed` input of `detect_active`.
    pub(crate) last_text: Option<String>,
    /// The tick of the last observed screen change — the activity-hold
    /// clock (`None` = never changed while watched).
    pub(crate) last_change: Option<u64>,
}

impl CachedPane {
    fn from_info(p: &PaneInfo) -> Self {
        CachedPane {
            target: p.target.clone(),
            window: p.window.clone(),
            command: p.command.clone(),
            // tmux already knows death — no peek needed for ✝.
            state: p.dead.then_some(AgentState::Dead),
            last_text: None,
            last_change: None,
        }
    }
}

/// How many ticks a detected activity holds the dot at ● after the last
/// observed screen change. Output that lands every 2 s peeked every 1 s
/// would otherwise flap ●/✓ per sample — the detector reads activity
/// per-sample, the tree shows it held (wave 658).
pub const ACTIVITY_HOLD_TICKS: u64 = 5;

/// The display state: the detector's verdict with an activity hold. Pure,
/// tested. Waiting and Dead are always shown as detected; a Working
/// verdict refreshes the hold; an Idle verdict decays out of a hold.
pub fn display_state(
    prev: Option<AgentState>,
    detected: AgentState,
    ticks_since_change: Option<u64>,
) -> AgentState {
    match detected {
        AgentState::Working => AgentState::Working,
        AgentState::Waiting | AgentState::Dead => detected,
        AgentState::Idle => {
            let holding = prev == Some(AgentState::Working)
                && ticks_since_change.is_some_and(|t| t <= ACTIVITY_HOLD_TICKS);
            if holding {
                AgentState::Working
            } else {
                AgentState::Idle
            }
        }
    }
}

/// agent id → that host's panes, in `PaneList` order.
#[derive(Default, Clone)]
pub struct PaneCache {
    inner: Arc<Mutex<HashMap<String, Vec<CachedPane>>>>,
}

impl PaneCache {
    pub fn panes_of(&self, agent: &str) -> Vec<CachedPane> {
        self.inner
            .lock()
            .map(|m| m.get(agent).cloned().unwrap_or_default())
            .unwrap_or_default()
    }

    /// Every cached pane's `(target, last screen text)` across hosts,
    /// sorted — the terminal pipeline's input (0.3): `None` = alive, the
    /// round-robin peek has not come around yet.
    pub fn screens(&self) -> Vec<(String, Option<String>)> {
        self.inner
            .lock()
            .map(|m| {
                let mut v: Vec<(String, Option<String>)> = m
                    .values()
                    .flatten()
                    .map(|p| (p.target.clone(), p.last_text.clone()))
                    .collect();
                v.sort();
                v
            })
            .unwrap_or_default()
    }

    pub(crate) fn set(&self, agent: &str, panes: Vec<CachedPane>) {
        if let Ok(mut m) = self.inner.lock() {
            m.insert(agent.to_string(), panes);
        }
    }

    pub(crate) fn update_state(
        &self,
        agent: &str,
        target: &str,
        detected: AgentState,
        text: &str,
        changed: bool,
        tick_no: u64,
    ) {
        if let Ok(mut m) = self.inner.lock() {
            if let Some(panes) = m.get_mut(agent) {
                if let Some(p) = panes.iter_mut().find(|p| p.target == target) {
                    let ticks_since_change = if changed {
                        Some(0)
                    } else {
                        p.last_change.map(|c| tick_no.saturating_sub(c))
                    };
                    let shown = display_state(p.state, detected, ticks_since_change);
                    if changed {
                        p.last_change = Some(tick_no);
                    }
                    p.state = Some(shown);
                    p.last_text = Some(text.to_string());
                }
            }
        }
    }

    /// A host left the roster (or lost accepts_commands): its panes leave
    /// the tree — stale dots are lies.
    fn retain_hosts(&self, live: &[String]) {
        if let Ok(mut m) = self.inner.lock() {
            m.retain(|id, _| live.iter().any(|l| l == id));
        }
    }
}

/// A host that may be polled: `accepts_commands` is the peer model's
/// contract — a send-only peer runs nothing, and asking it would hang the
/// queue against a 60-s timeout (the historic freeze class).
pub fn pollable(accepts_commands: bool) -> bool {
    accepts_commands
}

/// Apply a fresh `PaneList`: survivors keep their screen history, new
/// panes arrive unseen (`state: None`), gone panes drop. Pure, tested.
pub fn refresh(existing: Vec<CachedPane>, fresh: &[PaneInfo]) -> Vec<CachedPane> {
    fresh
        .iter()
        .map(|p| match existing.iter().find(|c| c.target == p.target) {
            Some(c) => CachedPane {
                target: p.target.clone(),
                window: p.window.clone(),
                command: p.command.clone(),
                state: if p.dead {
                    Some(AgentState::Dead)
                } else {
                    c.state
                },
                last_text: c.last_text.clone(),
                last_change: c.last_change,
            },
            None => CachedPane::from_info(p),
        })
        .collect()
}

/// The next round-robin peek batch over every polled pane, flat across
/// hosts. Returns the batch and the cursor to carry into the next tick.
/// Pure, tested.
pub fn peek_slice(
    hosts: &[(String, Vec<CachedPane>)],
    cursor: usize,
    n: usize,
) -> (Vec<(String, CachedPane)>, usize) {
    let all: Vec<(String, CachedPane)> = hosts
        .iter()
        .flat_map(|(id, panes)| {
            panes
                .iter()
                .filter(|p| p.state.map(|s| s != AgentState::Dead).unwrap_or(true))
                .map(|p| (id.clone(), p.clone()))
        })
        .collect();
    if all.is_empty() {
        return (Vec::new(), 0);
    }
    let cursor = cursor % all.len();
    let take = n.min(all.len());
    let mut batch = Vec::with_capacity(take);
    for i in 0..take {
        batch.push(all[(cursor + i) % all.len()].clone());
    }
    (batch, (cursor + take) % all.len())
}

/// The wire word for a dot — the same labels the console's tests pin.
#[must_use]
pub fn state_str(state: AgentState) -> &'static str {
    state.label()
}

/// One poll tick: refresh lists (staggered), peek a round-robin slice,
/// prune hosts that left the roster. Errors are quiet — the next tick
/// retries; a missing dot is the honest report for a host in trouble.
async fn tick(
    board: &SharedBoard,
    req: &Sender<UiRequest>,
    cache: &PaneCache,
    tick_no: u64,
    cursor: &mut usize,
) {
    let roster: Vec<(String, String, bool)> = {
        let b = board.read().await;
        b.agents
            .iter()
            .filter(|a| pollable(a.accepts_commands))
            .map(|a| (a.id.clone(), a.name.clone(), a.accepts_commands))
            .collect()
    };
    cache.retain_hosts(
        &roster
            .iter()
            .map(|(id, _, _)| id.clone())
            .collect::<Vec<_>>(),
    );

    // PaneList: host i refreshes on tick ≡ i (mod 5) — the work spreads
    // across ticks instead of bursting.
    for (i, (id, name, _)) in roster.iter().enumerate() {
        if tick_no % LIST_EVERY != i as u64 % LIST_EVERY {
            continue;
        }
        match crate::models::run_bounded_async(req, name, Command::PaneList, CMD_TIMEOUT).await {
            Ok(CommandResult::PaneList { panes: list }) => {
                let existing = cache.panes_of(id);
                cache.set(id, refresh(existing, &list));
            }
            Err(e) if pane_list_says_no_server(&e.to_string()) => {
                // The socket has no server: ZERO panes, definitively —
                // drop the rows (the terminal's stale screens with them;
                // a dead pane's last screen is a lie). A transport error
                // keeps the last truth; this one is an ANSWER.
                let existing = cache.panes_of(id);
                cache.set(id, refresh(existing, &[]));
            }
            Err(e) => tracing::warn!(agent = %name, error = %e, "pane poll: PaneList failed"),
            Ok(_) => tracing::warn!(agent = %name, "pane poll: PaneList reply mismatch"),
        }
    }

    // Peeks: ≤ 2 per tick, round-robin over every live pane fleet-wide.
    let hosts: Vec<(String, Vec<CachedPane>)> = roster
        .iter()
        .map(|(id, _, _)| (id.clone(), cache.panes_of(id)))
        .collect();
    let (batch, next) = peek_slice(&hosts, *cursor, PEAKS_PER_TICK);
    *cursor = next;
    for (id, pane) in batch {
        if let Ok(CommandResult::PaneText { text }) = crate::models::run_bounded_async(
            req,
            &cache_name(&roster, &id),
            Command::PaneRead {
                target: pane.target.clone(),
                history: 0,
            },
            CMD_TIMEOUT,
        )
        .await
        {
            let changed = pane.last_text.as_deref() != Some(text.as_str());
            let detected = agent_state::detect_active(&text, &pane.command, false, changed);
            cache.update_state(&id, &pane.target, detected, &text, changed, tick_no);
        }
    }
}

/// tmux's definitive "no panes here": the socket has no server at all.
/// Distinct from transport trouble — unreachable must KEEP the last
/// truth (a flaky link must not wipe the tree); an absent server is an
/// ANSWER: zero panes, honestly.
fn pane_list_says_no_server(err: &str) -> bool {
    // tmux's two honest "nothing listens there" wordings. The second is
    // the live wire's own line (wave 757): a fresh companion's
    // TMUX_TMPDIR has no socket dir until its first server boots —
    // connect() answers ENOENT, which is the same definitive answer.
    // The `tmux list-panes:` prefix is the marker that the words are
    // tmux's, not a transport's (a link's connect error also says
    // "error connecting" — that one keeps the last truth).
    err.contains("no server running")
        || (err.contains("tmux list-panes: error connecting to")
            && err.contains("(No such file or directory)"))
}

/// agent NAME for the wire (requests address peers by name).
fn cache_name(roster: &[(String, String, bool)], id: &str) -> String {
    roster
        .iter()
        .find(|(rid, _, _)| rid == id)
        .map(|(_, name, _)| name.clone())
        .unwrap_or_default()
}

/// The poll loop — spawned by the front that needs the dots, exits when
/// the stop flag flips (the wave-656 contract: nothing outlives drover).
pub async fn poll(board: SharedBoard, req: Sender<UiRequest>, cache: PaneCache, stop: StopFlag) {
    let mut tick_no: u64 = 0;
    let mut cursor: usize = 0;
    while !stop.requested() {
        tick(&board, &req, &cache, tick_no, &mut cursor).await;
        tick_no = tick_no.wrapping_add(1);
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

// === tests ================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn info(target: &str, window: &str, command: &str, dead: bool) -> PaneInfo {
        PaneInfo {
            target: target.into(),
            pane_id: format!("%{target}"),
            session: "ra".into(),
            window: window.into(),
            command: command.into(),
            dead,
        }
    }

    fn pane(target: &str, command: &str) -> CachedPane {
        CachedPane {
            target: target.into(),
            window: "ra:0.0".into(),
            command: command.into(),
            state: None,
            last_text: None,
            last_change: None,
        }
    }

    // --- the pollable gate -------------------------------------------------

    #[test]
    fn only_command_capable_hosts_are_polled() {
        assert!(pollable(true));
        assert!(
            !pollable(false),
            "send-only is never asked: it runs nothing, and the ask would hang"
        );
    }

    // --- refresh -----------------------------------------------------------

    #[test]
    fn a_missing_tmux_server_is_an_answer_not_an_error() {
        // The live wire's words (uuid prefix + tmux's message): the
        // socket without a server HAS no panes — refresh-with-empty,
        // never a silent stale row.
        assert!(pane_list_says_no_server(
            "057b6cd4-0ca6: tmux list-panes: no server running on /tmp/tmux-1000/default"
        ));
        // The second honest wording, verbatim from the live wire (wave
        // 757, boot B): the socket DIR doesn't exist yet (a fresh
        // companion's TMUX_TMPDIR before its first server) — same
        // definitive answer, previously a lying "failed" warn every
        // poll.
        assert!(pane_list_says_no_server(
            "17308396-4f4a-4cdd-a2d3-86ba0fb785b8: tmux list-panes: error connecting to /tmp/opencode/local-agent/tmux/tmux-1000/default (No such file or directory)"
        ));
        // A TRANSPORT connect error shares the words but not the tmux
        // prefix — keeps the last truth (a flaky link must not wipe the
        // tree).
        assert!(!pane_list_says_no_server(
            "ssh: error connecting to host-b (No such file or directory)"
        ));
        // Transport trouble keeps the last truth: not this class.
        assert!(!pane_list_says_no_server(
            "drover is offline (reconnecting)"
        ));
        assert!(!pane_list_says_no_server(
            "engine busy (agent local's request lane is full)"
        ));
        assert!(!pane_list_says_no_server("probe timed out"));
    }

    #[test]
    fn screens_walks_every_host_sorted_and_tells_unseen_honestly() {
        let pc = PaneCache::default();
        let mut unseen = pane("%2", "bash");
        unseen.last_text = None;
        let mut seen = pane("%1", "opencode");
        seen.last_text = Some("hi".into());
        pc.set("a", vec![seen]);
        pc.set("b", vec![unseen]);
        assert_eq!(
            pc.screens(),
            vec![("%1".into(), Some("hi".into())), ("%2".into(), None),],
            "sorted across hosts; a never-peeked pane is None, not fabricated"
        );
        assert!(PaneCache::default().screens().is_empty());
    }

    #[test]
    fn refresh_keeps_history_new_arrives_unseen_gone_drops() {
        let existing = vec![{
            let mut p = pane("%1", "opencode");
            p.state = Some(AgentState::Working);
            p.last_text = Some("old screen".into());
            p
        }];
        let fresh = vec![
            info("%1", "ra:0.0", "opencode", false),
            info("%2", "ra:0.1", "bash", false),
        ];
        let out = refresh(existing, &fresh);
        assert_eq!(
            out.len(),
            2,
            "the gone pane (%9) drops, the new (%2) arrives"
        );
        assert_eq!(
            out[0].state,
            Some(AgentState::Working),
            "survivor keeps its dot"
        );
        assert_eq!(
            out[0].last_text.as_deref(),
            Some("old screen"),
            "survivor keeps history"
        );
        assert_eq!(out[1].state, None, "a new pane is unseen, not fabricated");
    }

    #[test]
    fn a_dead_pane_is_dead_without_a_peek() {
        let out = refresh(Vec::new(), &[info("%3", "ra:0.0", "bash", true)]);
        assert_eq!(out[0].state, Some(AgentState::Dead), "tmux already knows ✝");
    }

    // --- the round-robin peek slice -----------------------------------------

    #[test]
    fn peek_slice_walks_the_fleet_two_at_a_time_and_wraps() {
        let hosts = vec![
            (
                "a".into(),
                vec![pane("%1", "opencode"), pane("%2", "claude")],
            ),
            ("b".into(), vec![pane("%3", "bash")]),
        ];
        let (batch, cur) = peek_slice(&hosts, 0, 2);
        let targets: Vec<&str> = batch.iter().map(|(_, p)| p.target.as_str()).collect();
        assert_eq!(
            targets,
            vec!["%1", "%2"],
            "order is the pane order, host by host"
        );
        let (batch, cur) = peek_slice(&hosts, cur, 2);
        let targets: Vec<String> = batch.iter().map(|(_, p)| p.target.clone()).collect();
        assert_eq!(targets, vec!["%3", "%1"], "wraps onto the next host");
        assert_eq!(cur % 3, 1, "the cursor stays in range");
    }

    #[test]
    fn peek_slice_skips_dead_and_empty_hosts_are_silent() {
        let mut dead = pane("%4", "bash");
        dead.state = Some(AgentState::Dead);
        let hosts = vec![("a".into(), vec![dead]), ("b".into(), vec![])];
        let (batch, cur) = peek_slice(&hosts, 0, 2);
        assert!(batch.is_empty(), "nothing live to peek");
        assert_eq!(cur, 0, "an empty fleet resets the cursor");
    }

    // --- the wire words ------------------------------------------------------

    #[test]
    fn state_words_are_the_console_labels() {
        assert_eq!(state_str(AgentState::Working), "working");
        assert_eq!(state_str(AgentState::Waiting), "waiting");
        assert_eq!(state_str(AgentState::Idle), "idle");
        assert_eq!(state_str(AgentState::Dead), "dead");
    }

    // --- the cache ------------------------------------------------------------

    #[test]
    fn cache_prunes_hosts_that_left_the_roster() {
        let cache = PaneCache::default();
        cache.set("a", vec![pane("%1", "opencode")]);
        cache.set("gone", vec![pane("%2", "bash")]);
        cache.retain_hosts(&["a".into()]);
        assert!(
            cache.panes_of("gone").is_empty(),
            "a host off the roster has no panes"
        );
        assert_eq!(cache.panes_of("a").len(), 1, "a live host keeps its panes");
    }

    #[test]
    fn cache_state_update_targets_one_pane() {
        let cache = PaneCache::default();
        cache.set("a", vec![pane("%1", "opencode"), pane("%2", "claude")]);
        cache.update_state("a", "%2", AgentState::Waiting, "approve? (y/n)", true, 7);
        let panes = cache.panes_of("a");
        assert_eq!(panes[0].state, None, "the sibling is untouched");
        assert_eq!(panes[1].state, Some(AgentState::Waiting));
        assert_eq!(panes[1].last_text.as_deref(), Some("approve? (y/n)"));
        assert_eq!(panes[1].last_change, Some(7));
    }

    // --- the activity hold (no ●/✓ flap) -------------------------------------

    #[test]
    fn working_holds_through_silent_peeks_and_decays() {
        // Output lands every 2 s, peeks every 1 s: the per-sample detector
        // flips Working/Idle; the tree must hold ● through silent samples
        // and decay honestly after the hold runs out.
        let mut state = Some(AgentState::Idle);
        // tick 3: screen changed → working, hold starts.
        state = Some(display_state(state, AgentState::Working, Some(0)));
        assert_eq!(state, Some(AgentState::Working));
        let mut since_change = Some(0);
        // five silent ticks: still held
        for t in 1..ACTIVITY_HOLD_TICKS {
            state = Some(display_state(state, AgentState::Idle, since_change));
            since_change = since_change.map(|s| s + 1);
            assert_eq!(state, Some(AgentState::Working), "held at tick {t}");
        }
        // the boundary sample (t == ACTIVITY_HOLD_TICKS) is still held...
        state = Some(display_state(state, AgentState::Idle, since_change));
        assert_eq!(state, Some(AgentState::Working), "held at the boundary");
        since_change = since_change.map(|s| s + 1);
        // ...and the very next silent sample decays honestly
        since_change = since_change.map(|s| s + 1);
        state = Some(display_state(state, AgentState::Idle, since_change));
        assert_eq!(state, Some(AgentState::Idle), "the hold decays");
    }

    #[test]
    fn waiting_and_dead_are_never_held_back() {
        assert_eq!(
            display_state(Some(AgentState::Working), AgentState::Waiting, Some(0)),
            AgentState::Waiting,
            "a question ends the hold immediately"
        );
        assert_eq!(
            display_state(Some(AgentState::Working), AgentState::Dead, Some(0)),
            AgentState::Dead
        );
    }

    #[test]
    fn fresh_change_refreshes_the_hold_and_first_sight_has_no_hold() {
        // No previous state (or no change on record): an idle verdict is idle.
        assert_eq!(
            display_state(None, AgentState::Idle, None),
            AgentState::Idle
        );
        // A change right now refreshes: the next silent sample still holds.
        let s = display_state(Some(AgentState::Working), AgentState::Working, Some(0));
        assert_eq!(s, AgentState::Working);
    }
}
