//! Drover configuration: where to connect, how to identify, where the store is.
//!
//! Resolution order mirrors remote-agents: **CLI flag > `DROVER_*` env var >
//! default**. There is deliberately no config file in v0 — a drover is a
//! console you point at a room, not a service with a footprint.

use remote_agents_shared::{AgentInfo, AgentMode, PlatformInfo};

/// Public relay default (same one remote-agents ships).
pub const DEFAULT_RELAY: &str = "wss://relay.claude-code.ink/";

#[derive(Debug, Clone)]
pub struct Config {
    /// Relay URL (`wss://…` or `ws://…`).
    pub relay_url: String,
    /// Room name.
    pub room: String,
    /// Room token (the room's gate).
    pub token: String,
    /// This peer's agent id (default `drover-<hostname>`).
    pub id: String,
    /// Display name (default `drover`).
    pub name: String,
    /// Tags (default `["orchestrator"]`).
    pub tags: Vec<String>,
    /// Optional explicit E2E encryption key override (else derived from the token).
    pub encryption_key: Option<String>,
    /// SQLite store path (default `~/.local/share/drover/workflows.db`).
    pub db_path: std::path::PathBuf,
}

impl Config {
    /// Build a config from loose option fields (each `None` falls back to env,
    /// then to the default). `id`/`name`/`tags` come from the CLI; the store
    /// path from `--db`.
    #[allow(clippy::too_many_arguments)] // a resolver over the CLI's own fields
    pub fn resolve(
        relay_url: Option<String>,
        room: Option<String>,
        token: Option<String>,
        id: Option<String>,
        name: Option<String>,
        tags: Option<Vec<String>>,
        encryption_key: Option<String>,
        db_path: Option<std::path::PathBuf>,
    ) -> Self {
        let env = |k: &str| {
            std::env::var(format!("DROVER_{k}"))
                .ok()
                .filter(|v| !v.is_empty())
        };
        let relay_url = relay_url
            .or_else(|| env("RELAY"))
            .unwrap_or_else(|| DEFAULT_RELAY.to_string());
        let room = room
            .or_else(|| env("ROOM"))
            .unwrap_or_else(|| "default".to_string());
        let token = token.or_else(|| env("TOKEN")).unwrap_or_default();
        let id = id
            .or_else(|| env("ID"))
            .unwrap_or_else(|| format!("drover-{}", hostname_or("unknown")));
        let name = name
            .or_else(|| env("NAME"))
            .unwrap_or_else(|| "drover".to_string());
        let tags = tags.unwrap_or_else(|| vec!["orchestrator".to_string()]);
        let encryption_key = encryption_key
            .or_else(|| env("ENCRYPTION_KEY"))
            .filter(|k| !k.is_empty());
        let db_path = db_path.unwrap_or_else(default_db_path);
        Config {
            relay_url,
            room,
            token,
            id,
            name,
            tags,
            encryption_key,
            db_path,
        }
    }

    /// The E2E transport cipher (same derivation as remote-agents: token-derived
    /// unless an override key is set).
    pub fn cipher(&self) -> remote_agents_shared::Cipher {
        remote_agents_shared::Cipher::for_transport(&self.token, self.encryption_key.as_deref())
    }

    /// Our peer identity in the room. Send-only: drover dispatches work but
    /// never executes commands from other peers (orchestrators are not
    /// attack surface), and it does not run AI tasks itself (`autonomous:
    /// false`) — it drives the ones already running on the hosts.
    pub fn agent_info(&self) -> AgentInfo {
        AgentInfo {
            id: self.id.clone(),
            name: self.name.clone(),
            mode: AgentMode::Plan,
            os: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
            hostname: hostname_or("unknown"),
            tags: self.tags.clone(),
            platform: PlatformInfo::default(),
            autonomous: false,
            accepts_commands: false,
            connected_at: crate::now_ms(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            session_id: None,
            update_available: None,
            connections: None,
        }
    }
}

fn hostname_or(fallback: &str) -> String {
    std::env::var("HOSTNAME")
        .ok()
        .filter(|h| !h.is_empty())
        .or_else(|| {
            // /proc/sys/kernel/hostname on Linux; hostname(3) needs a crate, and
            // this is the one place drover needs it.
            std::fs::read_to_string("/proc/sys/kernel/hostname")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|h| !h.is_empty())
        })
        .unwrap_or_else(|| fallback.to_string())
}

/// The data dir the store defaults to (`~/.local/share/drover`), exposed so
/// the console-mode log file can live next to the store.
pub fn data_dir() -> std::path::PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("drover")
}

fn default_db_path() -> std::path::PathBuf {
    data_dir().join("workflows.db")
}

/// The drover config directory: `~/.config/drover` (XDG-respecting). Holds
/// `AGENTS.md` (the self-describing workflow DSL) and `workflows.d/*.toml`
/// (declarative workflow definitions, auto-loaded on start).
pub fn config_dir() -> std::path::PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from(".config"))
        .join("drover")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_info_is_send_only_orchestrator() {
        let cfg = Config::resolve(
            Some("wss://relay.example/".into()),
            Some("gpu".into()),
            Some("secret-token".into()),
            Some("drover-test".into()),
            None,
            None,
            None,
            None,
        );
        let info = cfg.agent_info();
        assert_eq!(info.id, "drover-test");
        assert_eq!(info.name, "drover");
        assert!(
            !info.accepts_commands,
            "drover never executes peer commands"
        );
        assert!(!info.autonomous, "drover does not run AI tasks itself");
        assert!(info.tags.contains(&"orchestrator".to_string()));
        assert_eq!(cfg.room, "gpu");
        assert_eq!(cfg.relay_url, "wss://relay.example/");
        assert!(cfg.db_path.ends_with("drover/workflows.db"));
    }
}
