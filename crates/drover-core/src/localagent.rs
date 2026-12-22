//! The local agent companion — drover's own `remote-agent` peer.
//!
//! Herdr's lesson: the environment is only a real environment when the LOCAL
//! machine is a first-class citizen. Drover is send-only; without a local
//! agent it can only watch others. With one, drover standalone is a complete
//! fleet: panes (`ra` tmux session), autonomous tasks, file ops — all on this
//! machine, all through the same relay room.
//!
//! The companion is drover-owned and isolated: its config lives under the
//! drover data dir (`<db dir>/local-agent/config/`) with `mode = bypass` (it
//! is drover's sandbox), its identity/data under the same root (stable
//! agent-id across drover restarts), and its room/token/relay come from the
//! same flags/env drover itself resolved. Drover kills it on exit and on
//! Ctrl-C; the child runs in its OWN process group (see [`spawn`]), so the
//! teardown reaches anything it spawned (an AI CLI mid-task) too.

use crate::board::SharedBoard;
use crate::config::Config;
use crate::store::Store;
use anyhow::{bail, Context, Result};
use std::path::PathBuf;
use std::process::{Child, Command as StdCommand, Stdio};
use std::sync::Mutex;

/// A spawned local agent. Kill happens in [`Drop`] AND explicitly (Ctrl-C
/// exits without unwinding `main`, so the signal handler calls
/// [`LocalAgent::kill`] first). The identity fields are the join-watch's
/// words: which binary actually got picked (path + its own `--version`)
/// and the pinned agent id the roster must show — `name` is not enough
/// (an old zombie named `local` would pass; the id cannot).
pub struct LocalAgent {
    child: Mutex<Option<Child>>,
    /// The companion's pinned identity (`id` in its config.toml).
    pub agent_id: String,
    /// Where it came from: `<path> (<version word>)` — the operator
    /// should never have to guess which remote-agent got picked.
    pub bin_label: String,
    pub pid: u32,
}

/// Where the companion's isolated world lives: `<db dir>/local-agent/`.
#[must_use]
pub fn isolate_dir(cfg: &Config) -> PathBuf {
    cfg.db_path
        .parent()
        .map(std::path::Path::to_path_buf)
        .unwrap_or_default()
        .join("local-agent")
}

/// Resolve the runner command for autonomous tasks on the local host:
/// the first of opencode / claude / codex on PATH, shell-split into argv.
/// `None` when nothing detectable: the agent still runs (panes, exec), just
/// without autonomous AI tasks.
///
/// opencode gets a stdin-null wrapper: `opencode run` reads stdin to EOF
/// before starting, and the agent hands runners a (held-open) pipe for
/// `send_input` — that combination hangs the task forever. Redirecting the
/// wrapper's stdin from /dev/null makes opencode start immediately (its
/// prompt rides argv). `send_input` won't reach an opencode task — acceptable
/// for the local companion (follow-ups are the point, not mid-flight input).
pub fn detect_runner() -> Option<Vec<String>> {
    let which = |bin: &str| {
        StdCommand::new("sh")
            .arg("-c")
            .arg(format!("command -v {bin}"))
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            .ok()
            .as_ref()
            .is_some_and(|o| o.status.success())
    };
    if which("opencode") {
        return Some(vec![
            "bash".into(),
            "-c".into(),
            opencode_runner_script(),
            "drover".into(),
        ]);
    }
    let pick = if which("claude") {
        "claude -p"
    } else if which("codex") {
        "codex exec"
    } else {
        return None;
    };
    // `claude -p` / `codex exec` take the prompt as a plain argv element —
    // no shell involved, so the agent's appended prompt lands where it must.
    Some(pick.split_whitespace().map(str::to_string).collect())
}

/// The opencode wrapper's `-c` script (see `detect_runner` for the stdin
/// and `$0` contracts).
///
/// Beyond closing stdin and riding the prompt through `"$@"`, the script
/// carries the PICKED MODEL: the console's model hand (`m`, the
/// `writes → <path>` frame) writes `$XDG_CONFIG_HOME/opencode/opencode.json`
/// in the companion's isolate — but opencode itself resolves its config from
/// the home dotdir and IGNORES `XDG_CONFIG_HOME` (live-proven: with the env
/// set, `opencode debug config` still names `~/.config/opencode/...`, and a
/// run kept the home model). Without this leg the pick was a placebo: the
/// file was written, every run kept the home config's model. Reading the
/// isolate at RUN time (not baked at spawn) means a mid-session switch
/// lands on the very next task — no respawn needed. An unreadable or
/// model-less file falls back to the bare run (the home config's default,
/// the honest old behavior).
///
/// The parse captures the value of the key named exactly `model` (a nested
/// `small_model` carries no opening quote before `model`, so it cannot
/// match; the first match wins via `head -n1`) — the set tool writes one
/// flat object, pretty or compact; a foreign file yields nothing and the
/// fallback keeps the run honest.
#[must_use]
pub fn opencode_runner_script() -> String {
    r#"exec 0</dev/null; M=$(sed -n 's/.*"model"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$XDG_CONFIG_HOME/opencode/opencode.json" 2>/dev/null | head -n1); if [ -n "$M" ]; then exec opencode run --model "$M" -- "$@"; else exec opencode run -- "$@"; fi"#.into()
}

/// Build the companion's `remote-agent run` command with drover's secrets.
///
/// The room token travels as the `REMOTE_AGENTS_TOKEN` env var (which
/// `remote-agent run` layers over the config: CLI flag > env > config.toml),
/// NEVER on argv — argv is world-readable in `ps -eo args` on a multi-user
/// box, and the token is the room's only gate (relay-enforced minimum
/// length, `--min-token-len 32`). `--relay`/`--room` stay as explicit flags:
/// they are not secrets, and flag-wins-over-env keeps a stray
/// `REMOTE_AGENTS_RELAY` in the environment from rerouting the companion
/// away from drover's room.
fn build_companion_cmd(bin: &std::path::Path, cfg: &Config) -> StdCommand {
    let mut cmd = StdCommand::new(bin);
    cmd.args([
        "run",
        "--relay",
        &cfg.relay_url,
        "--room",
        &cfg.room,
        "--name",
        "local",
        "--tags",
        "drover,local",
    ])
    .env("REMOTE_AGENTS_TOKEN", &cfg.token);
    cmd
}

