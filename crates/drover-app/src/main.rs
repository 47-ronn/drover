//! drover-app — the desktop shell (BACKLOG #0, the Tauri turn).
//!
//! One window over the SAME core the console drives: the engine, the
//! local companion and the pane poller all live in this process; the
//! webview is a view, never a second brain. The front asks `state()`
//! once and then listens for the `state` event — pushed only when the
//! snapshot changes (the `/ws` contract, now an app event). No axum, no
//! sockets of our own: wire calls go through the engine's `UiRequest`
//! channel, the console contract, exactly as before.
//!
//! Exit contract (wave 656): closing the window (or SIGTERM) tears the
//! companion down — nothing outlives drover.

use clap::Parser;
use drover_core::{
    board::{self, SharedBoard},
    config::Config,
    localagent::LocalAgent,
    panes::{self, PaneCache},
    signals::{self, StopFlag},
    state,
    store::Store,
    UiRequest,
};
use std::sync::{Arc, Mutex};
use tauri::{Emitter, Manager};

/// The fleet the commands and the pusher read: the read-models plus the
/// engine's `UiRequest` channel. Nobody here writes the board — the
/// engine owns it (the console contract, mirrored).
#[derive(Clone)]
struct Fleet {
    board: SharedBoard,
    store: Arc<Store>,
    panes: PaneCache,
    #[allow(dead_code)] // actions (0.4) send here; today it feeds the poller
    req: tokio::sync::mpsc::Sender<UiRequest>,
}

/// `state` — the snapshot as JSON (the same shape the axum front served).
#[tauri::command]
async fn state(fleet: tauri::State<'_, Fleet>) -> Result<state::ApiState, String> {
    Ok(state::snapshot(&fleet.board, &fleet.store, &fleet.panes).await)
}

/// The push loop: snapshot ~1 Hz, emit only on change — a quiet fleet
/// must not tickle the webview every second. Exits with the stop flag.
async fn push_loop(handle: tauri::AppHandle, fleet: Fleet, stop: StopFlag) {
    let mut prev: Option<String> = None;
    while !stop.requested() {
        let snap = state::snapshot(&fleet.board, &fleet.store, &fleet.panes).await;
        let json = serde_json::to_string(&snap).unwrap_or_default();
        if prev.as_ref() != Some(&json) {
            let _ = handle.emit("state", &snap);
            prev = Some(json);
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
}

/// The companion handle, managed by the app. Tauri's exit path ends with
/// `std::process::exit` AFTER the run loop — main's own `drop` never runs
/// there, so the teardown must happen in the `RunEvent::Exit` handler
/// (the wave-656 contract: nothing outlives drover, the companion least
/// of all — an orphan re-enters the room with nobody owning it).
struct CompanionSlot(Mutex<Option<LocalAgent>>);

impl CompanionSlot {
    fn tear_down(&self) {
        if let Ok(mut slot) = self.0.lock() {
            // Drop kills the companion's whole process group.
            *slot = None;
        }
    }
}

/// The desktop shell's own CLI surface — the relay args the console
/// takes, so the app joins the SAME room as the TUI.
#[derive(Parser)]
#[command(
    name = "drover-app",
    version,
    about = "drover — the fleet, in one window (desktop shell over drover-core)"
)]
struct Cli {
    /// Relay URL (`wss://…` or `ws://…`).
    #[arg(long, env)]
    relay: Option<String>,
    /// Room name.
    #[arg(long, env)]
    room: Option<String>,
    /// Room token (the room's gate; also derives the E2E key).
    #[arg(long, env)]
    token: Option<String>,
    /// This peer's agent id (default `drover-<hostname>`).
    #[arg(long, env)]
    id: Option<String>,
    /// Display name (default `drover`).
    #[arg(long, env)]
    name: Option<String>,
    /// SQLite store path (default `~/.local/share/drover/workflows.db`).
    #[arg(long, env)]
    db: Option<std::path::PathBuf>,
    /// Do not spawn the local companion.
    #[arg(long, env = "DROVER_NO_LOCAL_AGENT")]
    no_local_agent: bool,
    /// Runner override for the local companion.
    #[arg(long, env)]
    local_runner: Option<String>,
}

fn main() {
    // rustls: exactly ONE CryptoProvider before the first TLS handshake
    // (the console's own boot rule — ring, matching remote-agents-mcp).
    let _ = rustls::crypto::ring::default_provider().install_default();

    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let cli = Cli::parse();
    let cfg = Config::resolve(
        cli.relay, cli.room, cli.token, cli.id, cli.name, None, None, cli.db,
    );
    let store = Arc::new(Store::load(cfg.db_path.clone()));
    let board = board::shared();
    let panes = PaneCache::default();

    // The companion boots like the console's: same runner, same env. Its
    // handle lives in the managed slot — the Exit handler tears it down.
    let companion =
        drover_core::localagent::spawn(&cfg, cli.local_runner.as_deref(), cli.no_local_agent)
            .unwrap_or_else(|e| {
                eprintln!("local companion failed to start: {e:#}");
                std::process::exit(1);
            });
    let companion_slot = Arc::new(CompanionSlot(Mutex::new(companion)));

    // The console's channels: wake (console actions) and req (UiRequest
    // wire calls). The front never opens a private socket.
    let (_wake_tx, wake_rx) = tokio::sync::mpsc::channel::<()>(4);
    let (req_tx, req_rx) = tokio::sync::mpsc::channel::<UiRequest>(64);
    let fleet = Fleet {
        board: board.clone(),
        store: store.clone(),
        panes: panes.clone(),
        req: req_tx.clone(),
    };

    tauri::Builder::default()
        .manage(fleet.clone())
        .manage(companion_slot.clone())
        .invoke_handler(tauri::generate_handler![state])
        .setup(move |app| {
            let handle = app.handle().clone();
            // The engine: the same loop the console and every front drive.
            let engine_board = board.clone();
            let engine_store = store.clone();
            let engine_cfg = cfg.clone();
            tauri::async_runtime::spawn(drover_core::engine::run(
                engine_cfg,
                engine_store,
                engine_board,
                wake_rx,
                req_rx,
            ));
            // Bootstrap inside the app's tokio context: the signal driver
            // (install_stop_flag) needs a reactor, and tauri's runtime is
            // only reachable from spawned tasks.
            let boot_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                let stop = signals::install_stop_flag();
                // The pane poller: the console's bounds and cadence (core).
                tauri::async_runtime::spawn(panes::poll(
                    board.clone(),
                    req_tx,
                    panes,
                    stop.clone(),
                ));
                // The push: a frame whenever the snapshot changes.
                tauri::async_runtime::spawn(push_loop(boot_handle.clone(), fleet, stop.clone()));
                // SIGTERM quits like closing the window (the wave-656 rule).
                signals::wait().await;
                boot_handle.exit(0);
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("drover-app: failed to build the tauri context")
        .run(|handle, event| {
            // The exit teardown lives HERE: tauri ends with
            // std::process::exit after this event — main never returns,
            // so a drop after .run() is dead code (found live: the first
            // E2E left the companion orphaned in the room).
            if let tauri::RunEvent::Exit = event {
                // The managed type is Arc<CompanionSlot> — looking up the
                // inner type finds nothing (found live: two TERM kills
                // both left the companion running until this matched).
                if let Some(slot) = handle.try_state::<Arc<CompanionSlot>>() {
                    slot.tear_down();
                }
            }
        });

    // A normal return (no exit event yet — window never opened): same
    // teardown, idempotent.
    companion_slot.tear_down();
}
