//! `drover` — the fleet workflow console.
//!
//! Default: connect + open the board. Subcommands manage the store without a
//! connection (`arm`, `list`, `approve`, `cancel`, `dump`) — approvals land in
//! the shared SQLite and the running engine picks them up on its next tick.

mod ui;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use drover_core::{board, Config, Store, Workflow};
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

    /// Run the engine without the console (daemon mode)
    #[arg(long)]
    headless: bool,
}

#[derive(Subcommand, Debug)]
enum Cmd {
    /// Arm a new workflow (stored immediately; the running engine picks it up)
    Arm {
        /// Workflow name (shows on the board)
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
    },
    /// List workflows (all states)
    List,
    /// Approve a parked workflow (releases its gate)
    Approve { id: String },
    /// Cancel a workflow
    Cancel { id: String },
    /// Dump the store as JSON (for scripts)
    Dump,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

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

    match &cli.cmd {
        Some(cmd) => {
            manage(&cfg, &store, cmd)?;
            Ok(())
        }
        None => run_console(&cfg, store, cli.headless).await,
    }
}

/// Store-only subcommands: no relay connection needed.
fn manage(cfg: &Config, store: &Store, cmd: &Cmd) -> Result<()> {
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
        } => {
            let sources = drover_core::store::parse_sources(sources)?;
            let join = drover_core::Join::parse(join).context("--join expects all|any")?;
            let verify = verify.as_ref().map(|command| drover_core::VerifyStep {
                agent: verify_on.clone().unwrap_or_else(|| dst.clone()),
                command: command.clone(),
            });
            let wf = Workflow {
                id: uuid::Uuid::new_v4().to_string(),
                name: name.clone(),
                sources,
                join,
                dst_agent: dst.clone(),
                prompt: prompt.clone(),
                verify,
                max_iterations: (*max_iter).max(1),
                require_gate: *gate,
                state: "armed".into(),
                iterations: 0,
                fired_task: None,
                note: None,
                created_at: drover_core::now_ms(),
                state_changed_at: drover_core::now_ms(),
            };
            let id = wf.id.clone();
            store.insert(&wf).context("arm workflow")?;
            println!("armed workflow {id}");
            println!(
                "  join {} over {} source(s) → {}",
                wf.join.as_str(),
                wf.sources.len(),
                wf.dst_agent
            );
            if *gate {
                println!("  gated: run `drover approve {id}` when the board shows NEEDS YOU");
            }
            println!(
                "  watch: drover list  (engine: drover --room {} …)",
                cfg.room
            );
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
            if store.approve(id)? {
                println!("approved {id}: the engine dispatches on its next tick");
            } else {
                println!("{id} is not parked at a gate");
            }
            Ok(())
        }
        Cmd::Cancel { id } => {
            if store.cancel(id)? {
                println!("cancelled {id}");
            } else {
                println!("{id} was already ended");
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

/// Default mode: engine task + console (or headless engine).
async fn run_console(cfg: &Config, store: Arc<Store>, headless: bool) -> Result<()> {
    let shared_board = board::shared();
    let (wake_tx, wake_rx) = tokio::sync::mpsc::channel::<()>(4);

    let engine_cfg = cfg.clone();
    let engine_store = store.clone();
    let engine_board = shared_board.clone();
    let engine = tokio::spawn(drover_core::engine::run(
        engine_cfg,
        engine_store,
        engine_board,
        wake_rx,
    ));

    if headless {
        let _ = engine.await;
        return Ok(());
    }
    // Console owns the terminal; errors propagate out.
    let res = ui::run(shared_board, store, wake_tx);
    engine.abort();
    res
}