/// The companion's env ISOLATION from the operator's desktop (the §5
/// invariant, formerly living only in this spawn's comment):
///
/// - `XDG_CONFIG_HOME` → the isolate config root: the companion's identity
///   (`id = …` in its config.toml) is pinned there, so it never evicts
///   (nor is evicted by) the user's own agent on this host.
/// - `XDG_DATA_HOME` deliberately NOT overridden — the runner (opencode)
///   keeps its login (~/.local/share/opencode/auth.json) so autonomous
///   tasks authenticate. The agent's own identity lives in the config dir
///   (stable agent-id); task state in ~/.local/share/remote-agents (shared
///   machine-wide, same as any other agent on this box). "Not overridden"
///   means NEITHER set NOR removed: whatever drover's own environment
///   carries is exactly what the runner sees.
/// - TMUX isolation: panes (`ra` session) must NOT land on the user's
///   tmux server — under a tmux-launched drover, `tmux new-session -d`
///   would attach to THAT server (drover itself shows up as a pane!).
///   Point the companion at its own socket dir so `tmux` (and the `ra`
///   session) lives on a private server.
///
/// Pure (no spawn): the guard test pins the whole contract on a bare
/// Command — guard: `the_companion_env_isolation_is_pinned`.
fn isolate_companion_env(cmd: &mut StdCommand, dir: &std::path::Path) {
    cmd.env("XDG_CONFIG_HOME", dir.join("config"))
        .env_remove("TMUX")
        .env_remove("TMUX_PANE")
        .env("TMUX_TMPDIR", dir.join("tmux").to_str().unwrap_or("/tmp"));
}

/// Find the `remote-agent` binary: `DROVER_REMOTE_AGENT_BIN` (explicit
/// override), then PATH, then the cargo bin dir. Every candidate is
/// verified: `--version` must print `remote-agent <semver>` with a recent
/// enough protocol (relay auth needs ≥ 0.1.0). An ancient binary silently
/// fails auth with "websocket error during auth" — this check turns that
/// into a loud skip instead. Returns the path AND the version word: the
/// spawn line names the binary, so "which remote-agent got picked" is
/// never a guess. The check is a FORMAT probe, not a promise — a binary
/// can pass it and still never join (the join-watch owns that truth).
fn find_binary() -> Result<(PathBuf, String)> {
    let candidates: Vec<PathBuf> = {
        let mut v = Vec::new();
        if let Ok(p) = std::env::var("DROVER_REMOTE_AGENT_BIN") {
            if !p.is_empty() {
                v.push(PathBuf::from(p));
            }
        }
        v.push(PathBuf::from("remote-agent"));
        v.push(PathBuf::from("remote-agents"));
        let home = std::env::var("HOME").unwrap_or_default();
        v.push(PathBuf::from(format!("{home}/.cargo/bin/remote-agent")));
        v
    };
    for c in &candidates {
        let exists = StdCommand::new("sh")
            .arg("-c")
            .arg(format!("command -v {c:?} >/dev/null 2>&1"))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !exists {
            continue;
        }
        // Verify the binary speaks a current protocol: --version must print
        // `remote-agent x.y.z` with x ≥ 0.1. (A pre-0.1 binary has no
        // --version at all and fails relay auth with a cryptic WS error.)
        let out = StdCommand::new("sh")
            .arg("-c")
            .arg(format!("{c:?} --version"))
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output();
        let version = out
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
        if version
            .as_ref()
            .is_some_and(|s| s.starts_with("remote-agent 0."))
        {
            return Ok((c.clone(), version.unwrap_or_default()));
        }
        tracing::warn!(
            "drover: {c:?} found but not a current remote-agent (no `--version`) — skipping"
        );
    }
    bail!("no current remote-agent found (set DROVER_REMOTE_AGENT_BIN or install: npm i -g remote-agents) — pass --no-local-agent to run drover alone")
}

/// Spawn the local agent companion. `Ok(None)` (with a warning logged) when
/// the binary can't be found — drover continues without it.
pub fn spawn(
    cfg: &Config,
    runner: Option<&str>,
    no_local: bool,
    ledger: Option<&Store>,
) -> Result<Option<LocalAgent>> {
    spawn_inner(cfg, runner, false, no_local, ledger)
}

/// The respawn-watch's spawn: the same companion, the same identity —
/// but QUIET. The boot `println!` owns pre-TUI stdout; a respawn happens
/// mid-session, when the console owns the terminal — a raw print there
/// would eat a frame.
fn spawn_quiet(
    cfg: &Config,
    runner: Option<&str>,
    ledger: Option<&Store>,
) -> Result<Option<LocalAgent>> {
    spawn_inner(cfg, runner, true, false, ledger)
}

fn spawn_inner(
    cfg: &Config,
    runner: Option<&str>,
    quiet: bool,
    no_local: bool,
    ledger: Option<&Store>,
) -> Result<Option<LocalAgent>> {
    // The reaper goes FIRST (BACKLOG #72, our half): the previous boot's
    // orphan must not hold the pinned identity while the fresh companion
    // joins — the relay's dedup would hide the twin and dispatches would
    // land on the corpse (the live 1310 lesson). Every verdict speaks.
    if let Some(store) = ledger {
        for word in crate::reaper::reap_previous(store) {
            if !quiet {
                println!("local agent: {word}");
            }
            tracing::warn!("drover: local agent: {word}");
        }
    }
    if no_local {
        return Ok(None);
    }
    // The companion only makes sense against a real room with a token.
    if cfg.token.is_empty() {
        tracing::warn!("drover: no room token — local agent disabled (pass --token)");
        return Ok(None);
    }
    let (bin, version) = match find_binary() {
        Ok(found) => found,
        Err(e) => {
            tracing::warn!("drover: local agent disabled: {e}");
            return Ok(None);
        }
    };
    let bin_label = companion_label(&bin, &version);

    // Isolated CONFIG (XDG_CONFIG_HOME → drover data dir): the companion's
    // identity is pinned here (`id = …` wins over the machine-wide
    // ~/.local/share/remote-agents/agent-id, so it never collides with the
    // user's own agent on this box) and `mode = bypass` is drover's sandbox.
    //
    // DATA stays in the USER's real dirs (~/.local/share): the runner
    // (opencode/claude) keeps its login, and the machine-wide mode file
    // (~/.local/share/remote-agents/mode) applies — on a drover host that
    // file is normally `bypass` too, matching the sandbox intent.
    let dir = isolate_dir(cfg);
    let config_root = dir.join("config");
    let config_dir = config_root.join("remote-agents");
    std::fs::create_dir_all(&config_dir).context("create local-agent config dir")?;

    let argv = runner.map_or_else(
        || detect_runner().unwrap_or_default(),
        |s| s.split_whitespace().map(str::to_string).collect::<Vec<_>>(),
    );
    let runner_toml = if argv.is_empty() {
        tracing::warn!(
            "drover: local agent has no AI runner (opencode/claude/codex not found) — panes and exec only"
        );
        String::new()
    } else {
        let items: Vec<String> = argv.iter().map(|a| format!("{a:?}")).collect();
        format!(
            "\n[autonomous]\nrunner = [{}]\ntimeout = 7200\n",
            items.join(", ")
        )
    };
    // Pin a STABLE unique identity (per drover data dir): explicit id in
    // config.toml always wins over the machine agent-id, so the companion
    // never evicts (nor is evicted by) the user's own agent on this host.
    // The respawn watch re-runs this whole spawn — the SAME file is the
    // contract that a respawned companion comes back as the SAME peer.
    let agent_id = read_or_create_agent_id(&dir);
    let config_toml = companion_config_toml(&agent_id, &runner_toml, cfg.encryption_key.as_deref());
    std::fs::write(config_dir.join("config.toml"), config_toml)
        .context("write local-agent config")?;
    std::fs::create_dir_all(dir.join("tmux")).context("create local-agent tmux dir")?;

    let log_path = dir.join("agent.log");
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .context("open local-agent log")?;

    let mut cmd = build_companion_cmd(&bin, cfg);
    isolate_companion_env(&mut cmd, &dir);
    cmd.env(
        "RUST_LOG",
        std::env::var("RUST_LOG").unwrap_or_else(|_| "warn".into()),
    )
    .stdout(log.try_clone().context("dup local-agent log")?)
    .stderr(log)
    .stdin(Stdio::null());
    // Own process group: terminal ^C / our group-kill reach the child AND
    // everything it spawned (runners), never drover itself.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let child = cmd.spawn().context("spawn local agent")?;
    let pid = child.id();
    // The spawn ledger (BACKLOG #72, our half): the next boot's reaper
    // reads this row — hygiene must never break a boot, failures warn.
    if let Some(store) = ledger {
        crate::reaper::record_spawn(store, crate::reaper::COMPANION, pid);
    }
    // The honest identity line: which binary got picked (the version
    // FORMAT probe can pass a zombie — the join-watch owns the join
    // truth, this line owns the "what am I even running" truth).
    if !quiet {
        println!(
            "local agent: pid {pid} as 'local' — binary {bin_label} (joining the room; dispatches wait for the join)"
        );
    }
    tracing::info!("drover: local agent companion spawned (pid {pid}, binary {bin_label})");
    Ok(Some(LocalAgent {
        child: Mutex::new(Some(child)),
        agent_id,
        bin_label,
        pid,
    }))
}

