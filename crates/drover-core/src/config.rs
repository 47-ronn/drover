//! Drover configuration: where to connect, how to identify, where the store is.
//!
//! Resolution order mirrors remote-agents: **CLI flag > `DROVER_*` env var >
//! default** for the room; the console's UI settings live in
//! `<config-dir>/config.toml` (`[ui]` block, P3 #11) with CLI flags
//! overriding the file. The room is still a flag you point at a room, not a
//! service with a footprint.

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
    /// `SQLite` store path (default `~/.local/share/drover/workflows.db`).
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
    #[must_use]
    pub fn cipher(&self) -> remote_agents_shared::Cipher {
        remote_agents_shared::Cipher::for_transport(&self.token, self.encryption_key.as_deref())
    }

    /// Our peer identity in the room. Send-only: drover dispatches work but
    /// never executes commands from other peers (orchestrators are not
    /// attack surface), and it does not run AI tasks itself (`autonomous:
    /// false`) — it drives the ones already running on the hosts.
    #[must_use]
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
#[must_use]
pub fn data_dir() -> std::path::PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("drover")
}

fn default_db_path() -> std::path::PathBuf {
    data_dir().join("workflows.db")
}

/// The drover config directory: `~/.config/drover` (XDG-respecting). Holds
/// `AGENTS.md` (the self-describing workflow DSL), `workflows.d/*.toml`
/// (declarative workflow definitions, auto-loaded on start) and `config.toml`
/// (the UI settings, P3 #11).
#[must_use]
pub fn config_dir() -> std::path::PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from(".config"))
        .join("drover")
}

/// Default scrollback lines for a scrolled screen read (tmux
/// `capture-pane -S -N`); overridable via `[ui] scrollback` / `--scrollback-lines`.
pub const DEFAULT_SCROLLBACK: u32 = 400;

/// Default idle refresh cadence of the agent screen in ms (the console's
/// tick loop derives its `poll_ticks` from this); overridable via
/// `[ui] poll_ms` / `--poll-ms`, floor 250 ms.
pub const DEFAULT_POLL_MS: u64 = 1000;

/// UI settings resolved from `<config-dir>/config.toml` (P3 #11), with CLI
/// flags overriding the file. The console reads these; everything else
/// (relay/room/token/store) stays in `Config` — that split mirrors herdr:
/// the `[ui]` block tweaks the console, the flags point at the room.
///
/// ```toml
/// [ui]
/// notify    = "osc9"    # osc9 | bell | off — terminal notification on NEEDS YOU
/// scrollback = 400       # lines kept when the screen view scrolls back
/// poll_ms    = 1000      # refresh cadence of the agent screen (ms)
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiConfig {
    /// Which terminal notification to emit on a NEEDS YOU transition
    /// (`"osc9"`, `"bell"` or `"off"`); unknown/missing → `"osc9"`.
    pub notify: String,
    /// Scrollback lines requested on a scrolled screen read.
    pub scrollback: u32,
    /// Idle refresh cadence of the agent screen, in milliseconds.
    pub poll_ms: u64,
    /// The loaded file, for the settings modal (`F4`). `None` = no file
    /// (every setting came from defaults/CLI).
    pub path: Option<std::path::PathBuf>,
}

impl Default for UiConfig {
    fn default() -> Self {
        UiConfig {
            notify: "osc9".into(),
            scrollback: DEFAULT_SCROLLBACK,
            poll_ms: DEFAULT_POLL_MS,
            path: None,
        }
    }
}

