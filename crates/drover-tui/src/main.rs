//! `drover` — the fleet workflow console.
//!
//! Default: connect + open the board. Subcommands manage the store without a
//! connection (`arm`, `send`, `list`, `approve`, `cancel`, `log`, `inbox`,
//! `dump`) — approvals and messages land in the shared `SQLite` and the
//! running engine picks them up on its next tick.

mod agent_state;
mod copy_mode;
mod filter_line;
mod fleet_search;
mod host_picker;
mod hscroll;
mod inbox;
mod input_history;
mod input_history_tests;
mod journal;
mod jump_back;
mod jump_back_tests;
mod keys;
mod layout;
mod layout_tests;
mod log_gap;
mod modal_tests;
mod model_picker;
mod navigator;
mod notify;
mod palette;
mod paste;
mod place;
mod place_tests;
mod settings;
mod src_picker;
mod text_editor;
mod title;
mod transcript;
mod tree_tests;
mod ui;
mod wf_filter;

pub use text_editor::TextEditor;

use anyhow::Result;
use clap::{Parser, Subcommand};
use drover_core::{board, Config, Store};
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

    /// This orchestrator's agent id (default: drover-HOSTNAME)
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

    /// Agent-screen refresh cadence in ms, min 250 (overrides [ui] `poll_ms`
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
        /// Workflow name (shows on the board; the declared-file load key);
        /// with --from-file, absent = the file's value
        #[arg(long)]
        name: Option<String>,
        /// Source task "agent:task" (repeat for several)
        #[arg(long = "src")]
        sources: Vec<String>,
        /// Join semantics: all (default) or any; with --from-file, absent = the file's value
        #[arg(long)]
        join: Option<String>,
        /// Destination host for the follow-up; with --from-file, absent = the file's value
        #[arg(long)]
        dst: Option<String>,
        /// The follow-up prompt (source results are prepended);
        /// with --from-file, absent = the file's value
        #[arg(long)]
        prompt: Option<String>,
        /// Host to run the verify command on (default: --dst)
        #[arg(long)]
        verify_on: Option<String>,
        /// Verify command; exit 0 ends the workflow done, else loops
        #[arg(long)]
        verify: Option<String>,
        /// Max dispatches (default 1 = single pass); with --from-file, absent = the file's value
        #[arg(long)]
        max_iter: Option<u32>,
        /// Park at a gate until a human approves (--gate false overrides a gate in a --from-file)
        #[arg(long, num_args = 0..=1, default_missing_value = "true")]
        gate: Option<bool>,
        /// Wake condition: seconds after arming — fire even if the join is
        /// not met (a pure timer when no sources are set; a gate holds
        /// past it — the deadline parks for approval, never fires)
        #[arg(long)]
        wake_in: Option<u64>,
        /// Arm from a TOML definition (see ~/.config/drover/AGENTS.md);
        /// the flags you pass override it, the rest comes from the file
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
        /// Message body; `-` or omit reads it from stdin (pipes welcome)
        #[arg(allow_hyphen_values = true)]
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
    /// Resume tasks the engine tracks — live and ended, newest first
    /// (the F3 journal speaks them ephemerally; this is the machine's
    /// face of what the fleet is running)
    Tasks,
    /// The recorded events of a run: every arm, park, approve, fire, wake,
    /// verify, ending, delivery, reply — the run's evidence.
    Log {
        /// Workflow, task, or envelope id — a workflow name — or the 8-char
        /// handle the journal lines and board cards speak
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
    /// Block until a workflow reaches a state — the coordination verb for
    /// scripts (herdr's `agent wait`): `drover wait w --until needs_human
    /// && drover approve w` instead of a grep-poll loop. The store is the
    /// truth (read-only): the engine writes states as it ticks, so a wait
    /// with no console running simply times out honestly.
    Wait {
        /// Workflow id or name (the newest match) — same resolution as
        /// approve/cancel
        id: String,
        /// State to wait for — the row's own words: armed | needs_human |
        /// fired | done | failed | cancelled | ended (any ended:*)
        #[arg(long)]
        until: String,
        /// Give up after SECONDS (honest words + exit 3); 0 = no deadline
        #[arg(long, default_value_t = 600)]
        timeout: u64,
    },
    /// Dump the store as JSON (for scripts)
    Dump,
}

mod cli;
mod clip_tests;
mod confirm;
mod detail;
mod diag;
mod dialogs;
mod forms;
mod geometry;
mod help;
mod hosts;
mod mouse;
mod mouse_sel;
mod screen;
mod workflows;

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
    db.and_then(|p| p.parent().map(std::path::Path::to_path_buf))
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