/// The companion's identity word: `<path> (<version>)` — pure so the
/// tests can pin the shape the join-watch and the spawn line speak.
#[must_use]
pub fn companion_label(bin: &std::path::Path, version: &str) -> String {
    format!("{} ({version})", bin.display())
}

/// Pin a STABLE unique identity for the companion (per drover data dir).
/// Pure-ish file helper so the pin can prove the respawn contract: two
/// calls — the SAME id (a respawned companion comes back as the same
/// peer; it never evicts, nor is evicted by, the user's own agent).
/// The companion's `config.toml` — drover OWNS this file (the identity
/// pin's home). `encryption_key` rides here when the boot carries the E2E
/// override: the console's peer derives its cipher from
/// [`crate::config::Config::cipher`], and the agent's ONLY surface for the
/// same override is its own config.toml — the protocol reads no env and
/// takes no flag for the key (`apply_env` handles RELAY/ROOM/TOKEN/NAME
/// only). A companion left token-derived while the console uses the
/// override SPLITS the room's ciphers: every local dispatch dies in
/// decrypt, the documented `--encryption-key` flag silently breaking the
/// console's own local leg (found live, wave 1280). The key rides this
/// drover-owned file in the isolate — never argv, the token's `ps` law.
/// An empty override cannot reach here: resolve's empty-is-absent filter
/// (the config-resolution law) already made it `None`.
fn companion_config_toml(
    agent_id: &str,
    runner_toml: &str,
    encryption_key: Option<&str>,
) -> String {
    let key_line = encryption_key
        .map(|k| format!("encryption_key = {k:?}\n"))
        .unwrap_or_default();
    format!(
        "# drover local-agent companion (drover owns this file)\nid = {agent_id:?}\nname = \"local\"\n\n[security]\nmode = \"bypass\"\n{key_line}{runner_toml}"
    )
}

fn read_or_create_agent_id(dir: &std::path::Path) -> String {
    let id_file = dir.join("agent-id");
    std::fs::read_to_string(&id_file)
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            let id = uuid::Uuid::new_v4().to_string();
            let _ = std::fs::write(&id_file, &id);
            id
        })
}

/// How long the join-watch waits before saying the companion never
/// showed up, and how long it keeps watching for a late join after the
/// word. The healthy companion joins in single-digit seconds; a zombie
/// (a stale `remote-agent` that passed the version probe) never joins —
/// before this watch its only symptom was dispatch's distant
/// "No matching agents found".
pub const COMPANION_JOIN_GRACE_MS: u64 = 15_000;
pub const COMPANION_WATCH_MAX_MS: u64 = 60_000;

/// The join-watch's one-step decision — pure, so the semantics are pinned
/// by tests: quiet before the grace; ONE loud warn at the grace naming
/// the fix; a late join after the warn gets its honest "late" word; once
/// settled (joined), everything is quiet — a later roster drop is the
/// peer-left story, not this watch's.
#[derive(Default)]
pub struct JoinWatch {
    warned: bool,
    settled: bool,
}

/// What one watch step says. `Warn` carries the fix hint (the label and
/// pid ride the log line, not the enum).
#[derive(Debug, PartialEq, Eq)]
pub enum WatchWord {
    Quiet,
    Warn,
    Late(u64),
}

impl JoinWatch {
    #[must_use]
    pub fn step(&mut self, joined: bool, elapsed_ms: u64) -> WatchWord {
        if joined {
            if self.settled {
                return WatchWord::Quiet;
            }
            self.settled = true;
            return if self.warned {
                WatchWord::Late(elapsed_ms)
            } else {
                WatchWord::Quiet
            };
        }
        if self.settled {
            // Joined once, then left: the roster-drop is the peer-left
            // story (the engine's journal carries it) — not ours.
            return WatchWord::Quiet;
        }
        if !self.warned && elapsed_ms >= COMPANION_JOIN_GRACE_MS {
            self.warned = true;
            return WatchWord::Warn;
        }
        WatchWord::Quiet
    }

    #[must_use]
    pub fn settled(&self) -> bool {
        self.settled
    }

    #[must_use]
    pub fn warned(&self) -> bool {
        self.warned
    }
}

