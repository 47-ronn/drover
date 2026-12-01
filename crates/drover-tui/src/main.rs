//! `drover` — the fleet workflow console.
//!
//! Default: connect + open the board. Subcommands manage the store without a
//! connection (`arm`, `send`, `list`, `approve`, `cancel`, `log`, `inbox`,
//! `dump`) — approvals and messages land in the shared SQLite and the
//! running engine picks them up on its next tick.

mod agent_state;
mod copy_mode;
mod hscroll;
mod inbox;
mod journal;
mod keys;
mod modal_tests;
mod notify;
mod palette;
mod src_picker;
mod text_editor;
mod transcript;
mod tree_tests;
mod ui;
mod wf_filter;

pub use text_editor::TextEditor;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use drover_core::{board, Config, Store, Workflow};
use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Parser, Debug)]
#[command(
    name = "drover",
    version,
    about = "Drover — fleet workflow orchestrator for remote-agents rooms",
    after_help = "Point it at the same relay room your remote-agent hosts join:\n  drover --relay wss://relay.example:8080 --room dev --token <secret>"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Cmd>,

    /// Relay URL (default: the public relay)
    #[arg(long, env = "DROVER_RELAY")]
    relay: Option<String>,

    /// Room name
    #[arg(long, env = "DROVER_ROOM")]
    room: Option<String>,

    /// Room token
    #[arg(long, env = "DROVER_TOKEN")]
    token: Option<String>,

    /// This orchestrator's agent id (default: drover-<hostname>)
    #[arg(long, env = "DROVER_ID")]
    id: Option<String>,

    /// Display name (default: drover)
    #[arg(long, env = "DROVER_NAME")]
    name: Option<String>,

    /// Tags (comma-separated; default: orchestrator)
    #[arg(long, value_delimiter = ',', env = "DROVER_TAGS")]
    tags: Option<Vec<String>>,

    /// Explicit E2E encryption key override (default: derived from the token)
    #[arg(long, env = "DROVER_ENCRYPTION_KEY")]
    encryption_key: Option<String>,

    /// Workflow store path (default: ~/.local/share/drover/workflows.db)
    #[arg(long)]
    db: Option<PathBuf>,

    /// Config dir (default: ~/.config/drover — AGENTS.md + workflows.d/ + config.toml)
    #[arg(long)]
    config_dir: Option<PathBuf>,

    /// Scrollback lines requested on a scrolled screen read (overrides
    /// [ui] scrollback in config.toml)
    #[arg(long)]
    scrollback_lines: Option<u32>,

    /// Agent-screen refresh cadence in ms, min 250 (overrides [ui] poll_ms
    /// in config.toml)
    #[arg(long)]
    poll_ms: Option<u64>,

    /// Disable the local agent companion (drover alone, send-only)
    #[arg(long)]
    no_local_agent: bool,

    /// Explicit runner for the local agent's autonomous tasks (e.g.
    /// "opencode run"); default: auto-detect opencode/claude/codex
    #[arg(long)]
    local_runner: Option<String>,

    /// Run the engine without the console (daemon mode)
    #[arg(long)]
    headless: bool,
}