/// Which surface this invocation routes to — decided from the raw args
/// BEFORE clap parses, because the console branch carries boot side
/// effects (the log file next to the store: `create_dir_all`, then
/// `trim_log`, then open-for-append) and clap's meta exits must not pay
/// them (the wave-1218 find, live: a bare `drover --help` created
/// `<data>/drover/drover.log` on a fresh machine — a "print and exit"
/// path that writes to disk).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Route {
    /// A store-managing verb (`list`, `dump`, …) — the machine mouth; the
    /// `Some(cmd)` arm manages it (exit codes, SIGPIPE) and tracing goes
    /// to stderr.
    Verb,
    /// `--headless`: the engine daemon, no console.
    Headless,
    /// The interactive console — the only route that owns the log file.
    Console,
    /// clap's meta exits (`--help`/`-h`/`--version`/`-V`): print and get
    /// out — side-effect-free by contract.
    Meta,
}

/// Pure routing decision. Help/version win over everything (clap would
/// print them regardless of what else is on the line). A verb word wins
/// over `--headless` (both on one line is nonsense; clap would reject it
/// — the verb's the safer guess for the log decision). `wait` is
/// INTENTIONALLY not in the verb list: it routes like the console (its
/// tracing rides the log file next to `--db`, keeping a script's stdout
/// clean) while the `Some(cmd)` arm still manages it as a verb. Unknown
/// flags (`--bogus`) also route console — the distinction is clap's to
/// make at parse time; the routing decision can't know them beforehand.
pub(crate) fn route_of(args: &[String]) -> Route {
    const SUBCOMMANDS: [&str; 9] = [
        "arm", "send", "list", "tasks", "approve", "cancel", "log", "inbox", "dump",
    ];
    if args
        .iter()
        .any(|a| matches!(a.as_str(), "--help" | "-h" | "--version" | "-V"))
    {
        return Route::Meta;
    }
    if args.iter().any(|a| SUBCOMMANDS.contains(&a.as_str())) {
        return Route::Verb;
    }
    if args.iter().any(|a| a == "--headless") {
        return Route::Headless;
    }
    Route::Console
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
    let route = route_of(&args);
    let is_console = matches!(route, Route::Console);
    let log_filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    if is_console {
        let log_path = drover_log_path();
        trim_log(&log_path, LOG_CAP, LOG_KEEP);
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)?;
        // The log names its own silent holes (BACKLOG #55, the wave-1103
        // find: an 86s subscriber stall looked like "not drawing" in
        // archaeology). Straight into the stream, not via tracing — the
        // suspect IS tracing's path.
        tracing_subscriber::fmt()
            .with_env_filter(log_filter)
            .with_writer(std::sync::Mutex::new(log_gap::GapWatch::new(file)))
            .init();
    } else {
        tracing_subscriber::fmt().with_env_filter(log_filter).init();
    }

    // ANY panic — the console thread, an engine task, a peer task — must
    // leave words in the drover log (the wave-732 lesson: one process died
    // with an EMPTY log and left archaeology instead of a reason; a tokio
    // task's JoinHandle is dropped, so without this hook its panic
    // vanishes entirely). The default hook still prints to stderr; this
    // adds the LOG line with the thread and the location.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        default_hook(info);
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("<unnamed>").to_string();
        let loc = info
            .location()
            .map(|l| l.to_string())
            .unwrap_or_else(|| "<unknown>".into());
        let payload = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| (*s).to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "boxed panic".into());
        tracing::error!("drover panic: thread {name} at {loc}: {payload}");
    }));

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
            // The machine mouth keeps the Unix pipe contract (#67): a verb
            // piped into `head` / a reader that quits early used to die in a
            // PANIC — Rust ignores SIGPIPE by default, so the first write
            // into the dead pipe raised EPIPE and `println!` turned it into
            // "failed printing to stdout" (rc 101, panic text plus a
            // tracing-subscriber complaint on stderr) where every classic
            // filter says goodbye quietly. Restore SIG_DFL for the CLI route
            // only: the verb dies by the pipe (rc 141, silent) — the way
            // cat/grep behave, and what a script's `|| alert` never needs to
            // explain. The console keeps Rust's default ON PURPOSE: its
            // writes go to the terminal, and a signal death mid-paint would
            // skip the alt-screen/raw-mode teardown and leave the user's
            // shell raw. Every verb that routes here is covered — including
            // `wait`, whatever the log-routing heuristic above decided.
            // (`drover --help | head` stays clap's own contract — the parse
            // exits inside clap before this route.)
            unsafe {
                libc::signal(libc::SIGPIPE, libc::SIG_DFL);
            }
            // The machine half of the verbs' honesty (the words speak to
            // the operator, the exit code to the script): a refused verb —
            // no such workflow, an ambiguous name, nothing parked to
            // approve, no recorded evidence — exits EXIT_REFUSED, distinct
            // from anyhow's 1 and clap's 2.
            let outcome = cli::manage(&cfg, &store, cmd, cli.config_dir.as_deref()).await?;
            if outcome == cli::CliOutcome::Refused {
                std::process::exit(cli::EXIT_REFUSED);
            }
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
    let cdir = config_dir.map_or_else(drover_core::config::config_dir, Into::into);
    let mut boot_notes: Vec<String> = Vec::new();
    match drover_core::declare::ensure_config_dir(&cdir) {
        Ok(wf_dir) => {
            let (armed, skipped, broken) = drover_core::declare::load_declared(&store, &wf_dir)?;
            if armed > 0 || skipped > 0 {
                println!("workflows.d: {armed} armed, {skipped} skipped (already known)");
            }
            // A broken declared file is the OPERATOR's business — the
            // console surfaces each reason as a boot toast (the stdout
            // line is invisible under the TUI's alternate screen).
            boot_notes.extend(broken);
        }
        Err(e) => tracing::warn!("drover: config dir: {e}"),
    }

    // The local agent companion (Herdr's "your machine is a first-class
    // peer"): drover standalone is a complete fleet — panes, autonomous
    // tasks, file ops on THIS machine through the same room.
    let companion =
        drover_core::localagent::spawn(cfg, local_runner, no_local_agent)?.map(std::sync::Arc::new);

    let shared_board = board::shared();
    // The join-watch says what the spawn line can't: a stale binary can
    // pass the version probe and join nobody — the word names the fix.
    // The respawn-watch (its sibling): a companion that DIES mid-session
    // comes back — same identity (the id-file contract), the journal
    // speaks the death and the return, the crash-fuse keeps a companion
    // that cannot live here from respawning forever.
    // The stop word: the teardown raises it BEFORE killing the child, so
    // the watch never races a respawn against a dying drover (the same
    // contract the app's Exit handler carries).
    let mut respawn_stop: Option<tokio::sync::watch::Sender<bool>> = None;
    if let Some(a) = &companion {
        let watch = drover_core::localagent::join_watch(
            shared_board.clone(),
            a.agent_id.clone(),
            a.bin_label.clone(),
            a.pid,
        );
        tokio::spawn(watch);
        let (stop_tx, respawn_stopped) = tokio::sync::watch::channel(false);
        let respawns = drover_core::localagent::respawn_watch(
            cfg.clone(),
            local_runner.map(str::to_string),
            a.clone(),
            shared_board.clone(),
            respawn_stopped,
        );
        tokio::spawn(respawns);
        respawn_stop = Some(stop_tx);
    }
    let (wake_tx, wake_rx) = tokio::sync::mpsc::channel::<()>(4);
    let (req_tx, req_rx) = tokio::sync::mpsc::channel::<drover_core::UiRequest>(64);

    // The console's liveness stamp: the loop breathes on it, the watchdog
    // reads it (console mode only — headless has no loop to watch).
    let liveness = Arc::new(std::sync::atomic::AtomicU64::new(drover_core::now_ms()));

    let engine_cfg = cfg.clone();
    let engine_store = store.clone();
    let engine_board = shared_board.clone();
    // The headless daemon owns the workflows.d live re-scan (wave 1115): no
    // UI loop to hang it on, so the engine's tick carries it. The console
    // keeps its own scan (wave 199) — its toasts read its own result.
    let engine_declared_dir = if headless {
        Some(cdir.join("workflows.d"))
    } else {
        None
    };
    let engine = tokio::spawn(drover_core::engine::run(
        engine_cfg,
        engine_store,
        engine_board,
        wake_rx,
        req_rx,
        engine_declared_dir,
    ));

    let outcome = if headless {
        // Headless: a stop signal (Ctrl-C or SIGTERM) is the only exit —
        // make it clean (wave 656: SIGTERM used to orphan the companion).
        drover_core::signals::wait().await;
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
        ui::spawn_watchdog(liveness.clone(), companion.clone());
        // The file stays the source: the console re-reads it when its
        // mtime changes (wave 197 — edits apply live, no restart).
        let reload = Some((
            cdir.clone(),
            ui_overrides.scrollback_lines,
            ui_overrides.poll_ms,
        ));
        let res = ui::run(
            shared_board,
            store,
            wake_tx,
            req_tx,
            ui_cfg,
            ui::ConsoleBoot {
                boot_notes,
                reload,
                stop: drover_core::signals::install_stop_flag(),
                liveness: liveness.clone(),
            },
        );
        engine.abort();
        res
    };

    // Teardown: the companion dies with us, its whole process group. The
    // stop word goes first — the watch stands down before the child dies.
    if let Some(a) = &companion {
        if let Some(stop) = &respawn_stop {
            let _ = stop.send(true);
        }
        a.kill();
    }
    outcome
}