/// Watch the roster for the companion's pinned id and say the truth the
/// spawn line can't know yet: a zombie binary passes the version probe,
/// prints nothing, joins nobody — and dispatch's "No matching agents
/// found" names the symptom miles from the cause. One future, own words,
/// gone when the companion settles or the window closes (never outlives
/// drover — it ends with the loop, like the 656 contract). The CALLER
/// spawns it with its own runtime (the console is inside tokio::main;
/// the app drives tauri::async_runtime from its setup).
pub async fn join_watch(board: SharedBoard, agent_id: String, label: String, pid: u32) {
    let mut watch = JoinWatch::default();
    let started = std::time::Instant::now();
    loop {
        tokio::time::sleep(std::time::Duration::from_millis(1000)).await;
        let elapsed = started.elapsed().as_millis() as u64;
        let joined = board.read().await.agents.iter().any(|a| a.id == agent_id);
        match watch.step(joined, elapsed) {
            WatchWord::Quiet => {}
            WatchWord::Warn => tracing::warn!(
                "drover: local companion (pid {pid}, binary {label}) has not joined the room in {}s — dispatches to 'local' will fail with 'No matching agents found'; set DROVER_REMOTE_AGENT_BIN to a current remote-agent",
                COMPANION_JOIN_GRACE_MS / 1000
            ),
            WatchWord::Late(ms) => {
                tracing::info!("drover: local companion joined the room (late, {}s)", ms / 1000);
            }
        }
        if watch.settled() || elapsed >= COMPANION_WATCH_MAX_MS {
            break;
        }
    }
}

// --- the respawn watch ------------------------------------------------------

/// Crash-fuse window: three deaths inside ten minutes is a companion
/// that cannot live here (bad binary, hostile env) — respawn would burn
/// CPU forever and flood the journal. The fuse is per drover-run.
pub const RESPAWN_WINDOW_MS: u64 = 10 * 60_000;
pub const RESPAWN_MAX_CRASHES: usize = 3;

/// The one-step fuse: a crash inside the window counts, an old one
/// falls out; the (MAX)-th crash inside the window says NO. Pure, pinned.
struct RespawnFuse {
    crashes: std::collections::VecDeque<u64>,
}

impl RespawnFuse {
    fn push(&mut self, now: u64) -> bool {
        while self
            .crashes
            .front()
            .is_some_and(|t| now.saturating_sub(*t) > RESPAWN_WINDOW_MS)
        {
            self.crashes.pop_front();
        }
        self.crashes.push_back(now);
        // The third crash inside the window is the last straw: TWO free
        // respawns, then the watch speaks the fused word and stops.
        self.crashes.len() < RESPAWN_MAX_CRASHES
    }
}

/// The journal's words (pure, pinned — the operator reads these in F3).
fn respawn_exit_line(pid: u32, why: &str) -> String {
    format!("local agent died (pid {pid}, {why}) — respawning")
}

fn respawn_fused_line(crashes: usize) -> String {
    format!(
        "companion keeps dying ({crashes} crashes in {} min) — no more respawns; restart drover to bring it back",
        RESPAWN_WINDOW_MS / 60_000
    )
}

fn respawn_failed_line(err: &str) -> String {
    format!("local agent respawn failed: {err} — no more respawns")
}

/// One journal line, straight onto the board's journal (newest-first,
/// the [`crate::board::merge_journal`] keeps existing rows on publish —
/// the line survives every tick).
async fn journal_line(board: &crate::board::SharedBoard, line: String) {
    let mut b = board.write().await;
    // Same law as the peer's push (board::distinct_t): two companion lines
    // in one millisecond are two rows, not one.
    let t = crate::board::distinct_t(b.journal.iter(), Some("local"), &line, crate::now_ms());
    b.journal.insert(
        0,
        crate::board::JournalLine {
            t,
            agent: Some("local".into()),
            line,
        },
    );
}

/// Keep the companion ALIVE for the whole session: on child exit, speak
/// once in the journal, respawn the SAME identity (the id-file contract)
/// and re-arm the boot join-watch for the new pid. Any exit respawns —
/// a crash, a signal, a kill: the console's off-switch is `--no-local`,
/// not killing a child; the fuse is the honesty for a companion that
/// cannot live here. The lock windows are micro (try_wait is non-
/// blocking, no await inside) — a concurrent teardown `kill()` either
/// wins the child (None → this tick skips) or lands after the respawn
/// and kills the CURRENT child.
///
/// The `stop` word is the teardown's hand raised BEFORE it kills: the
/// console fires it in its teardown, the app's `RunEvent::Exit` fires it
/// (the 656 contract — a dying drover must not bring the companion back,
/// and a respawn that already spawned must hand its fresh child to the
/// killer, not arm it into a corpse).
pub async fn respawn_watch(
    cfg: crate::config::Config,
    runner: Option<String>,
    agent: std::sync::Arc<LocalAgent>,
    board: crate::board::SharedBoard,
    stop: tokio::sync::watch::Receiver<bool>,
    ledger: Option<std::sync::Arc<Store>>,
) {
    let mut fuse = RespawnFuse {
        crashes: std::collections::VecDeque::new(),
    };
    let mut stopped = stop;
    loop {
        if *stopped.borrow() {
            return; // teardown already raised its hand — never respawn now
        }
        tokio::select! {
            _ = tokio::time::sleep(std::time::Duration::from_millis(2000)) => {}
            _ = stopped.changed() => {
                // The teardown fired mid-tick: stand down — the child is
                // the killer's business from here on.
                return;
            }
        }
        let dead = {
            let mut g = agent.child_slot();
            match g.as_mut() {
                None => None, // teardown took it — drover is exiting
                Some(child) => match child.try_wait() {
                    Ok(None) => None, // alive
                    Ok(Some(status)) => g.take().map(|c| (c.id(), status.to_string())),
                    Err(e) => {
                        tracing::warn!("drover: local agent try_wait: {e}");
                        None
                    }
                },
            }
        };
        let Some((pid, why)) = dead else { continue };
        let line = respawn_exit_line(pid, &why);
        tracing::warn!("drover: {line}");
        journal_line(&board, line).await;
        if !fuse.push(crate::now_ms()) {
            let line = respawn_fused_line(RESPAWN_MAX_CRASHES);
            tracing::warn!("drover: {line}");
            journal_line(&board, line).await;
            return;
        }
        match spawn_quiet(&cfg, runner.as_deref(), ledger.as_deref()) {
            Ok(Some(fresh)) => {
                // The mid-teardown race: the stop may have fired while the
                // fresh companion was spawning — a dying app must not gain
                // a child. Kill the fresh one; the teardown's own kill is
                // a no-op on the already-taken slot.
                if *stopped.borrow() {
                    fresh.kill();
                    return;
                }
                let pid = fresh.pid;
                let child = fresh.child_slot().take();
                if let Some(child) = child {
                    *agent.child_slot() = Some(child);
                }
                tokio::spawn(join_watch(
                    board.clone(),
                    agent.agent_id.clone(),
                    agent.bin_label.clone(),
                    pid,
                ));
            }
            Ok(None) => {
                let line = respawn_failed_line("no companion possible here");
                tracing::warn!("drover: {line}");
                journal_line(&board, line).await;
                return;
            }
            Err(e) => {
                let line = respawn_failed_line(&format!("{e:#}"));
                tracing::warn!("drover: {line}");
                journal_line(&board, line).await;
                return;
            }
        }
    }
}

