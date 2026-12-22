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
    ///
    /// An EMPTY value counts as absent, wherever it arrived from — flag or
    /// env. clap hands `DROVER_*` env values through verbatim (a set-but-empty
    /// `DROVER_ROOM` would otherwise ride past every default below and join
    /// room ""), so the law's home normalizes both carriers here.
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
        Self::resolve_with(
            |name| std::env::var(name).ok(),
            relay_url,
            room,
            token,
            id,
            name,
            tags,
            encryption_key,
            db_path,
        )
    }

    /// `resolve` over an injected env reader — the seam that makes the
    /// resolution law's truth table testable without mutating the process
    /// environment (tests run in parallel; `std::env::set_var` is global).
    #[allow(clippy::too_many_arguments)] // the same resolver, one reader wider
    fn resolve_with(
        env_var: impl Fn(&str) -> Option<String>,
        relay_url: Option<String>,
        room: Option<String>,
        token: Option<String>,
        id: Option<String>,
        name: Option<String>,
        tags: Option<Vec<String>>,
        encryption_key: Option<String>,
        db_path: Option<std::path::PathBuf>,
    ) -> Self {
        let empty_is_absent = |v: Option<String>| v.filter(|v| !v.is_empty());
        let env = |k: &str| env_var(&format!("DROVER_{k}")).filter(|v| !v.is_empty());
        let relay_url = empty_is_absent(relay_url)
            .or_else(|| env("RELAY"))
            .unwrap_or_else(|| DEFAULT_RELAY.to_string());
        let room = empty_is_absent(room)
            .or_else(|| env("ROOM"))
            .unwrap_or_else(|| "default".to_string());
        let token = empty_is_absent(token)
            .or_else(|| env("TOKEN"))
            .unwrap_or_default();
        let id = empty_is_absent(id)
            .or_else(|| env("ID"))
            .unwrap_or_else(|| format!("drover-{}", hostname_or("unknown")));
        let name = empty_is_absent(name)
            .or_else(|| env("NAME"))
            .unwrap_or_else(|| "drover".to_string());
        let tags = tags.map(|t| {
            let kept: Vec<String> = t.into_iter().filter(|s| !s.is_empty()).collect();
            kept
        });
        let tags = tags
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| vec!["orchestrator".to_string()]);
        let encryption_key = empty_is_absent(encryption_key)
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

    /// The identity's border law (wave 1291, the §5 ANSI class reaching the
    /// peer self-description; the whole self-description in 1293):
    /// `id`/`name`/`tags` announce to the WHOLE room and render as spans on
    /// every other console — sidebar rows, the hosts tree, the foreign
    /// needs-you section and its header shout, the journal's joined/left
    /// rows — and the machine's host word (`hostname`) rides the agent
    /// card's `host` line on the same road. The spine's split applies here
    /// too: our own words REFUSE at the border (foreign truth is cleaned
    /// at the wire intake instead — `peer::handle_frame`). A control byte
    /// in a rendered span is bytes to the terminal; the tag vocabulary
    /// `drover:` is the ENGINE's board words (`needs-you`, `parked`) — an
    /// operator tag that seized it would cry a false NEEDS YOU on every
    /// peer console. `None` = the identity is clean and rides.
    #[must_use]
    pub fn identity_error(&self) -> Option<String> {
        Self::identity_error_with(&self.id, &self.name, &hostname_or("unknown"), &self.tags)
    }

    /// The law's pure core over an injected hostname — the same seam the
    /// resolution law uses (`resolve_with`): the machine's host word reads
    /// the process environment, which a parallel test suite must not
    /// mutate, so the truth table runs over the injected word.
    #[must_use]
    fn identity_error_with(
        id: &str,
        name: &str,
        hostname: &str,
        tags: &[String],
    ) -> Option<String> {
        let one_clean_line = |label: &str, text: &str| {
            if text.chars().any(char::is_control) {
                Some(format!(
                    "identity {label} must be one clean line — control characters (escape/tab) ride every roster row in the room; pass operator text, not bytes"
                ))
            } else {
                None
            }
        };
        if let Some(why) = one_clean_line("id", id).or_else(|| one_clean_line("name", name)) {
            return Some(why);
        }
        // The host word is machine-derived, not a flag — the default id
        // embeds it (so a hostile hostname usually fails the id check
        // first), but an EXPLICIT clean --id leaves it riding alone. The
        // refusal is the honest move: there is no flag to override it, the
        // environment itself must be fixed.
        if let Some(mut why) = one_clean_line("hostname", hostname) {
            why.push_str(" — the host word rides the roster's cards; fix the HOSTNAME environment (or the machine's hostname) before joining");
            return Some(why);
        }
        for tag in tags {
            if let Some(why) = one_clean_line("tag", tag) {
                return Some(why);
            }
            if tag.starts_with(crate::needs_you::CONSOLE_TAG_PREFIX) {
                return Some(format!(
                    "tag {tag:?} rides the engine's vocabulary — the {prefix} prefix speaks the room's board words (needs-you/parked); operator tags choose another word",
                    prefix = crate::needs_you::CONSOLE_TAG_PREFIX
                ));
            }
        }
        None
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
/// A FLOOR, not a ceiling: the ask never rides below the frame already on
/// display — the wire's `history:0` answer carries the pane's full
/// scrollback (measured live, wave 1320), so a smaller ask would shrink
/// the reachable world (one PPage collapsed `[-1863 of 1863]` to
/// `[-37 of 387]` once).
pub const DEFAULT_SCROLLBACK: u32 = 400;

/// Default idle refresh cadence of the agent screen in ms (the console's
/// tick loop derives its `poll_ticks` from this); overridable via
/// `[ui] poll_ms` / `--poll-ms`, floor 250 ms.
pub const DEFAULT_POLL_MS: u64 = 1000;

/// README's promise, kept in code: `[ui]` values are CLAMPED to the sane
/// range — never silently ignored, never taken raw past the bound. The file,
/// the CLI flags and the live reload all clamp (the same numbers everywhere).
pub const SCROLLBACK_MIN: u32 = 0;
/// Upper bound for a scrolled screen read (`capture-pane -S -N`).
pub const SCROLLBACK_MAX: u32 = 200_000;
/// Below this a poll would hammer tmux on every tick.
pub const POLL_MIN_MS: u64 = 250;
/// Above this the screen stops feeling live.
pub const POLL_MAX_MS: u64 = 60_000;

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
    /// The file EXISTS but does not parse — the word it broke with. The
    /// honesty law (the 1116 class at the config mouth): defaults ride
    /// (a broken file must not take the console down), but every mouth
    /// (F4, the live-reload log, the toast) says so — silent defaults
    /// made the operator's edit vanish without a word. `None` = absent,
    /// empty, or parsed (per-key tolerance stays: unknown names and bad
    /// types keep their defaults BY DESIGN — a newer drover reads an
    /// older file).
    pub broken: Option<String>,
}