#[cfg(test)]
mod log_path_tests {
    use super::trim_log;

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

#[cfg(test)]
mod agents_md_parity {
    use super::Cli;
    use clap::CommandFactory;
    use drover_core::declare::AGENTS_MD;

    /// The doc-const is the DSL's self-description (declare.rs writes it into
    /// ~/.config/drover/AGENTS.md "so any agent — or the operator — can write
    /// definitions"), so it must never lag the CLI it describes. The wave-1136
    /// find: `--verify-on` shipped in the arm subcommand without a single
    /// mention, and the `tasks`/`dump` verbs landed in README only — an agent
    /// reading the file could not know either exists. The parity guard fires
    /// on the next flag or verb that grows undocumented.
    #[test]
    fn every_arm_flag_is_documented_in_agents_md() {
        let cmd = Cli::command();
        let arm = cmd
            .find_subcommand("arm")
            .expect("the arm subcommand exists");
        let mut missing = Vec::new();
        for arg in arm.get_arguments() {
            if let Some(long) = arg.get_long() {
                let flag = format!("--{long}");
                if !AGENTS_MD.contains(flag.as_str()) {
                    missing.push(flag);
                }
            }
        }
        assert!(
            missing.is_empty(),
            "arm flags not documented in AGENTS.md: {missing:?}"
        );
    }