impl LocalAgent {
    /// The hand on the companion's process slot, poison-recovering on
    /// purpose (the 0.13 store lesson applied to the companion): a panic
    /// UNDER this lock poisons the mutex, and a bare `.unwrap()` on every
    /// later call would cascade that one panic into the respawn watch AND
    /// into `kill` — the orphan-prevention path — leaving the companion
    /// running past its own teardown. Taking the poisoned guard back is
    /// honest here: the slot is a plain `Option<Child>` (no partial state
    /// to roll back), a taken slot makes `kill` an honest no-op, and the
    /// next `try_wait`/`kill` speaks for itself. Guard: `0.14` poison test.
    fn child_slot(&self) -> std::sync::MutexGuard<'_, Option<Child>> {
        self.child.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Kill the companion's whole process group (its children included).
    /// `kill -TERM -<pid>` (negative = pgid — we set it in [`spawn`]).
    pub fn kill(&self) {
        if let Some(mut child) = self.child_slot().take() {
            let pid = child.id();
            #[cfg(unix)]
            {
                // Own process group (process_group(0) at spawn): the group
                // id == pid — the group TERM reaches the companion AND its
                // spawns. NB: dash's kill builtin REJECTS `kill -TERM -- -pid`
                // ("Illegal number: -") — the working spell is without `--`;
                // the direct child.kill() below only ever covered the
                // companion itself, the group hand covers its spawns too.
                let _ = StdCommand::new("sh")
                    .arg("-c")
                    .arg(format!("kill -TERM -{pid} 2>/dev/null"))
                    .status();
            }
            let _ = child.kill();
            let _ = child.wait();
            tracing::info!("drover: local agent companion (pid {pid}) stopped");
        }
    }
}

impl Drop for LocalAgent {
    fn drop(&mut self) {
        self.kill();
    }
}

#[cfg(test)]
mod teardown_tests {
    use super::*;

    /// The orphan-prevention contract (the session's stray-companion
    /// lesson: a killed console must not leave its companion running):
    /// dropping the LocalAgent TERMs the whole process GROUP — the group
    /// kill reaches the companion and its direct spawns. Constructed
    /// DIRECTLY (spawn() returns immediately — no join wait), with the
    /// same process-group setup the real spawn uses.
    ///
    /// NB: the fake must `exec` the sleeper — a bash that BACKGROUNDS a
    /// child puts it in a separate process group (observed live), and the
    /// group kill would then miss the grandchild. The production
    /// companion spawns its runners directly (same group) — the contract
    /// holds for it.
    #[test]
    fn drop_kills_the_whole_companion_process_group() {
        // The sleep duration embeds THIS run's tag — the alive-check must
        // never match older runs' stray sleeps.
        let tag = format!(
            "{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        // The fake companion is `bash -c` (NOT a written script file):
        // writing a file and exec'ing it right away races ETXTBSY under
        // parallel test load — another test's forked child can still hold
        // an inherited copy of the write-fd at the exec moment (waves
        // 368/467: the flake that took two sightings to name).
        let mut cmd = std::process::Command::new("bash");
        cmd.args(["-c", &format!("exec sleep {tag}")]);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0); // the same setpgid the real spawn uses
        }
        cmd // NULL the stdio: the exec'd sleep would otherwise hold the
            // test's stdout pipe open and cargo would wait forever.
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        let child = cmd.spawn().expect("the fake companion spawns");
        let child_pid = child.id().to_string();

        let agent = LocalAgent {
            child: Mutex::new(Some(child)),
            agent_id: "watch-test-id".into(),
            bin_label: "/bin/true (remote-agent 9.9.9)".into(),
            pid: child_pid.parse().unwrap_or(0),
        };
        let bash_alive = |pid: &str| -> bool {
            std::process::Command::new("kill")
                .args(["-0", pid])
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        };
        let sleep_alive = |tag: &str| -> bool {
            std::process::Command::new("pgrep")
                .args(["-f", &format!("sleep {tag}")])
                .output()
                .map(|o| !o.stdout.is_empty())
                .unwrap_or(false)
        };
        assert!(bash_alive(&child_pid), "the companion spawned");