impl Default for UiConfig {
    fn default() -> Self {
        UiConfig {
            notify: "osc9".into(),
            scrollback: DEFAULT_SCROLLBACK,
            poll_ms: DEFAULT_POLL_MS,
            path: None,
            broken: None,
        }
    }
}

impl UiConfig {
    /// Safe `[ui]` values out of a config.toml body. Absent key or invalid
    /// type → `None` (caller keeps the default). Unknown key names are
    /// tolerated so a newer drover can read an older file.
    pub fn from_toml(text: &str) -> UiConfig {
        let mut cfg = UiConfig::default();
        let value = match toml::from_str::<toml::Value>(text) {
            Ok(v) => v,
            Err(e) => {
                // A non-empty body that does not parse IS the operator's
                // file dying — the word rides (`broken`) so the mouths can
                // speak it. An empty body is a bare file, not a broken one.
                if !text.trim().is_empty() {
                    let word = format!("{e}");
                    let mut cut: String = word.chars().take(160).collect();
                    if word.chars().count() > 160 {
                        cut.push('…');
                    }
                    cfg.broken = Some(cut);
                }
                return cfg;
            }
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
            cfg.scrollback = s.clamp(i64::from(SCROLLBACK_MIN), i64::from(SCROLLBACK_MAX)) as u32;
        }
        if let Some(p) = ui.get("poll_ms").and_then(toml::Value::as_integer) {
            cfg.poll_ms = p.clamp(POLL_MIN_MS as i64, POLL_MAX_MS as i64) as u64;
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
            cfg.scrollback = s.clamp(SCROLLBACK_MIN, SCROLLBACK_MAX);
        }
        if let Some(p) = poll_ms_override {
            cfg.poll_ms = p.clamp(POLL_MIN_MS, POLL_MAX_MS);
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

    // --- the identity's border law (1291): our words refuse at the boot -----

    /// A dirty identity refuses the boot with the why (the spine's split:
    /// our words refuse at the border, foreign truth is cleaned at the
    /// wire intake). Control bytes — ESC/tab/C1/DEL, newline included —
    /// would ride every roster row in the room and render as bytes on
    /// every peer console; an operator tag that seized the engine's
    /// `drover:` vocabulary would cry a false NEEDS YOU on the whole room.
    #[test]
    fn the_identity_border_refuses_bytes_and_engine_vocabulary() {
        let mk = |id: &str, name: &str, tags: Vec<String>| {
            Config::resolve(
                Some("wss://relay.example/".into()),
                Some("gpu".into()),
                Some("secret-token".into()),
                Some(id.into()),
                Some(name.into()),
                if tags.is_empty() { None } else { Some(tags) },
                None,
                None,
            )
        };
        // Clean identity rides: the law costs nothing honest.
        assert_eq!(mk("drover-a", "red console", vec![]).identity_error(), None);
        assert_eq!(
            mk("drover-a", "red console", vec!["ops".into()]).identity_error(),
            None
        );
        // Control bytes in the id — ESC, tab, newline, C1-CSI, DEL.
        for dirty in ["\u{1b}[31mred", "a\tb", "a\nb", "ev\u{9b}il", "a\u{7f}b"] {
            let why = mk(dirty, "ok-name", vec![])
                .identity_error()
                .expect("id refuses");
            assert!(
                why.contains("id") && why.contains("clean line"),
                "the why names the field: {why}"
            );
        }
        // The same law on the name.
        let why = mk("drover-a", "\u{1b}[31mred", vec![])
            .identity_error()
            .expect("name refuses");
        assert!(
            why.contains("name") && why.contains("clean line"),
            "the why names the field: {why}"
        );
        // Engine vocabulary is not operator words: a tag seizing `drover:`
        // would speak a false board word on every peer console.
        let why = mk("drover-a", "ok", vec!["drover:needs-you=99".into()])
            .identity_error()
            .expect("engine vocabulary refuses");
        assert!(
            why.contains("engine's vocabulary") && why.contains("drover:"),
            "the why names the seizure: {why}"
        );
        // And a dirty tag refuses too.
        assert!(mk("drover-a", "ok", vec!["a\u{1b}b".into()])
            .identity_error()
            .is_some());
        // The host word rides the law too (1293): an explicit clean --id
        // leaves a hostile HOSTNAME alone on the card — the boot refuses
        // it with a why that names the fix (the env, not a flag).
        let why = Config::identity_error_with("drover-a", "ok", "\u{1b}[31mred-h", &[])
            .expect("hostname refuses");
        assert!(
            why.contains("hostname") && why.contains("HOSTNAME environment"),
            "the why names the fix: {why}"
        );
        assert_eq!(
            Config::identity_error_with("drover-a", "ok", "red-h", &[]),
            None,
            "an honest host word passes"
        );
    }

    // --- the resolution law: flag > `DROVER_*` env > default, empty = absent ---

    /// The reader every law test hands `resolve_with`: the keys it knows win,
    /// everything else reads as unset.
    fn law_env<'a>(keys: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name: &str| {
            keys.iter()
                .find(|(k, _)| format!("DROVER_{k}") == name)
                .map(|(_, v)| (*v).to_string())
        }
    }

