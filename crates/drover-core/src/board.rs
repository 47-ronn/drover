//! The board — drover's shared read-model, the single screen truth.
//!
//! The engine publishes snapshots after every tick ([`crate::engine::publish`]);
//! the console renders them; CLI `dump` serializes them. Nobody but the
//! engine writes; everybody reads `Arc<RwLock<Board>>`.

use crate::envelope::Envelope;
use crate::workflow::Workflow;
use remote_agents_shared::{AgentInfo, SessionMeta};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

#[derive(Debug, Default, Clone)]
pub struct Board {
    /// Room name (never the token).
    pub room: String,
    /// Relay roster (peers currently in the room, us included).
    pub agents: Vec<AgentInfo>,
    /// All workflows, newest first (history included).
    pub workflows: Vec<Workflow>,
    /// Fleet messages (envelopes), newest first — delivery state + replies.
    pub envelopes: Vec<Envelope>,
    /// Journal tail (peer events, newest first).
    pub journal: Vec<String>,
    /// Are we connected to the relay?
    pub connected: bool,
    /// Our agent id.
    pub me: String,
    /// Relay session id.
    pub session: String,
    /// Last snapshot time (Unix ms).
    pub updated_at: u64,
    /// Per-agent auto-scan (startup / on join): the CLIs found on the host.
    /// Nobody presses "detect" — the engine fills this over the wire.
    pub detected: HashMap<String, Vec<crate::models::Detected>>,
    /// Per-agent dialog index (the host's AI-chat history, via the remote
    /// agent's own SessionList) + which of those dialogs are live right now.
    pub sessions: HashMap<String, HostSessions>,
}

/// One host's indexed dialogs, as reported by its remote agent.
#[derive(Debug, Default, Clone)]
pub struct HostSessions {
    /// The host's provider sessions (claude / opencode / codex / …), newest
    /// first as the agent returns them.
    pub list: Vec<SessionMeta>,
    /// Ids of the sessions currently LIVE on the host (running right now).
    pub active: Vec<String>,
}

impl Board {
    /// Header title: room + short session (no secrets ever).
    pub fn title(&self) -> String {
        let session = if self.session.is_empty() {
            String::new()
        } else {
            format!(
                " session {}",
                self.session.chars().take(8).collect::<String>()
            )
        };
        format!("room {}{}", self.room, session)
    }
}

pub type SharedBoard = Arc<RwLock<Board>>;

pub fn shared() -> SharedBoard {
    Arc::new(RwLock::new(Board::default()))
}