        // The teardown: the Drop TERMs the whole group.
        drop(agent);
        let mut gone = false;
        for _ in 0..80 {
            let a1 = bash_alive(&child_pid);
            let a2 = sleep_alive(&tag);
            if !a1 && !a2 {
                gone = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(gone, "the whole process group died with the drop");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    #[test]
    fn runner_detects_an_installed_cli_or_none() {
        // On this machine at least one of opencode/claude/codex exists — but
        // the function must not panic either way. opencode resolves to the
        // stdin-null wrapper (3 argv words, the last with spaces); the
        // others to plain argv words.
        let r = detect_runner();
        if let Some(argv) = r {
            assert!(argv.len() >= 2, "runner needs at least a bin + arg");
            assert!(!argv[0].is_empty());
            if argv[1] == "-c" {
                // the wrapper: the -c payload may contain spaces (it is one
                // shell line), must close stdin for opencode, and MUST route
                // the appended prompt through "$@" — with `bash -c SCRIPT
                // ARG` the first ARG is $0, so without the placeholder the
                // prompt vanished and opencode answered "You must provide a
                // message".
                assert_eq!(argv.len(), 4, "wrapper is bash -c <line> <argv0>");
                assert!(
                    argv[2].contains("0</dev/null"),
                    "closes the held-open stdin pipe"
                );
                assert!(argv[2].contains("opencode"));
                assert!(
                    argv[2].contains("\"$@\""),
                    "prompt must ride \"$@\", not become $0"
                );
                assert_eq!(argv[3], "drover", "the $0 placeholder");
            } else {
                assert!(argv.iter().all(|a| !a.contains(char::is_whitespace)));
            }
        }
    }

    #[test]
    fn the_picked_model_rides_the_run() {
        // The console's model hand (m, `writes → <path>`) writes the isolate
        // config — but opencode reads its config from the home dotdir and
        // IGNORES XDG_CONFIG_HOME (wave-1037 live find: a set model never
        // reached a run; every follow-up kept the home config's model). The
        // runner script is the bridge: it reads the isolate at RUN time and
        // passes the pick as --model.
        let s = opencode_runner_script();
        assert!(
            s.contains("\"$XDG_CONFIG_HOME/opencode/opencode.json\""),
            "reads the isolate config the picker writes: {s}"
        );
        assert!(
            s.contains("--model \"$M\""),
            "a non-empty pick rides --model: {s}"
        );
        assert!(
            s.contains("else exec opencode run -- \"$@\""),
            "no pick → the bare run (the honest old behavior): {s}"
        );
        // The §5 contracts survive the new preamble: stdin is closed (the
        // held-open pipe must not hang the run) and the prompt rides "$@".
        assert!(s.starts_with("exec 0</dev/null; "), "stdin first: {s}");
        assert_eq!(s.matches("0</dev/null").count(), 1);
        assert_eq!(s.matches("\"$@\"").count(), 2, "both branches ride \"$@\"");
    }

    #[test]
    fn the_detected_wrapper_carries_the_model_bridge() {
        // On a machine with opencode the detected runner is the wrapper —
        // the same script the pure test pins, with the $0 pin intact.
        if let Some(argv) = detect_runner() {
            if argv[1] == "-c" {
                assert_eq!(argv[2], opencode_runner_script());
                assert_eq!(argv[3], "drover", "the $0 placeholder");
            }
        }
    }

    #[test]
    fn the_model_pick_line_parses_the_real_file_shape() {
        // The sed line inside the script, exercised against the shapes the
        // set tool actually writes (pretty and compact single-key JSON)
        // plus the traps: another key first (`small_model` carries no
        // opening quote before `model` — it cannot match), junk. The first
        // match wins; silence on junk is the honest fallback.
        let sed = r#"sed -n 's/.*"model"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p'"#;
        assert!(
            opencode_runner_script().contains(sed),
            "the script carries the pinned parse line"
        );
        let cases = [
            (
                "{\n  \"model\": \"opencode/nemotron-3.5-lightning-free\"\n}\n",
                "opencode/nemotron-3.5-lightning-free",
            ),
            (
                "{\"model\":\"opencode/mimo-v2.6-flash-free\"}\n",
                "opencode/mimo-v2.6-flash-free",
            ),
            (
                "{\n  \"small_model\": \"x/y\",\n  \"model\": \"opencode/flint-v1.1-free\"\n}\n",
                "opencode/flint-v1.1-free",
            ),
            ("not json at all\n", ""),
        ];
        for (input, want) in cases {
            use std::io::Write as _;
            let mut child = StdCommand::new("sh")
                .arg("-c")
                .arg(format!("{sed} | head -n1"))
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .expect("spawn the parse line");
            child
                .stdin
                .as_mut()
                .expect("stdin piped")
                .write_all(input.as_bytes())
                .expect("feed the fixture");
            let out = child.wait_with_output().expect("reap the parse line");
            let got = String::from_utf8_lossy(&out.stdout).trim_end().to_string();
            assert_eq!(got, want, "parse of {input:?}");
        }
    }

    #[test]
    fn isolate_dir_lives_next_to_the_store() {
        let cfg = Config::resolve(
            None,
            None,
            Some("tok".into()),
            None,
            None,
            None,
            None,
            Some(std::path::PathBuf::from("/tmp/x/drover.db")),
        );
        assert_eq!(
            isolate_dir(&cfg),
            std::path::PathBuf::from("/tmp/x/local-agent")
        );
    }

    #[test]
    fn spawn_without_token_is_none_not_error() {
        let cfg = Config::resolve(None, None, None, None, None, None, None, None);
        let a = spawn(&cfg, None, false, None).unwrap();
        assert!(a.is_none(), "no token → disabled companion");
    }

    #[test]
    fn spawn_disabled_is_none() {
        let cfg = Config::resolve(None, None, Some("tok".into()), None, None, None, None, None);
        assert!(spawn(&cfg, None, true, None).unwrap().is_none());
    }

    #[test]
    fn the_token_rides_env_not_argv() {
        // Mind that Common Unix Password System does not exist; the only true
        // guarantee is that the room token NEVER lands on argv (world-readable
        // in `ps -eo args`). `remote-agent run` accepts the token as
        // REMOTE_AGENTS_TOKEN (flag > env > config.toml), which is exactly
        // what the command we build relies on.
        let secret = "s3cret-R00M-t0ken-0123456789abcd";
        let cfg = Config::resolve(
            Some("wss://relay.example:9000".into()),
            Some("e2e-room".into()),
            Some(secret.into()),
            None,
            None,
            None,
            None,
            None,
        );
        let cmd = build_companion_cmd(std::path::Path::new("remote-agent"), &cfg);

        for a in cmd.get_args() {
            assert!(
                !a.to_string_lossy().contains(secret),
                "token leaked into argv: {a:?}"
            );
        }
        let env: Vec<_> = cmd
            .get_envs()
            .map(|(k, v)| (k.to_owned(), v.map(std::ffi::OsString::from)))
            .collect();
        let token_present = env.iter().any(|(k, v)| match v {
            Some(val) => {
                k.to_string_lossy() == "REMOTE_AGENTS_TOKEN" && val.to_string_lossy() == secret
            }
            None => false,
        });
        assert!(
            token_present,
            "token must ride the child env, not argv: {env:?}"
        );
        // Drover still names the room/relay via real flags: secrecy must not
        // cost explicitness (a stray REMOTE_AGENTS_ROOM/RELAY must never
        // hijack the companion away from drover's room).
        let argv: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(argv[0], "run");
        let flag_good =
            |flag: &str, want: &str| argv.windows(2).any(|w| w[0] == flag && w[1] == want);
        assert!(flag_good("--room", "e2e-room"), "argv: {argv:?}");
        assert!(
            flag_good("--relay", "wss://relay.example:9000"),
            "argv: {argv:?}"
        );
    }

    /// §5's companion isolation, pinned (it lived only in the spawn's
    /// comment): the companion's panes never land on the operator's tmux
    /// server (`TMUX`/`TMUX_PANE` removed, `TMUX_TMPDIR` on the private
    /// socket dir), its identity is pinned under the isolate config root,
    /// and DATA rides through UNTOUCHED — neither set nor removed — so the
    /// runner keeps its login. The live classes a regression here produced:
    /// drover's own pane inside its companion's session (656-era), evicted
    /// opencode logins.
    #[test]
    fn the_companion_env_isolation_is_pinned() {
        let dir = std::env::temp_dir().join(format!("drover-iso-pin-{}", std::process::id()));
        let mut cmd = StdCommand::new("remote-agent");
        isolate_companion_env(&mut cmd, &dir);
        let env: std::collections::HashMap<String, Option<String>> = cmd
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.map(|v| v.to_string_lossy().into_owned()),
                )
            })
            .collect();
        // Panes must not land on the operator's tmux server: the keys are
        // REMOVED (present-as-None proves the removal rode the command —
        // an absent key would also pass inheritance but prove nothing).
        assert_eq!(env.get("TMUX"), Some(&None), "TMUX removed: {env:?}");
        assert_eq!(env.get("TMUX_PANE"), Some(&None), "TMUX_PANE removed");
        assert_eq!(
            env.get("TMUX_TMPDIR").and_then(|v| v.as_deref()),
            Some(dir.join("tmux").to_str().unwrap()),
            "the private socket dir: {env:?}"
        );
        // Identity pinned under the isolate config root.
        assert_eq!(
            env.get("XDG_CONFIG_HOME").and_then(|v| v.as_deref()),
            Some(dir.join("config").to_str().unwrap()),
            "the identity config rides the isolate root: {env:?}"
        );
        // DATA rides through untouched: the key must be ABSENT from the
        // command entirely (set → an override steals the login; removed →
        // the runner loses a legitimate custom data root). Neither.
        assert!(
            !env.contains_key("XDG_DATA_HOME"),
            "XDG_DATA_HOME must be neither set nor removed: {env:?}"
        );
    }
}