    #[test]
    fn a_flag_beats_the_env_for_every_room_key() {
        let cfg = Config::resolve_with(
            law_env(&[
                ("RELAY", "wss://env.example/"),
                ("ROOM", "env-room"),
                ("TOKEN", "env-tok"),
                ("ID", "env-id"),
                ("NAME", "env-name"),
                ("ENCRYPTION_KEY", "env-key"),
            ]),
            Some("wss://cli.example/".into()),
            Some("cli-room".into()),
            Some("cli-tok".into()),
            Some("cli-id".into()),
            Some("cli-name".into()),
            Some(vec!["ops".into()]),
            Some("cli-key".into()),
            None,
        );
        assert_eq!(cfg.relay_url, "wss://cli.example/");
        assert_eq!(cfg.room, "cli-room");
        assert_eq!(cfg.token, "cli-tok");
        assert_eq!(cfg.id, "cli-id");
        assert_eq!(cfg.name, "cli-name");
        assert_eq!(cfg.encryption_key.as_deref(), Some("cli-key"));
        assert_eq!(cfg.tags, vec!["ops"]);
    }

    #[test]
    fn the_env_fills_what_the_flag_leaves_unset() {
        let cfg = Config::resolve_with(
            law_env(&[
                ("RELAY", "wss://env.example/"),
                ("ROOM", "env-room"),
                ("TOKEN", "env-tok"),
                ("ID", "env-id"),
                ("NAME", "env-name"),
                ("ENCRYPTION_KEY", "env-key"),
            ]),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        );
        assert_eq!(cfg.relay_url, "wss://env.example/");
        assert_eq!(cfg.room, "env-room");
        assert_eq!(cfg.token, "env-tok");
        assert_eq!(cfg.id, "env-id");
        assert_eq!(cfg.name, "env-name");
        assert_eq!(cfg.encryption_key.as_deref(), Some("env-key"));
        assert_eq!(cfg.tags, vec!["orchestrator"]);
    }