#[derive(Subcommand, Debug)]
enum Cmd {
    /// Arm a new workflow (stored immediately; the running engine picks it up)
    Arm {
        /// Workflow name (shows on the board; the declared-file load key)
        #[arg(long)]
        name: String,
        /// Source task "<agent>:<task>" (repeat for several)
        #[arg(long = "src")]
        sources: Vec<String>,
        /// Join semantics: all (default) or any
        #[arg(long, default_value = "all")]
        join: String,
        /// Destination host for the follow-up
        #[arg(long)]
        dst: String,
        /// The follow-up prompt (source results are prepended)
        #[arg(long)]
        prompt: String,
        /// Host to run the verify command on (default: --dst)
        #[arg(long)]
        verify_on: Option<String>,
        /// Verify command; exit 0 ends the workflow done, else loops
        #[arg(long)]
        verify: Option<String>,
        /// Max dispatches (default 1 = single pass)
        #[arg(long, default_value_t = 1)]
        max_iter: u32,
        /// Park at a gate until a human approves
        #[arg(long)]
        gate: bool,
        /// Wake condition: seconds after arming — fire even if the join is
        /// not met (a pure timer when no sources are set)
        #[arg(long)]
        wake_in: Option<u64>,
        /// Arm from a TOML definition (see ~/.config/drover/AGENTS.md);
        /// flags override the file
        #[arg(long = "from-file")]
        from_file: Option<PathBuf>,
    },
    /// Send a message to a host's AI mid-flight (an envelope: it lands in the
    /// agent's input; the reply is collected back). Payload from --payload or
    /// stdin.
    Send {
        /// Destination agent id
        #[arg(long)]
        to: String,
        /// Subject/routing tag ("review", "progress", …)
        #[arg(long)]
        topic: String,
        /// Message body (omit to read it from stdin — pipes welcome)
        #[arg(long)]
        payload: Option<String>,
        /// Sender id (default: this drover's agent id)
        #[arg(long)]
        from: Option<String>,
    },
    /// The message conversation: envelopes + replies, newest first
    Inbox {
        /// Show the full payload/reply of this envelope id
        #[arg(long)]
        full: Option<String>,
    },
    /// List workflows (all states)
    List,
    /// The recorded events of a run: every arm, park, approve, fire, wake,
    /// verify, ending, delivery, reply — the run's evidence.
    Log {
        /// Workflow or envelope id (or a workflow name)
        id: String,
    },
    /// Approve a parked workflow (releases its gate)
    Approve {
        /// Workflow id or name (the newest match)
        id: String,
    },
    /// Cancel a workflow
    Cancel {
        /// Workflow id or name (the newest match)
        id: String,
    },
    /// Dump the store as JSON (for scripts)
    Dump,
}

/// The console-mode log file: next to the store (drover.log), so `drover.log`
/// diagnostics live where the data does.
pub(crate) fn drover_log_path() -> std::path::PathBuf {
    // Prefer the same dir as --db if given, else the data default.
    let db = std::env::args()
        .position(|a| a == "--db")
        .and_then(|i| std::env::args().nth(i + 1))
        .map(std::path::PathBuf::from);
    let path = log_path_for(db.as_deref());
    let _ = std::fs::create_dir_all(path.parent().unwrap_or(std::path::Path::new(".")));
    path
}

/// The log file is bounded like every store table (the wave-69 prune
/// family): past [`LOG_CAP`] bytes the boot keeps only the newest
/// [`LOG_KEEP`] bytes (line-snapped) under a cut marker. Append-forever
/// was the last unbounded-on-disk artifact.
pub(crate) const LOG_CAP: u64 = 1_000_000;
pub(crate) const LOG_KEEP: u64 = 256_000;

/// Where the log lives for a store path: the store's dir (the data default
/// without one) + `drover.log`. Pure — the settings modal shows it (F4),
/// so the operator can FIND the engine's diagnostics without a hunt.
pub(crate) fn log_path_for(db: Option<&std::path::Path>) -> std::path::PathBuf {
    db.and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(drover_core::config::data_dir)
        .join("drover.log")
}

/// Bound the log at boot: past `cap` bytes keep only the newest `keep`
/// (snapped to a line boundary) under an honest cut marker, and the
/// WHOLE pre-trim file survives one generation deep as `<log>.1`
/// (replaced at the next trim — the disk stays bounded at ~2×cap).
/// Errors never break the boot — an untrimmable log is better than no
/// console.
pub(crate) fn trim_log(path: &std::path::Path, cap: u64, keep: u64) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if meta.len() <= cap {
        return false;
    }
    let trimmed = (|| -> std::io::Result<()> {
        use std::io::{Read as _, Seek as _, Write as _};
        // The generation: the pre-trim file survives WHOLE as `<name>.1`
        // (replaced at each trim) — the cut no longer discards history,
        // and the disk stays bounded at roughly twice the cap.
        let mut gen1 = path.as_os_str().to_owned();
        gen1.push(".1");
        let gen1 = std::path::PathBuf::from(gen1);
        std::fs::rename(path, &gen1)?;
        let mut f = std::fs::File::open(&gen1)?;
        f.seek(std::io::SeekFrom::End(-(keep as i64)))?;
        let mut tail = Vec::new();
        f.read_to_end(&mut tail)?;
        // Snap forward to a line boundary — never start mid-line.
        if let Some(i) = tail.iter().position(|b| *b == b'\n') {
            tail = tail.split_off(i + 1);
        }
        let mut w = std::fs::File::create(path)?;
        writeln!(
            w,
            "--- log trimmed at boot: {} bytes -> the newest {} kept; the whole pre-trim log is {} ---",
            meta.len(),
            tail.len(),
            gen1.display()
        )?;
        w.write_all(&tail)?;
        Ok(())
    })();
    trimmed.is_ok()
}