    #[test]
    fn every_cli_verb_is_named_in_agents_md() {
        let mut missing = Vec::new();
        for sub in Cli::command().get_subcommands() {
            if sub.is_hide_set() || sub.get_name() == "help" {
                continue;
            }
            let name = sub.get_name().to_string();
            let verb = format!("drover {name}");
            if !AGENTS_MD.contains(verb.as_str()) {
                missing.push(name);
            }
        }
        assert!(
            missing.is_empty(),
            "CLI verbs not named in AGENTS.md: {missing:?}"
        );
    }
}

#[cfg(test)]
mod route_tests {
    use super::{route_of, Route};

    fn a(args: &[&str]) -> Vec<String> {
        args.iter().map(|s| s.to_string()).collect()
    }

    /// The routing truth table (the wave-1218 root: the decision moved out
    /// of main's inline heuristic so the meta path could stop paying the
    /// console branch's boot side effects).
    #[test]
    fn the_route_truth_table() {
        // Bare invocation = the console.
        assert_eq!(route_of(&a(&[])), Route::Console);
        // Verb words route to the machine mouth, wherever they sit.
        assert_eq!(route_of(&a(&["list"])), Route::Verb);
        assert_eq!(route_of(&a(&["--db", "/tmp/x.db", "list"])), Route::Verb);
        assert_eq!(route_of(&a(&["arm", "--name", "w"])), Route::Verb);
        // Headless daemon.
        assert_eq!(route_of(&a(&["--headless"])), Route::Headless);
        assert_eq!(
            route_of(&a(&["--headless", "--room", "dev"])),
            Route::Headless
        );
        // Meta exits win over everything — clap would print them regardless.
        for meta in ["--help", "-h", "--version", "-V"] {
            assert_eq!(route_of(&a(&[meta])), Route::Meta, "{meta} alone");
            assert_eq!(route_of(&a(&[meta, "list"])), Route::Meta, "{meta} + verb");
            assert_eq!(
                route_of(&a(&["--db", "x", meta])),
                Route::Meta,
                "verb + {meta}"
            );
        }
        // `wait` INTENTIONALLY routes console (its tracing rides the log
        // next to --db; the verb arm still manages it).
        assert_eq!(
            route_of(&a(&["wait", "w", "--until", "done"])),
            Route::Console
        );
        // Unknown flags route console — clap decides at parse time.
        assert_eq!(route_of(&a(&["--bogus"])), Route::Console);
    }
}