impl UiConfig {
    /// Safe `[ui]` values out of a config.toml body. Absent key or invalid
    /// type → `None` (caller keeps the default). Unknown key names are
    /// tolerated so a newer drover can read an older file.
    pub fn from_toml(text: &str) -> UiConfig {
        let mut cfg = UiConfig::default();
        let Ok(value) = toml::from_str::<toml::Value>(text) else {
            return cfg;
        };
        let Some(ui) = value.get("ui") else {
            return cfg;
        };
        if let Some(n) = ui.get("notify").and_then(toml::Value::as_str) {
            if matches!(
                n.trim().to_ascii_lowercase().as_str(),
                "osc9" | "bell" | "off"
            ) {
                cfg.notify = n.trim().to_ascii_lowercase();
            }
        }
        if let Some(s) = ui.get("scrollback").and_then(toml::Value::as_integer) {
            if (0..=200_000).contains(&s) {
                cfg.scrollback = s as u32;
            }
        }
        if let Some(p) = ui.get("poll_ms").and_then(toml::Value::as_integer) {
            if (250..=60_000).contains(&p) {
                cfg.poll_ms = p as u64;
            }
        }
        cfg
    }

    /// Load `<config_dir>/config.toml` (missing/invalid → defaults), then
    /// apply CLI overrides (`Some` = the user explicitly asked — wins over
    /// both the file and the default).
    #[must_use]
    pub fn load(
        config_dir: &std::path::Path,
        scrollback_override: Option<u32>,
        poll_ms_override: Option<u64>,
    ) -> UiConfig {
        let path = config_dir.join("config.toml");
        let mut cfg = match std::fs::read_to_string(&path) {
            Ok(text) => {
                let mut c = UiConfig::from_toml(&text);
                c.path = Some(path);
                c
            }
            Err(_) => UiConfig::default(),
        };
        if let Some(s) = scrollback_override {
            cfg.scrollback = s;
        }
        if let Some(p) = poll_ms_override {
            cfg.poll_ms = p;
        }
        cfg
    }
}

/// `[web]` — the browser front (BACKLOG #0: compozy-style shell over
/// drover-core). Same contract as `[ui]`: missing file/keys → defaults,
/// invalid type → default, unknown keys tolerated; CLI flags
/// (`drover web --listen/--token`) override the file.
///
/// ```toml
/// [web]
/// listen = "127.0.0.1:7788" # bind address; without a token only loopback passes
/// token  = "…"              # unlocks non-loopback binds (auth arrives in stage 0.5)
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebConfig {
    /// Bind address for the front's HTTP server (default: loopback).
    pub listen: String,
    /// Access token; `None`/empty keeps the loopback-only bind guard
    /// (there is no auth yet — a LAN-reachable unauthenticated console is
    /// an incident, not a feature).
    pub token: Option<String>,
}

impl Default for WebConfig {
    fn default() -> Self {
        WebConfig {
            listen: "127.0.0.1:7788".into(),
            token: None,
        }
    }
}

impl WebConfig {
    /// Safe `[web]` values out of a config.toml body. Same tolerance rules
    /// as [`UiConfig::from_toml`]: an EMPTY token is no token — it must not
    /// unlock wider binds by accident.
    pub fn from_toml(text: &str) -> WebConfig {
        let mut cfg = WebConfig::default();
        let Ok(value) = toml::from_str::<toml::Value>(text) else {
            return cfg;
        };
        let Some(web) = value.get("web") else {
            return cfg;
        };
        if let Some(l) = web.get("listen").and_then(toml::Value::as_str) {
            if !l.trim().is_empty() {
                cfg.listen = l.trim().to_string();
            }
        }
        if let Some(t) = web.get("token").and_then(toml::Value::as_str) {
            if !t.trim().is_empty() {
                cfg.token = Some(t.trim().to_string());
            }
        }
        cfg
    }

    /// Load `<config_dir>/config.toml` (missing/invalid → defaults), then
    /// apply CLI overrides (`Some` wins over both the file and the default;
    /// an empty token override normalizes to `None` — same guard).
    #[must_use]
    pub fn load(
        config_dir: &std::path::Path,
        listen_override: Option<String>,
        token_override: Option<String>,
    ) -> WebConfig {
        let mut cfg = match std::fs::read_to_string(config_dir.join("config.toml")) {
            Ok(text) => WebConfig::from_toml(&text),
            Err(_) => WebConfig::default(),
        };
        if let Some(l) = listen_override {
            cfg.listen = l;
        }
        if let Some(t) = token_override {
            cfg.token = if t.trim().is_empty() { None } else { Some(t) };
        }
        cfg
    }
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