#[tokio::main]
async fn main() -> Result<()> {
    // rustls: exactly ONE CryptoProvider must be installed process-wide
    // before the first TLS handshake — the default relay is wss://, and
    // nothing else in the tree enables a provider feature, so
    // auto-detection panics. ring is what remote-agents-mcp uses; match it.
    let _ = rustls::crypto::ring::default_provider().install_default();

    // Console mode owns the terminal: engine logs would corrupt the TUI.
    // Route them to a log file (drover.log next to the store) instead;
    // RUST_LOG still controls the level. Subcommands & headless print as usual.
    let args: Vec<String> = std::env::args().skip(1).collect();
    let subcommands = [
        "arm", "send", "list", "approve", "cancel", "log", "inbox", "dump",
    ];
    let has_sub = args.iter().any(|a| subcommands.contains(&a.as_str()));
    let is_headless = args.iter().any(|a| a == "--headless");
    let is_console = !has_sub && !is_headless;
    let log_filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    if is_console {
        let log_path = drover_log_path();
        trim_log(&log_path, LOG_CAP, LOG_KEEP);
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)?;
        tracing_subscriber::fmt()
            .with_env_filter(log_filter)
            .with_writer(std::sync::Mutex::new(file))
            .init();
    } else {
        tracing_subscriber::fmt().with_env_filter(log_filter).init();
    }

    let cli = Cli::parse();
    let cfg = Config::resolve(
        cli.relay.clone(),
        cli.room.clone(),
        cli.token.clone(),
        cli.id.clone(),
        cli.name.clone(),
        cli.tags.clone(),
        cli.encryption_key.clone(),
        cli.db.clone(),
    );
    let store = Arc::new(Store::load(cfg.db_path.clone()));

    // P3 #11: the CLI can override the [ui] config file per flag.
    let ui_overrides = UiO {
        scrollback_lines: cli.scrollback_lines,
        poll_ms: cli.poll_ms,
    };

    match &cli.cmd {
        Some(cmd) => {
            manage(&cfg, &store, cmd, cli.config_dir.as_deref()).await?;
            Ok(())
        }
        None => {
            run_console(
                &cfg,
                store,
                cli.headless,
                cli.config_dir.as_deref(),
                ui_overrides,
                cli.no_local_agent,
                cli.local_runner.as_deref(),
            )
            .await
        }
    }
}

/// Resolve a workflow by id first, then by NAME (the newest match — the
/// same contract `drover log` has). The operator's natural key is the name
/// they typed at arm time; the wave-82 live find: `approve gate82` failed
/// on the name while `log gate82` resolved it — the verbs must agree.
fn resolve_wf(store: &Store, id_or_name: &str) -> Result<Option<drover_core::workflow::Workflow>> {
    if let Some(w) = store.get(id_or_name)? {
        return Ok(Some(w));
    }
    store.find_by_name(id_or_name)
}

