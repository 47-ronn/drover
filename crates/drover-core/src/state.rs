//! The fleet truth for every GUI front (BACKLOG #0 — the state
//! pipeline): the STORE is the workflow truth, the BOARD is the live
//! fleet truth, and `connected` says which one to trust right now.
//! Offline (relay down) the workflows below still tell the truth — the
//! empty roster says so, not silently.
//!
//! (Moved from the axum front in the Tauri turn: one snapshot, one
//! vocabulary, every front — the axum route is a thin adapter now.)

use crate::{board::SharedBoard, panes::PaneCache, store::Store, workflow::Workflow};
use serde::Serialize;
use std::sync::Arc;

/// The state payload. Deliberately flat and small: the tree, the panes and
/// the terminal arrive in later stages — this is what a state pipeline
/// needs to be honest about a fleet and its runs.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ApiState {
    pub room: String,
    /// Live relay link? `false` → the fleet section is empty ON PURPOSE
    /// (the page must say so; an empty fleet must never look like "no hosts").
    pub connected: bool,
    /// Our agent id ("" until the first connect).
    pub me: String,
    /// The roster: every peer in the room right now, managed hosts' marks
    /// included (`send_only` = accepts_commands:false — the peer model's
    /// honest flag, not an error).
    pub agents: Vec<ApiAgent>,
    /// All workflows, newest first — from the store, offline included.
    pub workflows: Vec<ApiWorkflow>,
    /// Snapshot time (Unix ms).
    pub updated_at: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ApiAgent {
    pub id: String,
    pub name: String,
    pub hostname: String,
    pub os: String,
    /// `accepts_commands:false` — visible, able to dispatch, runs nothing.
    pub send_only: bool,
    /// Runs autonomous AI tasks with its own credentials.
    pub autonomous: bool,
    /// This host's panes with their detected dots (stage 0.2, slice 2).
    /// Send-only hosts carry none — they run nothing, and the page says
    /// so instead of pretending silence.
    pub panes: Vec<ApiPane>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ApiPane {
    /// The tmux target (`session:window.pane`) — the same word `PaneRead`
    /// addresses, and the 0.3 terminal's future address.
    pub target: String,
    /// Window name (the agent's working surface).
    pub window: String,
    /// Current pane process (`opencode`, `claude`, `bash`, …).
    pub command: String,
    /// `working` | `waiting` | `idle` | `dead` — the console's labels,
    /// from the SAME detector (moved to core in this slice). `None` =
    /// alive per tmux, screen not seen yet: no dot until the truth is in.
    pub state: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ApiWorkflow {
    pub id: String,
    pub name: String,
    /// The state string verbatim (`armed`, `needs_human[:reason]`,
    /// `approved`, `fired`, `verifying`, `ended:<ending>`) — the same words
    /// the TUI and `drover list` say. No renaming across fronts.
    pub state: String,
    /// The one-meaning-per-color lane the page paints:
    /// `needs_you` (the ONE loud thing) / `active` / `armed` / `done` / `ended`.
    pub lane: Lane,
    pub dst_agent: String,
    pub note: Option<String>,
    pub iterations: u32,
    pub max_iterations: u32,
    pub require_gate: bool,
    /// The fired task's id (`t` transcript door) — `None` until the
    /// workflow actually dispatched.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fired_task: Option<String>,
    // --- the contract facts (master/detail, 0.4): the console's right
    // --- pane rides the same snapshot, word for word ----------------------
    /// Join semantics verbatim (`all`, `any`).
    pub join: String,
    /// The sources in contract order (`agent#task` is the front's render).
    pub sources: Vec<ApiSource>,
    /// The dispatch prompt, whole.
    pub prompt: String,
    /// The verify step (agent + command) — None when unarmed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verify: Option<ApiVerify>,
    /// The wake deadline (Unix ms) for a timed workflow.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wake_at: Option<u64>,
    /// Creation and last state transition (Unix ms) — the age line.
    pub created_at: u64,
    pub state_changed_at: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ApiSource {
    pub agent: String,
    pub task: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ApiVerify {
    pub agent: String,
    pub command: String,
}

/// The visual lane of a workflow state. ONE meaning per color:
/// destructive = needs a human, brand = on the move, success = done,
/// muted = at rest/over.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Lane {
    NeedsYou,
    Active,
    Armed,
    Done,
    Ended,
}

/// `armed` → Armed · `needs_human[:r]` → NeedsYou · `approved`/`fired`/
/// `verifying` → Active · `ended:done` → Done · every other ending → Ended.
/// Unknown text → Ended (a corrupt state never screams).
#[must_use]
pub fn lane_of(state: &str) -> Lane {
    let (head, _rest) = state.split_once(':').unwrap_or((state, ""));
    match head.trim() {
        "needs_human" => Lane::NeedsYou,
        "approved" | "fired" | "verifying" => Lane::Active,
        "armed" => Lane::Armed,
        "ended" => {
            if state == "ended:done" {
                Lane::Done
            } else {
                Lane::Ended
            }
        }
        _ => Lane::Ended,
    }
}

fn api_workflow(wf: &Workflow) -> ApiWorkflow {
    ApiWorkflow {
        id: wf.id.clone(),
        name: wf.name.clone(),
        state: wf.state.clone(),
        lane: lane_of(&wf.state),
        dst_agent: wf.dst_agent.clone(),
        note: wf.note.clone(),
        iterations: wf.iterations,
        max_iterations: wf.max_iterations,
        require_gate: wf.require_gate,
        fired_task: wf.fired_task.clone(),
        join: wf.join.as_str().to_string(),
        sources: wf
            .sources
            .iter()
            .map(|s| ApiSource {
                agent: s.agent.clone(),
                task: s.task.clone(),
            })
            .collect(),
        prompt: wf.prompt.clone(),
        verify: wf.verify.as_ref().map(|v| ApiVerify {
            agent: v.agent.clone(),
            command: v.command.clone(),
        }),
        wake_at: wf.wake_at,
        created_at: wf.created_at,
        state_changed_at: wf.state_changed_at,
    }
}

/// The snapshot: board (live fleet) + store (workflow truth) + the pane
/// dots the poller maintains. Every front serves exactly this.
pub async fn snapshot(board: &SharedBoard, store: &Arc<Store>, panes: &PaneCache) -> ApiState {
    let b = board.read().await;
    // The store's order is insertion — the console's board shows newest
    // first, match it.
    let mut wfs = store.list().unwrap_or_default();
    wfs.sort_by_key(|w| std::cmp::Reverse(w.created_at));
    let workflows: Vec<ApiWorkflow> = wfs.iter().map(api_workflow).collect();
    let agents: Vec<ApiAgent> = b
        .agents
        .iter()
        .map(|a| ApiAgent {
            id: a.id.clone(),
            name: a.name.clone(),
            hostname: a.hostname.clone(),
            os: a.os.clone(),
            send_only: !a.accepts_commands,
            autonomous: a.autonomous,
            panes: panes
                .panes_of(&a.id)
                .iter()
                .map(|p| ApiPane {
                    target: p.target.clone(),
                    window: p.window.clone(),
                    command: p.command.clone(),
                    state: p.state.map(crate::panes::state_str).map(String::from),
                })
                .collect(),
        })
        .collect();
    ApiState {
        room: b.room.clone(),
        connected: b.connected,
        me: b.me.clone(),
        agents,
        workflows,
        updated_at: b.updated_at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // --- the lane vocabulary (one meaning per color) ----------------------

    #[test]
    fn lanes_map_one_meaning_per_color() {
        assert_eq!(lane_of("needs_human"), Lane::NeedsYou);
        assert_eq!(
            lane_of("needs_human:gate"),
            Lane::NeedsYou,
            "reason rides along"
        );
        assert_eq!(lane_of("approved"), Lane::Active);
        assert_eq!(lane_of("fired"), Lane::Active);
        assert_eq!(lane_of("verifying"), Lane::Active);
        assert_eq!(lane_of("armed"), Lane::Armed);
        assert_eq!(lane_of("ended:done"), Lane::Done);
        assert_eq!(lane_of("ended:failed"), Lane::Ended);
        assert_eq!(lane_of("ended:cancelled"), Lane::Ended);
        assert_eq!(lane_of("ended:no-op"), Lane::Ended);
        assert_eq!(lane_of("ended:stalled"), Lane::Ended);
        assert_eq!(
            lane_of("garbled"),
            Lane::Ended,
            "a corrupt state never screams"
        );
    }

    #[test]
    fn lanes_serialize_snake_case() {
        assert_eq!(
            serde_json::to_string(&Lane::NeedsYou).unwrap(),
            "\"needs_you\""
        );
    }

    // --- the snapshot -----------------------------------------------------

    fn board() -> SharedBoard {
        crate::board::shared()
    }

    fn store_with(workflows: &[Workflow]) -> Arc<Store> {
        // Unique per call: the tests run in parallel threads in ONE process
        // — a shared db file would bleed workflows across tests.
        use std::sync::atomic::{AtomicUsize, Ordering};
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("drover-apitest-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Arc::new(Store::load(dir.join("api.db")));
        for wf in workflows {
            store.insert(wf).unwrap();
        }
        store
    }

    fn wf(id: &str, name: &str, state: &str, created_at: u64) -> Workflow {
        Workflow {
            id: id.into(),
            name: name.into(),
            sources: Vec::new(),
            join: crate::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: state.into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at,
            state_changed_at: created_at,
            wake_at: None,
        }
    }

    fn cache() -> PaneCache {
        PaneCache::default()
    }

    #[tokio::test]
    async fn offline_snapshot_tells_the_truth_about_the_link_and_the_store() {
        let st = store_with(&[wf("id1", "w1", "armed", 10)]);
        let snap = snapshot(&board(), &st, &cache()).await;
        assert!(!snap.connected, "a fresh board never claims a live link");
        assert_eq!(
            snap.agents.len(),
            0,
            "empty roster is empty, not fabricated"
        );
        assert_eq!(
            snap.workflows.len(),
            1,
            "the store's truth survives offline"
        );
        assert_eq!(snap.workflows[0].lane, Lane::Armed);
        assert_eq!(snap.workflows[0].note, None, "an empty note is no note");
    }

    #[tokio::test]
    async fn the_snapshot_carries_the_whole_contract_for_the_detail_pane() {
        let mut w = wf("full", "w-con", "armed", 100);
        w.sources = vec![crate::workflow::SourceRef {
            agent: "kkk".into(),
            task: "t1".into(),
        }];
        w.prompt = "say the marker".into();
        w.verify = Some(crate::workflow::VerifyStep {
            agent: "local".into(),
            command: "test -f x".into(),
        });
        w.require_gate = true;
        w.max_iterations = 3;
        w.note = Some("waiting".into());
        w.wake_at = Some(9_000);
        let st = store_with(&[w]);
        let snap = snapshot(&board(), &st, &cache()).await;
        let aw = &snap.workflows[0];
        assert_eq!(aw.join, "all");
        assert_eq!(aw.sources.len(), 1);
        assert_eq!(aw.sources[0].agent, "kkk");
        assert_eq!(aw.sources[0].task, "t1");
        assert_eq!(aw.prompt, "say the marker", "the prompt rides whole");
        let v = aw.verify.as_ref().expect("the verify step rides");
        assert_eq!(v.agent, "local");
        assert_eq!(v.command, "test -f x");
        assert!(aw.require_gate);
        assert_eq!(aw.wake_at, Some(9_000));
        assert_eq!(aw.created_at, 100, "both clocks ride for the age line");
        assert_eq!(aw.state_changed_at, 100);
    }

    #[tokio::test]
    async fn a_bare_workflow_omits_the_optional_contract_facts() {
        let st = store_with(&[wf("bare", "w-b", "armed", 5)]);
        let snap = snapshot(&board(), &st, &cache()).await;
        let aw = &snap.workflows[0];
        assert!(aw.verify.is_none(), "no verify — no fact, not a blank");
        assert!(aw.wake_at.is_none(), "no deadline — no fact");
        assert!(aw.sources.is_empty(), "no sources — none, not a blank");
    }

    #[tokio::test]
    async fn workflows_sort_newest_first_and_carry_their_state_verbatim() {
        let st = store_with(&[
            wf("old", "older", "needs_human:gate", 10),
            wf("new", "newer", "ended:done", 20),
        ]);
        let snap = snapshot(&board(), &st, &cache()).await;
        assert_eq!(snap.workflows[0].id, "new", "newest first");
        assert_eq!(snap.workflows[0].lane, Lane::Done);
        assert_eq!(
            snap.workflows[1].state, "needs_human:gate",
            "the state string is the console's words, not a renaming"
        );
        assert_eq!(snap.workflows[1].lane, Lane::NeedsYou);
    }

    #[tokio::test]
    async fn the_roster_maps_send_only_honestly() {
        let st = store_with(&[]);
        let b = board();
        b.write()
            .await
            .agents
            .push(remote_agents_shared::AgentInfo {
                id: "kkk".into(),
                name: "kkk".into(),
                mode: remote_agents_shared::AgentMode::Bypass,
                os: "linux".into(),
                arch: "x86_64".into(),
                hostname: "kkk".into(),
                tags: vec!["orchestrator".into()],
                platform: Default::default(),
                autonomous: true,
                accepts_commands: false,
                connected_at: 1,
                version: String::new(),
                session_id: None,
                update_available: None,
                connections: None,
            });
        let snap = snapshot(&b, &st, &cache()).await;
        assert_eq!(snap.agents.len(), 1);
        assert!(
            snap.agents[0].send_only,
            "accepts_commands:false is send-only"
        );
        assert!(snap.agents[0].autonomous);
        assert!(
            snap.agents[0].panes.is_empty(),
            "a send-only host runs nothing — no fabricated panes"
        );
    }

    #[tokio::test]
    async fn pane_dots_ride_the_snapshot_for_polled_hosts() {
        let st = store_with(&[]);
        let b = board();
        let pc = cache();
        // One capable host with a peeked pane, one send-only with none.
        pc.set(
            "local-id",
            vec![crate::panes::CachedPane {
                target: "ra:0.0".into(),
                window: "build".into(),
                command: "opencode".into(),
                state: Some(crate::agent_state::AgentState::Working),
                last_text: Some("esc to interrupt".into()),
                last_change: Some(1),
            }],
        );
        {
            let mut w = b.write().await;
            let mk = |id: &str, name: &str, cmds: bool| remote_agents_shared::AgentInfo {
                id: id.into(),
                name: name.into(),
                mode: remote_agents_shared::AgentMode::Bypass,
                os: "linux".into(),
                arch: "x86_64".into(),
                hostname: "kkk".into(),
                tags: vec![],
                platform: Default::default(),
                autonomous: true,
                accepts_commands: cmds,
                connected_at: 1,
                version: String::new(),
                session_id: None,
                update_available: None,
                connections: None,
            };
            w.agents.push(mk("local-id", "local", true));
            w.agents.push(mk("drover-id", "drover", false));
        }
        let snap = snapshot(&b, &st, &pc).await;
        assert_eq!(snap.agents.len(), 2);
        let local = snap.agents.iter().find(|a| a.name == "local").unwrap();
        assert_eq!(local.panes.len(), 1);
        assert_eq!(local.panes[0].command, "opencode");
        assert_eq!(
            local.panes[0].state.as_deref(),
            Some("working"),
            "the wire word is the console's label"
        );
        let drover = snap.agents.iter().find(|a| a.name == "drover").unwrap();
        assert!(drover.panes.is_empty(), "send-only never grows panes");
    }
}