    // --- P3 #11: the [ui] settings file ---

    #[test]
    fn ui_config_defaults() {
        let cfg = UiConfig::default();
        assert_eq!(cfg.notify, "osc9");
        assert_eq!(cfg.scrollback, 400);
        assert_eq!(cfg.poll_ms, 1000);
        assert!(cfg.path.is_none());
    }

    #[test]
    fn ui_config_reads_the_ui_section() {
        let cfg =
            UiConfig::from_toml("[ui]\nnotify = \"bell\"\nscrollback = 1200\npoll_ms = 500\n");
        assert_eq!(cfg.notify, "bell");
        assert_eq!(cfg.scrollback, 1200);
        assert_eq!(cfg.poll_ms, 500);
    }

    #[test]
    fn ui_config_missing_section_or_file_are_defaults() {
        assert_eq!(UiConfig::from_toml(""), UiConfig::default());
        assert_eq!(UiConfig::from_toml("[other]\nx = 1"), UiConfig::default());
        assert_eq!(UiConfig::from_toml("not toml = = ="), UiConfig::default());
        let dir = std::env::temp_dir().join("drover-uicfg-nonexistent");
        assert_eq!(UiConfig::load(&dir, None, None), UiConfig::default());
    }

    #[test]
    fn ui_config_notify_is_normalized_and_unknown_keeps_default() {
        assert_eq!(
            UiConfig::from_toml("[ui]\nnotify = \" OSC9 \"").notify,
            "osc9"
        );
        assert_eq!(
            UiConfig::from_toml("[ui]\nnotify = \"loud\"").notify,
            "osc9"
        );
        assert_eq!(UiConfig::from_toml("[ui]\nnotify = 3").notify, "osc9");
    }

    #[test]
    fn ui_config_tolerates_unknown_keys_sections_and_garbage() {
        // The README contract: "unknown keys are tolerated so an older
        // file keeps working" — an unknown KEY rides along, an unknown
        // SECTION rides along, and even an unparseable file falls back to
        // the defaults instead of killing the console.
        let cfg = UiConfig::from_toml("[ui]\nfrobnicate = 1\nnotify = \"bell\"");
        assert_eq!(cfg.notify, "bell", "the known key still reads");
        let cfg = UiConfig::from_toml("[whatever]\nx = 1\n\n[ui]\nscrollback = 1200");
        assert_eq!(cfg.scrollback, 1200, "the unknown section rides along");
        let cfg = UiConfig::from_toml("not [ valid toml {{{");
        assert_eq!(cfg.notify, "osc9");
        assert_eq!(cfg.scrollback, 400, "garbage falls back to the defaults");
    }

    #[test]
    fn ui_config_out_of_range_values_keep_defaults() {
        // scrollback bounded (0..=200k), poll_ms bounded (250ms..=60s)
        assert_eq!(
            UiConfig::from_toml("[ui]\nscrollback = 999999").scrollback,
            400
        );
        assert_eq!(UiConfig::from_toml("[ui]\nscrollback = -5").scrollback, 400);
        assert_eq!(UiConfig::from_toml("[ui]\nscrollback = 0").scrollback, 0);
        assert_eq!(UiConfig::from_toml("[ui]\npoll_ms = 10").poll_ms, 1000);
        assert_eq!(UiConfig::from_toml("[ui]\npoll_ms = 999999").poll_ms, 1000);
        assert_eq!(UiConfig::from_toml("[ui]\npoll_ms = 250").poll_ms, 250);
    }

    #[test]
    fn ui_config_unknown_keys_are_tolerated() {
        // a newer drover reads an older file: unknown keys must not break it
        let cfg = UiConfig::from_toml("[ui]\nnotify = \"off\"\ncontext_lines = 5\n");
        assert_eq!(cfg.notify, "off");
    }