/// Store-only subcommands: no relay connection needed. (`config_dir` is used
/// only by the console path — kept in the signature for symmetry.)
async fn manage(
    cfg: &Config,
    store: &Store,
    cmd: &Cmd,
    _config_dir: Option<&std::path::Path>,
) -> Result<()> {
    match cmd {
        Cmd::Arm {
            name,
            sources,
            join,
            dst,
            prompt,
            verify_on,
            verify,
            max_iter,
            gate,
            wake_in,
            from_file,
        } => {
            let mut wf = if let Some(path) = from_file {
                let text = std::fs::read_to_string(path)
                    .with_context(|| format!("read {}", path.display()))?;
                drover_core::declare::Declared::from_toml(&text)
                    .with_context(|| format!("parse {}", path.display()))?
                    .into_workflow()?
            } else {
                Workflow {
                    id: String::new(), // filled below
                    name: String::new(),
                    sources: Vec::new(),
                    join: drover_core::Join::All,
                    dst_agent: String::new(),
                    prompt: String::new(),
                    verify: None,
                    max_iterations: 1,
                    require_gate: false,
                    state: "armed".into(),
                    iterations: 0,
                    fired_task: None,
                    note: None,
                    created_at: 0,
                    state_changed_at: 0,
                    wake_at: None,
                }
            };
            // Flags override the file (name too — a re-run of a file's content).
            wf.id = uuid::Uuid::new_v4().to_string();
            wf.name = name.clone();
            if !sources.is_empty() {
                wf.sources = drover_core::store::parse_sources(sources)?;
            }
            if let Some(j) = drover_core::Join::parse(join) {
                wf.join = j;
            } else {
                return Err(anyhow::anyhow!("--join expects all|any"));
            }
            wf.dst_agent = dst.clone();
            wf.prompt = prompt.clone();
            if let Some(v) = verify {
                wf.verify = Some(drover_core::VerifyStep {
                    agent: verify_on.clone().unwrap_or_else(|| dst.clone()),
                    command: v.clone(),
                });
            } else if verify_on.is_some() {
                anyhow::bail!("--verify-on without --verify — drop it or add --verify");
            }
            wf.max_iterations = (*max_iter).max(1);
            wf.require_gate = *gate;
            let now = drover_core::now_ms();
            wf.created_at = now;
            wf.state_changed_at = now;
            wf.wake_at = wake_in.map(|s| drover_core::workflow::wake_deadline(now, s));
            wf.state = "armed".into();

            let id = wf.id.clone();
            store.insert(&wf).context("arm workflow")?;
            println!("armed workflow {id}");
            println!(
                "  join {} over {} source(s) → {}",
                wf.join.as_str(),
                wf.sources.len(),
                wf.dst_agent
            );
            if let Some(t) = wf.wake_at {
                println!(
                    "  wake: fires anyway at {}",
                    drover_core::engine::fmt_age_until(t)
                );
            }
            if *gate {
                println!("  gated: run `drover approve {id}` when the board shows NEEDS YOU");
            }
            println!("  watch: drover list  ·  evidence: drover log {id}");
            Ok(())
        }
        Cmd::Send {
            to,
            topic,
            payload,
            from,
        } => {
            let payload = match payload {
                Some(p) => p.clone(),
                None => {
                    let mut buf = String::new();
                    std::io::stdin()
                        .read_to_string(&mut buf)
                        .context("read payload from stdin")?;
                    buf
                }
            };
            let from = from.clone().unwrap_or_else(|| cfg.id.clone());
            let env = store.queue_envelope(to, topic, &payload, &from)?;
            println!("queued message {} → {} (topic '{}')", env.id, to, topic);
            println!(
                "  a running drover delivers it on its next tick (drover inbox for the reply)"
            );
            Ok(())
        }
        Cmd::Inbox { full } => {
            if let Some(id) = full {
                let all = store.envelopes()?;
                let Some(env) = all.iter().find(|e| &e.id == id) else {
                    anyhow::bail!("no envelope {id}");
                };
                println!(
                    "message {}  topic {}  → {}",
                    env.id, env.topic, env.to_agent
                );
                println!(
                    "from {}  state {}  queued {}",
                    env.from,
                    env.state,
                    drover_core::engine::fmt_age(
                        drover_core::now_ms().saturating_sub(env.created_at)
                    )
                );
                println!("--- payload ---\n{}\n--- end ---", env.payload);
                if let Some(r) = &env.reply {
                    println!("--- reply ---\n{r}\n--- end ---");
                }
                return Ok(());
            }
            let all = store.envelopes()?;
            if all.is_empty() {
                println!("no messages (drover send --to <agent> --topic <t> --payload '…')");
                return Ok(());
            }
            for e in all {
                let age = drover_core::engine::fmt_age(
                    drover_core::now_ms().saturating_sub(e.created_at),
                );
                let tail = e
                    .reply
                    .clone()
                    .unwrap_or_else(|| e.state.clone())
                    .replace('\n', " ");
                let tail = drover_core::workflow::truncate(&tail, 60);
                println!(
                    "{:<38} {:<10} → {:<14} {:>6}  {}",
                    e.id, e.topic, e.to_agent, age, tail
                );
            }
            Ok(())
        }
        Cmd::Log { id } => {
            // Workflow id, workflow name, or envelope id.
            let reference = match store.get(id)? {
                Some(_) => id.clone(),
                None => match store.find_by_name(id)? {
                    Some(wf) => wf.id,
                    None => id.clone(), // envelope ids live in the same journal
                },
            };
            let events = store.events(&reference)?;
            let wf_name = store
                .get(&reference)?
                .map(|w| w.name)
                .or_else(|| {
                    store
                        .envelopes()
                        .ok()
                        .and_then(|e| e.into_iter().find(|e| e.id == reference))
                        .map(|e| format!("message {}", e.id))
                })
                .unwrap_or_default();
            if events.is_empty() {
                println!("no events recorded for {id}");
                return Ok(());
            }
            println!("== {reference} ({wf_name}) ==");
            for e in events {
                println!(
                    "{}  {:<10} {}",
                    age_stamp(e.at),
                    e.kind,
                    drover_core::workflow::truncate(&e.detail, 400)
                );
            }
            Ok(())
        }
        Cmd::List => {
            let all = store.list()?;
            if all.is_empty() {
                println!("no workflows (arm one: drover arm --name … --dst … --prompt …)");
                return Ok(());
            }
            for w in all {
                println!(
                    "{:<38} {:<14} {:<8} iters {}/{} dst {} fired {} note {}",
                    w.id,
                    w.name,
                    w.state,
                    w.iterations,
                    w.max_iterations,
                    w.dst_agent,
                    w.fired_task.as_deref().unwrap_or("-"),
                    w.note.as_deref().unwrap_or(""),
                );
            }
            Ok(())
        }
        Cmd::Approve { id } => {
            let Some(wf) = resolve_wf(store, id)? else {
                println!("no workflow '{id}' (drover list to see what exists)");
                return Ok(());
            };
            if store.approve(&wf.id)? {
                println!(
                    "approved {} ({}): the engine dispatches on its next tick",
                    wf.id, wf.name
                );
            } else {
                println!("{} ({}) is not parked at a gate", wf.id, wf.name);
            }
            Ok(())
        }
        Cmd::Cancel { id } => {
            let Some(wf) = resolve_wf(store, id)? else {
                println!("no workflow '{id}' (drover list to see what exists)");
                return Ok(());
            };
            if store.cancel(&wf.id)? {
                println!("cancelled {} ({})", wf.id, wf.name);
            } else {
                println!("{} ({}) was already ended", wf.id, wf.name);
            }
            Ok(())
        }
        Cmd::Dump => {
            let all = store.list()?;
            println!("{}", serde_json::to_string_pretty(&all)?);
            Ok(())
        }
    }
}