#[cfg(test)]
mod join_watch_tests {
    use super::*;

    /// Quiet until the grace passes — a healthy companion joins in
    /// single-digit seconds, the watch must not speak before it has to.
    #[test]
    fn quiet_before_the_grace() {
        let mut w = JoinWatch::default();
        assert_eq!(w.step(false, 1_000), WatchWord::Quiet);
        assert_eq!(w.step(false, COMPANION_JOIN_GRACE_MS - 1), WatchWord::Quiet);
        assert!(!w.warned() && !w.settled());
    }

    /// The zombie's word: ONE loud warn at the grace, never a second —
    /// the fix (DROVER_REMOTE_AGENT_BIN) rides the line once, not a beat.
    #[test]
    fn one_warn_at_the_grace_and_not_again() {
        let mut w = JoinWatch::default();
        assert_eq!(w.step(false, COMPANION_JOIN_GRACE_MS), WatchWord::Warn);
        assert!(w.warned());
        assert_eq!(
            w.step(false, COMPANION_JOIN_GRACE_MS + 5_000),
            WatchWord::Quiet
        );
    }

    /// A late join after the warn gets its honest "late" word — exactly
    /// once; after settling, a roster drop is the peer-left story, not
    /// this watch's.
    #[test]
    fn late_join_says_late_once_then_silence() {
        let mut w = JoinWatch::default();
        assert_eq!(w.step(false, COMPANION_JOIN_GRACE_MS), WatchWord::Warn);
        let late_at = COMPANION_JOIN_GRACE_MS + 7_000;
        assert_eq!(w.step(true, late_at), WatchWord::Late(late_at));
        assert!(w.settled());
        assert_eq!(w.step(true, late_at + 1_000), WatchWord::Quiet);
        assert_eq!(w.step(false, late_at + 2_000), WatchWord::Quiet);
    }

    /// A join within the grace is plain quiet (the normal healthy path)
    /// and settles the watch — no warn ever fires, later roster flaps
    /// stay out of this watch's mouth.
    #[test]
    fn a_join_within_the_grace_settles_quietly() {
        let mut w = JoinWatch::default();
        assert_eq!(w.step(true, 3_000), WatchWord::Quiet);
        assert!(w.settled() && !w.warned());
        assert_eq!(
            w.step(false, COMPANION_JOIN_GRACE_MS + 10_000),
            WatchWord::Quiet
        );
    }

    /// The identity word: the operator reads path AND version — "which
    /// remote-agent got picked" is never a guess.
    #[test]
    fn the_label_speaks_path_and_version() {
        assert_eq!(
            companion_label(
                std::path::Path::new("/home/kkk/.cargo/bin/remote-agent"),
                "remote-agent 0.1.10"
            ),
            "/home/kkk/.cargo/bin/remote-agent (remote-agent 0.1.10)"
        );
    }

    #[test]
    fn the_respawn_fuse_allows_two_then_fuses_and_expires() {
        let mut f = RespawnFuse {
            crashes: std::collections::VecDeque::new(),
        };
        let t0 = 1_000_000;
        assert!(f.push(t0), "the first crash respawns");
        assert!(f.push(t0 + 60_000), "the second crash respawns");
        assert!(
            !f.push(t0 + 120_000),
            "three crashes inside the window fuse the watch"
        );
        // An old crash falls out of the window: one crash, then eleven
        // quiet minutes, then a crash — the count is 1, still allowed.
        let mut f = RespawnFuse {
            crashes: std::collections::VecDeque::new(),
        };
        assert!(f.push(t0));
        assert!(
            f.push(t0 + RESPAWN_WINDOW_MS + 60_000),
            "the stale crash expired — the new one counts alone"
        );
    }

    #[test]
    fn the_respawn_words_are_exact() {
        // The journal is the operator's only eyes on a dead companion —
        // the words are pinned verbatim.
        assert_eq!(
            respawn_exit_line(4242, "exit status: 1"),
            "local agent died (pid 4242, exit status: 1) — respawning"
        );
        assert_eq!(
            respawn_fused_line(RESPAWN_MAX_CRASHES),
            "companion keeps dying (3 crashes in 10 min) — no more respawns; restart drover to bring it back"
        );
        assert_eq!(
            respawn_failed_line("No such file"),
            "local agent respawn failed: No such file — no more respawns"
        );
    }