    #[test]
    fn an_empty_value_counts_as_absent_flag_or_env() {
        // An explicit empty flag loses to the env, then to the default —
        // clap hands `DROVER_ROOM=""` through verbatim, and room "" joined
        // room "" live (the probe that caught this law's gap).
        let cfg = Config::resolve_with(
            law_env(&[("ROOM", ""), ("TOKEN", "")]),
            Some("wss://cli.example/".into()),
            Some(String::new()),
            Some(String::new()),
            None,
            None,
            None,
            None,
            None,
        );
        assert_eq!(cfg.room, "default");
        assert_eq!(cfg.token, "");
        let cfg = Config::resolve_with(
            law_env(&[("ROOM", ""), ("RELAY", "")]),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        );
        assert_eq!(cfg.relay_url, DEFAULT_RELAY);
        assert_eq!(cfg.room, "default");
    }

    #[test]
    fn an_empty_tag_entry_is_dropped_and_all_empty_tags_fall_to_the_default() {
        let cfg = Config::resolve_with(
            law_env(&[]),
            None,
            None,
            None,
            None,
            None,
            Some(vec!["ops".into(), String::new(), "ci".into()]),
            None,
            None,
        );
        assert_eq!(cfg.tags, vec!["ops", "ci"]);
        let cfg = Config::resolve_with(
            law_env(&[]),
            None,
            None,
            None,
            None,
            None,
            Some(vec![String::new()]),
            None,
            None,
        );
        assert_eq!(cfg.tags, vec!["orchestrator"]);
    }