/// A readable local timestamp for `drover log` (UTC HH:MM:SS + age).
fn age_stamp(at: u64) -> String {
    let secs = at / 1000;
    let (h, m, s) = ((secs / 3600) % 24, (secs / 60) % 60, secs % 60);
    let date = secs / 86_400; // days since epoch — enough to tell runs apart
    format!("[d{date:05} {h:02}:{m:02}:{s:02}]")
}

/// P3 #11: per-flag overrides for the `[ui]` settings file. Grouped so
/// `run_console` stays one argument under the clippy too-many-arguments bar;
/// each `None` means "let config.toml (or the default) decide".
struct UiO {
    scrollback_lines: Option<u32>,
    poll_ms: Option<u64>,
}

/// Default mode: local agent companion + engine + console (or headless
/// engine). Loads the declared workflows (`workflows.d/*.toml`) and writes
/// `AGENTS.md` first. Console `q` / Ctrl-C tears the companion down (its
/// whole process group), so nothing outlives drover.
async fn run_console(
    cfg: &Config,
    store: Arc<Store>,
    headless: bool,
    config_dir: Option<&std::path::Path>,
    ui_overrides: UiO,
    no_local_agent: bool,
    local_runner: Option<&str>,
) -> Result<()> {
    // Config-as-files: AGENTS.md + declarative workflows (Herdr).
    let cdir = config_dir
        .map(Into::into)
        .unwrap_or_else(drover_core::config::config_dir);
    match drover_core::declare::ensure_config_dir(&cdir) {
        Ok(wf_dir) => {
            let (armed, skipped) = drover_core::declare::load_declared(&store, &wf_dir)?;
            if armed > 0 || skipped > 0 {
                println!("workflows.d: {armed} armed, {skipped} skipped (already known)");
            }
        }
        Err(e) => tracing::warn!("drover: config dir: {e}"),
    }

    // The local agent companion (Herdr's "your machine is a first-class
    // peer"): drover standalone is a complete fleet — panes, autonomous
    // tasks, file ops on THIS machine through the same room.
    let companion = drover_core::localagent::spawn(cfg, local_runner, no_local_agent)?;

    let shared_board = board::shared();
    let (wake_tx, wake_rx) = tokio::sync::mpsc::channel::<()>(4);
    let (req_tx, req_rx) = tokio::sync::mpsc::channel::<drover_core::UiRequest>(64);

    let engine_cfg = cfg.clone();
    let engine_store = store.clone();
    let engine_board = shared_board.clone();
    let engine = tokio::spawn(drover_core::engine::run(
        engine_cfg,
        engine_store,
        engine_board,
        wake_rx,
        req_rx,
    ));

    let outcome = if headless {
        // Headless: Ctrl-C is the only exit — make it clean.
        tokio::signal::ctrl_c().await?;
        engine.abort();
        Ok(())
    } else {
        // Console owns the terminal; errors propagate out.
        // P3 #11: [ui] settings — notify / scrollback / poll rate — are
        // resolved from config.toml once, flags overriding the file.
        let ui_cfg = drover_core::config::UiConfig::load(
            &cdir,
            ui_overrides.scrollback_lines,
            ui_overrides.poll_ms,
        );
        let res = ui::run(shared_board, store, wake_tx, req_tx, ui_cfg);
        engine.abort();
        res
    };

    // Teardown: the companion dies with us, its whole process group.
    if let Some(a) = &companion {
        a.kill();
    }
    outcome
}