    #[test]
    fn the_companion_identity_is_stable_across_spawns() {
        // The respawn contract: the SAME id-file, the SAME peer. A fresh
        // dir mints an id once; the next read keeps it — a respawned
        // companion never evicts (nor is evicted by) the user's agent.
        let dir = std::env::temp_dir().join(format!("drover-identity-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = read_or_create_agent_id(&dir);
        let b = read_or_create_agent_id(&dir);
        assert_eq!(a, b, "two spawns — one identity");
        assert!(!a.trim().is_empty());
        let other =
            std::env::temp_dir().join(format!("drover-identity-other-{}", std::process::id()));
        std::fs::create_dir_all(&other).unwrap();
        assert_ne!(
            a,
            read_or_create_agent_id(&other),
            "another dir — another id"
        );
        std::fs::remove_dir_all(&dir).ok();
        std::fs::remove_dir_all(&other).ok();
    }

    /// The E2E override must reach the companion's config.toml (the agent's
    /// only surface for the key — no env, no flag): with it, the console
    /// and its own local leg derive the SAME cipher and a `--encryption-key`
    /// boot dispatches at home; without it the documented flag split the
    /// room's ciphers and every local dispatch died in decrypt (found
    /// live, wave 1280). The line rides the `[security]` section the
    /// identity pin already owns; NO key → NO line (no theater), and the
    /// empty key cannot reach here at all (resolve's empty-is-absent).
    #[test]
    fn the_encryption_override_reaches_the_companion_config() {
        let with = companion_config_toml(
            "agent-1280",
            "\n[autonomous]\nrunner = [\"bash\"]\n",
            Some("w1280-override-key"),
        );
        assert!(
            with.contains(
                "[security]\nmode = \"bypass\"\nencryption_key = \"w1280-override-key\"\n"
            ),
            "the override rides [security] beside the mode line: {with:?}"
        );
        assert!(
            with.contains("id = \"agent-1280\""),
            "the identity pin survives the override: {with:?}"
        );
        let without = companion_config_toml("agent-1280", "", None);
        assert!(
            !without.contains("encryption_key"),
            "no boot override — no key line in the companion's config: {without:?}"
        );
        assert!(
            without.contains("[security]\nmode = \"bypass\"\n"),
            "the security section keeps its shape without the key: {without:?}"
        );
    }

    /// A real child (any child — the watch only `try_wait`s it) so the
    /// stop-word contract is proven against the actual sleep/select code,
    /// not a mock: the watch stands down PROMPTLY (inside one tick) and
    /// never touches the child — the teardown's kill stays the sole
    /// authority (the app's Exit and the console's teardown both lean on
    /// this, wave 825).
    #[tokio::test]
    async fn the_stop_word_stands_the_respawn_watch_down_without_touching_the_companion() {
        let child = StdCommand::new("sleep")
            .arg("30")
            .spawn()
            .expect("spawn a sleeper child");
        let pid = child.id();
        let agent = std::sync::Arc::new(LocalAgent {
            child: Mutex::new(Some(child)),
            agent_id: "watch-stop-test".into(),
            bin_label: "sleeper (test)".into(),
            pid,
        });
        let cfg = Config {
            relay_url: "ws://127.0.0.1:1".into(),
            room: "test".into(),
            token: "test-token".into(),
            id: "drover-test".into(),
            name: "drover".into(),
            tags: vec!["orchestrator".into()],
            encryption_key: None,
            db_path: std::env::temp_dir().join("drover-watch-stop-test.db"),
        };
        let (stop, stopped) = tokio::sync::watch::channel(false);
        let watch = tokio::spawn(respawn_watch(
            cfg,
            None,
            agent.clone(),
            crate::board::shared(),
            stopped,
            None,
        ));
        stop.send(true).expect("the teardown raises the stop word");
        tokio::time::timeout(std::time::Duration::from_secs(1), watch)
            .await
            .expect("the watch stands down inside one tick (2s), not after it")
            .expect("the watch ends cleanly, no panic");
        {
            let mut g = agent.child_slot();
            let c = g.as_mut().expect("the child stays armed for the teardown");
            assert!(
                matches!(c.try_wait(), Ok(None)),
                "the watch neither killed nor reaped the companion"
            );
        }
        agent.kill(); // the test is the teardown now — no orphan left behind
    }

    /// The kill-not-drop contract under the Arc: the respawn-watch holds a
    /// CLONE of the agent handle, so a teardown that merely dropped the
    /// slot's clone would orphan the child (it would keep running under the
    /// watch's clone). One kill through ANY holder empties the child for
    /// EVERY holder — the app's tear_down kills explicitly for exactly this.
    #[test]
    fn killing_through_one_arc_empties_the_child_for_every_holder() {
        let child = StdCommand::new("sleep")
            .arg("30")
            .spawn()
            .expect("spawn a sleeper child");
        let pid = child.id();
        let agent = std::sync::Arc::new(LocalAgent {
            child: Mutex::new(Some(child)),
            agent_id: "kill-shared-test".into(),
            bin_label: "sleeper (test)".into(),
            pid,
        });
        let watcher = agent.clone(); // the respawn-watch's clone
        agent.kill();
        let g = watcher.child_slot();
        assert!(
            g.is_none(),
            "the watch's clone sees the child gone — no respawn can follow a teardown kill"
        );
    }
}

#[cfg(test)]
mod slot_poison_tests {
    use super::*;

    /// The 0.14 guard (the 0.13 store lesson applied to the companion):
    /// a panic under the child-slot lock poisons the mutex — and the
    /// orphan-prevention path (`kill`, called from `Drop` AND the
    /// teardown's explicit call) must SURVIVE it, not die with a
    /// poisoning unwrap that leaves the companion running past its own
    /// teardown. The 996 pattern: a scoped thread takes the lock INSIDE
    /// and panics (a `MutexGuard` is not `Send`); `thread::scope` itself
    /// propagates the panic, so the scope rides inside `catch_unwind`.
    #[test]
    fn a_poisoned_slot_does_not_stop_the_kill() {
        let child = StdCommand::new("sleep")
            .arg("30")
            .spawn()
            .expect("spawn a sleeper child");
        let pid = child.id();
        let agent = std::sync::Arc::new(LocalAgent {
            child: Mutex::new(Some(child)),
            agent_id: "poison-slot-test".into(),
            bin_label: "sleeper (test)".into(),
            pid,
        });
        let slot = std::sync::Arc::clone(&agent);
        let poisoned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            std::thread::scope(|s| {
                s.spawn(move || {
                    let _held = slot.child_slot();
                    panic!("the panic that poisons the slot");
                });
            });
        }));
        assert!(
            poisoned.is_err(),
            "the poisoning panic must actually happen — a green probe proves nothing"
        );
        // The kill goes through the poisoned slot: no panic, slot emptied,
        // the group TERM reached the sleeper.
        agent.kill();
        assert!(
            agent.child_slot().is_none(),
            "the kill emptied the poisoned slot — a respawn can never follow it"
        );
        // A second kill stays an honest no-op on the taken slot.
        agent.kill();
    }

    /// The recurrence guard: the companion module carries no bare
    /// poisoning unwraps on the child slot — new code reaches for the
    /// poison-recovering [`LocalAgent::child_slot`] (the 0.14 lesson:
    /// one unwrap crept back = every later kill/respawn dies poisoned).
    #[test]
    fn the_companion_module_keeps_no_bare_poisoning_unwraps() {
        let src = include_str!("localagent.rs");
        // The needle is glued at runtime: written whole, it would live in
        // this very file and the scan would catch its own assertion.
        let bare = concat!(".lock()", ".unwrap()");
        assert!(
            !src.contains(bare),
            "a bare poisoning unwrap crept back into localagent.rs — go through child_slot()"
        );
    }
}
