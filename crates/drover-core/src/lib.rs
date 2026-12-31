//! Drover core: the workflow engine for a remote-agents fleet.
//!
//! [`peer`] speaks the `remote-agents-shared` wire protocol and joins a relay
//! room as a send-only orchestrator peer. [`workflow`] models the v2 chain
//! semantics (multi-source join, verify-and-loop, human gate, named endings).
//! [`store`] persists workflows in `SQLite` with monotonic state transitions.
//! [`engine`] drives the state machine against any [`engine::Fleet`] (a live
//! [`peer::Peer`] in production, a fake in tests). [`board`] is the shared
//! read-model the console renders.

pub mod agent_state;
pub mod board;
pub mod config;
pub mod declare;
pub mod engine;
pub mod envelope;
pub mod localagent;
pub mod models;
pub mod needs_you;
pub mod panes;
pub mod peer;
pub mod pulse;
pub mod reaper;
pub mod signals;
pub mod state;
pub mod store;
pub mod tasks;
pub mod terminal;
pub mod workflow;

pub use board::{Board, HostSessions, JournalLine, SharedBoard};
pub use config::Config;
pub use declare::AGENTS_MD;
pub use engine::UiRequest;
pub use envelope::Envelope;
pub use localagent::{detect_runner, isolate_dir, LocalAgent};
pub use models::{
    config_target, detect, detect_command, inspect, list_models, list_providers, mask_key,
    parse_detect, providers_status, set_key, set_model, AgentKind, Cmd, Detected, Masked,
    ModelStatus, ProviderAuth, DEFAULT_KEY_PROVIDER,
};
/// The wire protocol crate, re-exported so the TUI (and downstream) can build
/// wire commands without depending on the transport crate directly.
pub use remote_agents_shared;
pub use remote_agents_shared::AgentInfo;
pub use store::{Event, Store};
pub use workflow::{plural, Ending, Join, SourceRef, VerifyStep, WfState, Workflow};

/// Milliseconds since the Unix epoch (matches `remote_agent::autonomous::now_ms`).
#[must_use]
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// The machine's local offset from UTC, in seconds (east positive) — the
/// operator's wall clock, read from the platform (`localtime_r`, so the
/// `TZ` env and `/etc/localtime` decide). The evidence stamps (`drover
/// log`, `drover tasks`, the transcript's verify passes) speak THIS hour:
/// evidence correlates against the wall clock, journalctl and the
/// operator's own memory, and a fixed-UTC stamp trails that wall by the
/// whole timezone offset (live, wave 1421: the EET operator read 20:52
/// where their watch said 22:52 — two hours behind on every line).
/// Degradation is honest: a platform without a timezone answer (musl
/// without tzdata, a null clock) speaks 0 — the deterministic UTC stamp,
/// still true, just not local.
#[must_use]
pub fn local_offset_secs() -> i64 {
    let now = i64::try_from(now_ms() / 1000).unwrap_or(0);
    let t = libc::time_t::try_from(now).unwrap_or(0);
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return 0;
    }
    #[allow(clippy::useless_conversion)] // c_long is i32 on 32-bit targets
    i64::from(tm.tm_gmtoff)
}