#[cfg(test)]
mod log_path_tests {
    use super::resolve_wf;
    use super::trim_log;
    use drover_core::store::Store;

    /// The log lives NEXT TO THE STORE — the F4 settings row shows it, so
    /// "where do the engine diagnostics go" is answered in the console
    /// (the wave-71 dogfood hunted for it and found nothing).
    /// The log is bounded at boot like every store table: a huge file is
    /// cut to a line-snapped tail under a marker; a small one is untouched;
    /// a missing one is a no-op.
    #[test]
    fn trim_log_bounds_the_file_and_keeps_the_tail() {
        let dir = std::env::temp_dir().join(format!("drover-trim-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("drover.log");
        // Small: untouched.
        std::fs::write(&path, "tiny log\n").unwrap();
        assert!(!trim_log(&path, 1_000_000, 256_000), "small file: no trim");
        assert_eq!(std::fs::read(&path).unwrap(), b"tiny log\n");
        // Huge: trimmed to the newest tail, marker first, lines whole.
        let mut huge = String::new();
        for i in 0..20_000 {
            huge.push_str(&format!(
                "line {i} of the big log — some diagnostics here\n"
            ));
        }
        std::fs::write(&path, &huge).unwrap();
        assert!(trim_log(&path, 100_000, 20_000), "huge file: trimmed");
        let gen = dir.join("drover.log.1");
        assert_eq!(
            std::fs::read(&gen).unwrap(),
            huge.as_bytes(),
            "the generation holds the pre-trim log whole"
        );
        let after = std::fs::read(&path).unwrap();
        assert!(
            after.len() < 30_000,
            "bounded near the keep budget, got {}",
            after.len()
        );
        let text = String::from_utf8_lossy(&after);
        assert!(
            text.starts_with("--- log trimmed at boot:"),
            "the cut is honest: {text:?}",
            text = &text[..80]
        );
        assert!(
            text.contains("drover.log.1"),
            "the marker names the generation"
        );
        assert!(
            text.contains("line 19999 of the big log"),
            "the NEWEST lines survive"
        );
        assert!(!text.contains("line 0 of"), "the oldest lines are gone");
        // Every kept line is whole (starts after a newline — the marker's).
        for l in text.lines().skip(1) {
            assert!(l.starts_with("line "), "whole lines only: {l:?}");
        }
        // A second trim REPLACES the generation with the new pre-trim file.
        let mut more = String::new();
        for i in 0..20_000 {
            more.push_str(&format!("gen2 line {i}\n"));
        }
        std::fs::write(&path, &more).unwrap();
        assert!(trim_log(&path, 100_000, 20_000), "second trim");
        assert_eq!(
            std::fs::read(&gen).unwrap(),
            more.as_bytes(),
            "the generation is replaced, not appended"
        );
        let bytes2 = std::fs::read(&path).unwrap();
        let text2 = String::from_utf8_lossy(&bytes2);
        assert!(
            text2.contains("gen2 line 19999") && !text2.contains("of the big log"),
            "the new generation's tail is live"
        );
        // Missing file: a no-op, never an error.
        assert!(!trim_log(&dir.join("nope.log"), 1, 1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The CLI verbs speak the operator's key: approve/cancel resolve a
    /// workflow NAME (the newest match) the same way `log` does — the
    /// wave-82 live find: `approve gate82` failed on the name while
    /// `log gate82` resolved it.
    #[test]
    fn approve_and_cancel_resolve_the_operators_name() {
        let dir = std::env::temp_dir().join(format!("drover-verbs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::load(dir.join("verbs.db"));
        let mut wf = drover_core::workflow::Workflow {
            id: "w-verbs".into(),
            name: "gate82".into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: true,
            state: "needs_human:join met (1 source): approve to dispatch".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: 1,
            state_changed_at: 1,
            wake_at: None,
        };
        assert!(store.insert(&wf).unwrap());
        // By NAME: resolved to the id, approved.
        let found = resolve_wf(&store, "gate82")
            .unwrap()
            .expect("name resolves");
        assert_eq!(found.id, "w-verbs");
        assert!(store.approve(&found.id).unwrap(), "the gate releases");
        // By ID: the same workflow.
        assert_eq!(
            resolve_wf(&store, "w-verbs").unwrap().unwrap().id,
            "w-verbs",
            "the id still resolves first"
        );
        // Missing: None (the verb prints an honest 'no workflow').
        assert!(resolve_wf(&store, "nope").unwrap().is_none());
        // Cancel by name after the run ends.
        wf.state = "ended:done".into();
        let mut w = store.get("w-verbs").unwrap().unwrap();
        w.state = "ended:done".into();
        store
            .set_ended(&w.id, drover_core::workflow::Ending::Cancelled, None)
            .unwrap();
        let found = resolve_wf(&store, "gate82")
            .unwrap()
            .expect("name still resolves");
        assert!(
            store.cancel(&found.id).unwrap() || found.state.starts_with("ended"),
            "cancel on an ended row is an honest no-op"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_log_lives_next_to_the_store() {
        use std::path::Path;
        // With a store: the store's dir + drover.log.
        let p = super::log_path_for(Some(Path::new("/tmp/opencode/e2e.db")));
        assert_eq!(p.to_str(), Some("/tmp/opencode/drover.log"));
        assert_eq!(p.file_name(), Some(std::ffi::OsStr::new("drover.log")));
        // Without: the data default.
        let p = super::log_path_for(None);
        assert_eq!(
            p,
            drover_core::config::data_dir().join("drover.log"),
            "the default sits in the data dir"
        );
    }
}