    #[test]
    fn defaults_hold_when_neither_flag_nor_env_speaks() {
        let cfg =
            Config::resolve_with(law_env(&[]), None, None, None, None, None, None, None, None);
        assert_eq!(cfg.relay_url, DEFAULT_RELAY);
        assert_eq!(cfg.room, "default");
        assert_eq!(cfg.token, "");
        assert_eq!(cfg.id, format!("drover-{}", hostname_or("unknown")));
        assert_eq!(cfg.name, "drover");
        assert_eq!(cfg.tags, vec!["orchestrator"]);
        assert_eq!(cfg.encryption_key, None);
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

    /// The honesty law at the config mouth (the 1116 class): a file
    /// that EXISTS but does not parse keeps the console on defaults AND
    /// carries the word it broke with — the mouths (F4, the reload
    /// log/toast) say so. Silent defaults made the operator's edit
    /// vanish without a word. Empty text is a bare file, not a broken
    /// one; per-key tolerance stays (bad types keep defaults BY DESIGN).
    #[test]
    fn a_broken_config_file_speaks_its_breakage() {
        let broken = UiConfig::from_toml("not toml = = =");
        let word = broken.broken.as_deref().expect("the breakage word rides");
        assert!(
            !word.is_empty(),
            "the word names the TOML error, not a bare flag: {word}"
        );

        // Absent and bare files are not broken.
        assert!(UiConfig::from_toml("").broken.is_none());
        assert!(UiConfig::from_toml("[other]\nx = 1").broken.is_none());
        // Per-key tolerance stays: a parsed file with a bad value is
        // not a broken file.
        assert!(UiConfig::from_toml("[ui]\nnotify = \"loud\"")
            .broken
            .is_none());

        // load() carries the word through (the file path and the
        // breakage ride together).
        let dir = std::env::temp_dir().join("drover-broken-cfg-test");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.toml"), "not toml = = =").unwrap();
        let loaded = UiConfig::load(&dir, None, None);
        assert!(loaded.broken.is_some(), "the load carries the word");
        assert!(loaded.path.is_some(), "the path rides beside the word");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn ui_config_missing_section_or_file_are_defaults() {
        assert_eq!(UiConfig::from_toml(""), UiConfig::default());
        assert_eq!(UiConfig::from_toml("[other]\nx = 1"), UiConfig::default());
        let dir = std::env::temp_dir().join("drover-uicfg-nonexistent");
        assert_eq!(UiConfig::load(&dir, None, None), UiConfig::default());
        // A broken file's VALUES are defaults too — but the word rides
        // (`broken`), so this row keeps only the value contract; the
        // breakage word has its own pin (`a_broken_config_file_speaks_
        // its_breakage`). The old full-equality here pinned the silent
        // fallback BY NAME — the wave-1014 class, a pin asserting the lie.
        let broken = UiConfig::from_toml("not toml = = =");
        assert_eq!(broken.notify, UiConfig::default().notify);
        assert_eq!(broken.scrollback, UiConfig::default().scrollback);
        assert_eq!(broken.poll_ms, UiConfig::default().poll_ms);
        assert!(broken.broken.is_some());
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
    fn ui_config_out_of_range_values_clamp_to_the_bounds() {
        // README's promise: clamped, not ignored (scrollback 0..=200k,
        // poll_ms 250ms..=60s) — the value survives at the nearest bound,
        // so the user's intent (faster / slower / deeper) is honored.
        let cfg = UiConfig::from_toml("[ui]\nscrollback = 999999\npoll_ms = 99999");
        assert_eq!(cfg.scrollback, 200_000, "deep intent clamps to the cap");
        assert_eq!(cfg.poll_ms, 60_000, "slow intent clamps to the cap");
        let cfg = UiConfig::from_toml("[ui]\nscrollback = -5\npoll_ms = 10");
        assert_eq!(cfg.scrollback, 0, "negative clamps to the floor");
        assert_eq!(cfg.poll_ms, 250, "too-fast clamps to the floor");
        // The bounds themselves are legal and ride through.
        let cfg = UiConfig::from_toml("[ui]\nscrollback = 200000\npoll_ms = 60000");
        assert_eq!(cfg.scrollback, 200_000);
        assert_eq!(cfg.poll_ms, 60_000);
        let cfg = UiConfig::from_toml("[ui]\nscrollback = 0\npoll_ms = 250");
        assert_eq!(cfg.scrollback, 0);
        assert_eq!(cfg.poll_ms, 250);
    }

    #[test]
    fn ui_config_load_clamps_flag_overrides_too() {
        // The same promise for the flags: --scrollback-lines / --poll-ms
        // clamp like the file — one semantics everywhere (file, flags,
        // live reload — all ride load()).
        let dir = std::env::temp_dir().join("drover-uicfg-clamp-flags");
        let cfg = UiConfig::load(&dir, Some(999_999), Some(1));
        assert_eq!(cfg.scrollback, 200_000);
        assert_eq!(cfg.poll_ms, 250);
        // In-range flags ride through untouched.
        let cfg = UiConfig::load(&dir, Some(90), Some(700));
        assert_eq!(cfg.scrollback, 90);
        assert_eq!(cfg.poll_ms, 700);
        let _ = std::fs::remove_dir_all(&dir);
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
}