    #[test]
    fn ui_config_load_applies_cli_overrides_over_the_file() {
        let dir = std::env::temp_dir().join(format!("drover-uicfg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("config.toml"),
            "[ui]\nscrollback = 800\npoll_ms = 500\nnotify = \"bell\"\n",
        )
        .unwrap();
        // file only
        let cfg = UiConfig::load(&dir, None, None);
        assert_eq!(cfg.scrollback, 800);
        assert_eq!(cfg.poll_ms, 500);
        assert_eq!(cfg.notify, "bell");
        assert!(cfg
            .path
            .as_deref()
            .is_some_and(|p| p.ends_with("config.toml")));
        // CLI flags win
        let cfg = UiConfig::load(&dir, Some(1500), Some(2000));
        assert_eq!(cfg.scrollback, 1500);
        assert_eq!(cfg.poll_ms, 2000);
        assert_eq!(cfg.notify, "bell", "flags override only what they carry");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ui_config_load_without_file_applies_overrides_on_top_of_defaults() {
        let dir = std::env::temp_dir().join("drover-uicfg-override-only");
        let cfg = UiConfig::load(&dir, Some(90), Some(250));
        assert_eq!(cfg.scrollback, 90);
        assert_eq!(cfg.poll_ms, 250);
        assert_eq!(cfg.notify, "osc9");
        assert!(cfg.path.is_none());
    }

    #[test]
    fn web_config_defaults_are_loopback_without_token() {
        let cfg = WebConfig::default();
        assert_eq!(cfg.listen, "127.0.0.1:7788");
        assert_eq!(cfg.token, None, "default must not unlock wider binds");
    }

    #[test]
    fn web_config_reads_the_web_block_and_tolerates_the_rest() {
        let cfg = WebConfig::from_toml(
            "[ui]\nnotify = \"bell\"\n\n[web]\nlisten = \"0.0.0.0:7788\"\ntoken = \" s3cret \"\nfrobnicate = 1\n",
        );
        assert_eq!(cfg.listen, "0.0.0.0:7788");
        assert_eq!(
            cfg.token,
            Some("s3cret".into()),
            "token is trimmed but never mangled"
        );
    }

    #[test]
    fn web_config_invalid_and_empty_values_fall_back() {
        // Invalid type → default; empty token = NO token (must not unlock).
        let cfg = WebConfig::from_toml("[web]\nlisten = 3\ntoken = \"\"\n");
        assert_eq!(cfg.listen, "127.0.0.1:7788");
        assert_eq!(cfg.token, None);
        // Absent [web] entirely → defaults.
        assert_eq!(
            WebConfig::from_toml("[ui]\nnotify = \"off\"\n"),
            WebConfig::default()
        );
        // Broken toml → defaults.
        assert_eq!(WebConfig::from_toml("["), WebConfig::default());
    }

    #[test]
    fn web_config_load_overrides_win_and_empty_token_stays_tokenless() {
        let dir = std::env::temp_dir().join("drover-webcfg-load");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("config.toml"),
            "[web]\nlisten = \"127.0.0.1:9999\"\ntoken = \"file-token\"\n",
        )
        .unwrap();
        // File only
        let cfg = WebConfig::load(&dir, None, None);
        assert_eq!(cfg.listen, "127.0.0.1:9999");
        assert_eq!(cfg.token, Some("file-token".into()));
        // CLI flags win
        let cfg = WebConfig::load(&dir, Some("192.168.1.10:7788".into()), Some("cli".into()));
        assert_eq!(cfg.listen, "192.168.1.10:7788");
        assert_eq!(cfg.token, Some("cli".into()));
        // An explicitly empty --token is NO token (loopback guard stays on).
        let cfg = WebConfig::load(&dir, None, Some("".into()));
        assert_eq!(cfg.token, None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
