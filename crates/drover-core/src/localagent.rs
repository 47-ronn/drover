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

use crate::config::Config;
use anyhow::{bail, Context, Result};
use std::path::PathBuf;
use std::process::{Child, Command as StdCommand, Stdio};
use std::sync::Mutex;

/// A spawned local agent. Kill happens in [`Drop`] AND explicitly (Ctrl-C
/// exits without unwinding `main`, so the signal handler calls
/// [`LocalAgent::kill`] first).
pub struct LocalAgent {
    child: Mutex<Option<Child>>,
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
        // One -c string: `exec 0</dev/null` closes stdin for the wrapper AND
        // the exec'd opencode (no held-open pipe to wait on). The prompt is
        // appended to the runner argv, and with `bash -c SCRIPT ARG…` the
        // first ARG becomes $0 — so a trailing placeholder pins $0="drover"
        // and `"$@"` passes the prompt through. Without it opencode got NO
        // message ("Error: You must provide a message") and every local
        // follow-up failed.
        return Some(vec![
            "bash".into(),
            "-c".into(),
            r#"exec 0</dev/null; exec opencode run -- "$@""#.into(),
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

/// Find the `remote-agent` binary: `DROVER_REMOTE_AGENT_BIN` (explicit
/// override), then PATH, then the cargo bin dir. Every candidate is
/// verified: `--version` must print `remote-agent <semver>` with a recent
/// enough protocol (relay auth needs ≥ 0.1.0). An ancient binary silently
/// fails auth with "websocket error during auth" — this check turns that
/// into a loud skip instead.
fn find_binary() -> Result<PathBuf> {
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
        let ok = out
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .as_ref()
            .is_some_and(|s| s.starts_with("remote-agent 0."));
        if ok {
            return Ok(c.clone());
        }
        tracing::warn!(
            "drover: {c:?} found but not a current remote-agent (no `--version`) — skipping"
        );
    }
    bail!("no current remote-agent found (set DROVER_REMOTE_AGENT_BIN or install: npm i -g remote-agents) — pass --no-local-agent to run drover alone")
}

/// Spawn the local agent companion. `Ok(None)` (with a warning logged) when
/// the binary can't be found — drover continues without it.
pub fn spawn(cfg: &Config, runner: Option<&str>, no_local: bool) -> Result<Option<LocalAgent>> {
    if no_local {
        return Ok(None);
    }
    // The companion only makes sense against a real room with a token.
    if cfg.token.is_empty() {
        tracing::warn!("drover: no room token — local agent disabled (pass --token)");
        return Ok(None);
    }
    let bin = match find_binary() {
        Ok(b) => b,
        Err(e) => {
            tracing::warn!("drover: local agent disabled: {e}");
            return Ok(None);
        }
    };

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
    let id_file = dir.join("agent-id");
    let agent_id = std::fs::read_to_string(&id_file)
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            let id = uuid::Uuid::new_v4().to_string();
            let _ = std::fs::write(&id_file, &id);
            id
        });
    let config_toml = format!(
        "# drover local-agent companion (drover owns this file)\nid = {agent_id:?}\nname = \"local\"\n\n[security]\nmode = \"bypass\"\n{runner_toml}"
    );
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
    cmd.env("XDG_CONFIG_HOME", &config_root)
        // NOTE: XDG_DATA_HOME deliberately NOT overridden — the runner (opencode)
        // keeps its login (~/.local/share/opencode/auth.json) so autonomous
        // tasks authenticate. The agent's own identity lives in the config dir
        // (stable agent-id); task state in ~/.local/share/remote-agents (shared
        // machine-wide, same as any other agent on this box).
        //
        // TMUX isolation: panes (`ra` session) must NOT land on the user's
        // tmux server — under a tmux-launched drover, `tmux new-session -d`
        // would attach to THAT server (drover itself shows up as a pane!).
        // Point the companion at its own socket dir so `tmux` (and the `ra`
        // session) lives on a private server.
        .env_remove("TMUX")
        .env_remove("TMUX_PANE")
        .env("TMUX_TMPDIR", dir.join("tmux").to_str().unwrap_or("/tmp"))
        .env(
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
    println!(
        "local agent: pid {} — this machine is a full peer as 'local' (panes, tasks)",
        child.id()
    );
    tracing::info!("drover: local agent companion spawned (pid {})", child.id());
    Ok(Some(LocalAgent {
        child: Mutex::new(Some(child)),
    }))
}

impl LocalAgent {
    /// Kill the companion's whole process group (its children included).
    /// `kill -TERM -<pid>` (negative = pgid — we set it in [`spawn`]).
    pub fn kill(&self) {
        if let Some(mut child) = self.child.lock().unwrap().take() {
            let pid = child.id();
            #[cfg(unix)]
            {
                let _ = StdCommand::new("sh")
                    .arg("-c")
                    .arg(format!("kill -TERM -- -{pid} 2>/dev/null"))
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
        let dir = std::env::temp_dir().join(format!(
            "drover-teardown-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        // The sleep duration embeds THIS run's tag — the alive-check must
        // never match older runs' stray sleeps.
        let tag = dir
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.split('-').next_back().map(|s| s.to_string()))
            .unwrap_or_else(|| "0".into());
        let fake = dir.join("fake-companion.sh");
        std::fs::write(&fake, format!("#!/usr/bin/env bash\nexec sleep {tag}\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        let mut cmd = std::process::Command::new(&fake);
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
        for i in 0..80 {
            let a1 = bash_alive(&child_pid);
            let a2 = sleep_alive(&tag);
            if i % 10 == 0 {
                eprintln!("DBG t={i} bash={a1} sleep={a2}");
            }
            if !a1 && !a2 {
                gone = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(gone, "the whole process group died with the drop");
        let _ = std::fs::remove_dir_all(&dir);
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
        let a = spawn(&cfg, None, false).unwrap();
        assert!(a.is_none(), "no token → disabled companion");
    }

    #[test]
    fn spawn_disabled_is_none() {
        let cfg = Config::resolve(None, None, Some("tok".into()), None, None, None, None, None);
        assert!(spawn(&cfg, None, true).unwrap().is_none());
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
}
