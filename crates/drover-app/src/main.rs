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
    terminal, UiRequest,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{Emitter, Manager};

/// The front's first `state()` call — the proof the webview loaded the
/// embedded front and its JS runs. Waves 659/660 burned on a white
/// window that said nothing; wave 663 root-caused the pixel block
/// system-level (WebKit compositing, a bare-repro fact) — which makes
/// the JS↔core handshake the only live signal left on such machines,
/// and its absence a diagnosis instead of a mystery.
static FRONT_ALIVE: AtomicBool = AtomicBool::new(false);

/// The log line for the front's FIRST `state()` call (None = warm).
fn first_state_call_log(prev: bool) -> Option<&'static str> {
    (!prev)
        .then_some("front is alive: the webview called state() — embedded assets loaded, JS runs")
}

/// The operator line for a webview that never asked for state: the front
/// did not load — a dead web process, or nothing was served for the
/// page. Pinned by test: the self-check hint must survive refactors.
/// Wave 663 correction: assets embed in EVERY cargo build (the old
/// `custom-protocol` white-window story was the compositing bug
/// misread) — so a silent webview is a real failure, not a build flag.
fn missing_front_message() -> &'static str {
    "webview never called state() in 15s — the front did not load \
     (dead web process, or nothing served for the page): run with \
     RUST_LOG=info; a healthy boot logs `front is alive`"
}

/// The fleet the commands and the pusher read: the read-models, the
/// engine's `UiRequest` channel, and the engine's wake (a store decision
/// — approve/cancel — must not wait out the tick). Nobody here writes
/// the board — the engine owns it (the console contract, mirrored).
#[derive(Clone)]
struct Fleet {
    board: SharedBoard,
    store: Arc<Store>,
    panes: PaneCache,
    #[allow(dead_code)] // actions (0.4) send here; today it feeds the poller
    req: tokio::sync::mpsc::Sender<UiRequest>,
    /// The console's wake channel: y/x write the store directly (the
    /// console's own contract) and nudge the engine's tick.
    wake: tokio::sync::mpsc::Sender<()>,
}

/// `state` — the snapshot as JSON (the same shape the axum front served).
#[tauri::command]
async fn state(fleet: tauri::State<'_, Fleet>) -> Result<state::ApiState, String> {
    if let Some(line) = first_state_call_log(FRONT_ALIVE.swap(true, Ordering::Relaxed)) {
        tracing::info!("{line}");
    }
    Ok(state::snapshot(&fleet.board, &fleet.store, &fleet.panes).await)
}

/// `front_report` — the front's log door (0.6): the compozy app doesn't
/// call `state()` (their transport is fetch, not the shell's snapshot
/// invoke), so the health-check rebinds here: the bridge reports its
/// install and every API call it sees — the app log carries the
/// registry of what their views really ask. Diagnostic only.
#[tauri::command]
async fn front_report(view: String, detail: String) -> Result<(), String> {
    tracing::info!(view = %view, detail = %detail, "front report");
    Ok(())
}

/// `journal_tail` — the activity feed's history door (0.6 slice 11): the
/// board's journal tail (newest first) — the same words the console's F3
/// shows. The log carries the byte counts, never the lines themselves
/// (fleet events are public, but the log stays about counts).
#[tauri::command]
async fn journal_tail(
    fleet: tauri::State<'_, Fleet>,
    limit: Option<usize>,
) -> Result<Vec<drover_core::board::JournalLine>, String> {
    let board = fleet.board.read().await;
    let tail = board
        .journal
        .iter()
        .take(limit.unwrap_or(200).clamp(1, board::JOURNAL_BOARD_CAP))
        .cloned()
        .collect::<Vec<_>>();
    tracing::info!(lines = tail.len(), "journal_tail");
    Ok(tail)
}

/// `pane_send` — the terminal's typing door (0.3 slice 2): the front's
/// keys ride the engine's UiRequest channel to the pane. The core
/// resolves the owning agent and guards send-only; the log carries the
/// target and the byte counts, never the typed text (a screen's
/// privacy is a screen's privacy).
#[tauri::command]
async fn pane_send(
    fleet: tauri::State<'_, Fleet>,
    target: String,
    text: String,
    keys: Option<String>,
) -> Result<(), String> {
    tracing::info!(
        target = %target,
        chars = text.len(),
        keys = keys.as_deref().unwrap_or(""),
        "pane_send"
    );
    terminal::pane_send(
        &fleet.board,
        &fleet.panes,
        &fleet.req,
        &target,
        &text,
        keys.as_deref(),
    )
    .await
}

/// `pane_scrollback` — the terminal's history door (0.3 slice 3): the
/// scrolled screen reads `PaneRead { history }` — the console's own
/// scrolled read through the UiRequest channel. The log carries the
/// target and the byte count, never the text (a screen's privacy is a
/// screen's privacy, history included).
#[tauri::command]
async fn pane_scrollback(
    fleet: tauri::State<'_, Fleet>,
    target: String,
    history: u32,
) -> Result<String, String> {
    let text =
        terminal::pane_scrollback(&fleet.board, &fleet.panes, &fleet.req, &target, history).await?;
    tracing::info!(target = %target, bytes = text.len(), "pane_scrollback");
    Ok(text)
}

/// `dialog_resume` — the fleet card's resume door (0.7): continue one of
/// the host's own dialogs as an autonomous task (`SessionResume`), the
/// console's resume form over the same UiRequest channel. The core
/// refuses an empty prompt and a send-only host before the wire. The
/// log carries the host, provider, dialog id and the byte count — never
/// the prompt itself (what you tell an agent is the task's business).
#[tauri::command]
async fn dialog_resume(
    fleet: tauri::State<'_, Fleet>,
    agent: String,
    provider: String,
    id: String,
    prompt: String,
) -> Result<String, String> {
    let task = drover_core::tasks::dialog_resume(
        &fleet.board,
        &fleet.req,
        &agent,
        &provider,
        &id,
        &prompt,
    )
    .await?;
    tracing::info!(
        agent = %agent,
        provider = %provider,
        dialog = %id,
        task = %task,
        chars = prompt.len(),
        "dialog_resume"
    );
    Ok(task)
}

/// `dialog_cancel` — the session page's stop door (0.6 slice 18): cancel
/// the autonomous task the app's composer send queued for a dialog
/// (`TaskCancel` over the same UiRequest channel — the engine's own
/// cancel verb). The core refuses a send-only host before the wire; a
/// task already gone is the same honest stop. The log carries the host
/// and the task id — never dialog text.
#[tauri::command]
async fn dialog_cancel(
    fleet: tauri::State<'_, Fleet>,
    agent: String,
    task: String,
) -> Result<(), String> {
    drover_core::tasks::dialog_cancel(&fleet.board, &fleet.req, &agent, &task).await?;
    tracing::info!(agent = %agent, task = %task, "dialog_cancel — the host's task is stopped");
    Ok(())
}

/// `dialog_steer` — the queue strip's steer verb (0.6 slice 19): inject
/// the operator's line into the RUNNING task the composer's send queued
/// (`TaskInput` — a line to its stdin, the fleet's own steering word).
/// The core refuses an empty line and a send-only host before the wire.
/// The log carries the host, the task id and the byte count — never the
/// line itself (what you tell an agent is the task's business).
#[tauri::command]
async fn dialog_steer(
    fleet: tauri::State<'_, Fleet>,
    agent: String,
    task: String,
    text: String,
) -> Result<(), String> {
    drover_core::tasks::dialog_steer(&fleet.board, &fleet.req, &agent, &task, &text).await?;
    tracing::info!(
        agent = %agent,
        task = %task,
        chars = text.len(),
        "dialog_steer — the line rides into the running task's stdin"
    );
    Ok(())
}

/// `wf_approve` — the board's `y` (0.4): release a gate a human has read.
/// The store IS the workflow truth and the write is LOCAL — exactly the
/// console's `y` (no wire, no UiRequest; the engine ticks the row and
/// dispatches). The wake saves the tick's wait; a row not parked at a
/// gate answers an honest `false`.
#[tauri::command]
async fn wf_approve(fleet: tauri::State<'_, Fleet>, id: String) -> Result<bool, String> {
    wf_approve_impl(&fleet, &id)
}

fn wf_approve_impl(fleet: &Fleet, id: &str) -> Result<bool, String> {
    let ok = fleet.store.approve(id).map_err(|e| e.to_string())?;
    if ok {
        tracing::info!(id = %id, "wf approve — gate released, engine nudged");
        let _ = fleet.wake.try_send(());
    }
    Ok(ok)
}

/// `wf_cancel` — the board's `x` (0.4): end a live workflow as
/// `cancelled`. Same local-store contract as the console's `x` (the
/// front confirms before this door opens); already-ended rows answer an
/// honest `false` — idempotent per ending, the store's own rule.
#[tauri::command]
async fn wf_cancel(fleet: tauri::State<'_, Fleet>, id: String) -> Result<bool, String> {
    wf_cancel_impl(&fleet, &id)
}

fn wf_cancel_impl(fleet: &Fleet, id: &str) -> Result<bool, String> {
    let ok = fleet.store.cancel(id).map_err(|e| e.to_string())?;
    if ok {
        tracing::info!(id = %id, "wf cancel — ended:cancelled, engine nudged");
        let _ = fleet.wake.try_send(());
    }
    Ok(ok)
}

/// `wf_transcript` — the `t` door (0.4): a fired workflow's full task
/// truth (output / error / exit) read with `TaskGet` from its
/// destination — the console's transcript, the same 30 s user-verb
/// bound. The verify journal rides beside the task (store read, no
/// wire): the WHY behind the verdict, the same words the console paints
/// below the output. The log carries the workflow id and byte counts,
/// never the task's output.
#[derive(serde::Serialize)]
pub struct TranscriptReply {
    pub task: drover_core::remote_agents_shared::AutonomousTask,
    pub verify: Vec<String>,
}

async fn wf_transcript_impl(fleet: &Fleet, id: &str) -> Result<TranscriptReply, String> {
    let task =
        drover_core::tasks::wf_transcript(&fleet.store, &fleet.board, &fleet.req, id).await?;
    let verify = drover_core::tasks::verify_journal(&fleet.store, id);
    tracing::info!(
        wf = %id,
        task = %task.id,
        bytes = task.result.as_deref().map_or(0, |s| s.len())
            + task.error.as_deref().map_or(0, |s| s.len()),
        "wf_transcript"
    );
    Ok(TranscriptReply { task, verify })
}

#[tauri::command]
async fn wf_transcript(
    fleet: tauri::State<'_, Fleet>,
    id: String,
) -> Result<TranscriptReply, String> {
    wf_transcript_impl(&fleet, &id).await
}

/// The push loop: snapshot ~1 Hz, emit only on change — a quiet fleet
/// must not tickle the webview every second. Exits with the stop flag.
/// The NEEDS YOU walk rides the same cadence (0.5 slice 1): the core
/// once-per-transition decision, the desktop as the channel — a
/// workflow parked on a human is heard even when the window is on
/// another desktop. The first snapshot seeds silently (history is not
/// news); a re-park is news again.
async fn push_loop(handle: tauri::AppHandle, fleet: Fleet, stop: StopFlag) {
    use tauri_plugin_notification::NotificationExt;
    let mut prev: Option<String> = None;
    let mut notif_prev: Option<drover_core::needs_you::SeenStates> = None;
    // The journal push (0.6 slice 11): the previous tail, seeded on the
    // first beat — history is not news (the same rule the snapshot's
    // first frame follows); every beat after emits only what moved.
    let mut journal_prev: Option<Vec<drover_core::board::JournalLine>> = None;
    while !stop.requested() {
        let snap = state::snapshot(&fleet.board, &fleet.store, &fleet.panes).await;
        let journal_now = fleet.board.read().await.journal.clone();
        if let Some(prev_journal) = &journal_prev {
            let fresh = board::journal_new_lines(prev_journal, &journal_now);
            if !fresh.is_empty() {
                tracing::info!(lines = fresh.len(), "journal push: new fleet events");
                let _ = handle.emit("journal", &fresh);
            }
        }
        journal_prev = Some(journal_now);
        let cur: Vec<drover_core::needs_you::WfSnapshot> = snap
            .workflows
            .iter()
            .map(|w| drover_core::needs_you::WfSnapshot {
                id: &w.id,
                name: &w.name,
                state: &w.state,
            })
            .collect();
        for n in drover_core::needs_you::needs_you_transitions(notif_prev.as_ref(), &cur) {
            let note = snap
                .workflows
                .iter()
                .find(|w| w.id == n.id)
                .and_then(|w| w.note.as_deref());
            let body = notification_body(&n.name, note);
            tracing::info!(wf = %n.id, name = %n.name, body = %body, "needs you — desktop notification");
            if let Err(e) = handle
                .notification()
                .builder()
                .title("drover — NEEDS YOU")
                .body(&body)
                .show()
            {
                tracing::warn!(wf = %n.id, error = %e, "desktop notification failed");
            }
        }
        notif_prev = Some(
            snap.workflows
                .iter()
                .map(|w| (w.id.clone(), w.state.clone()))
                .collect(),
        );
        let json = serde_json::to_string(&snap).unwrap_or_default();
        if prev.as_ref() != Some(&json) {
            let _ = handle.emit("state", &snap);
            prev = Some(json);
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
}

/// The toast's body (0.5): the console's words (`drover: {name} needs
/// you`), and the note's first line rides — the WHY a human reads
/// before deciding to switch desktops. One line, engine-stripped notes
/// are trusted; the cut marks a long one.
fn notification_body(name: &str, note: Option<&str>) -> String {
    let mut body = format!("drover: {name} needs you");
    if let Some(line) = note
        .and_then(|n| n.lines().next())
        .map(str::trim)
        .filter(|l| !l.is_empty())
    {
        body.push('\n');
        body.push_str(&line.chars().take(120).collect::<String>());
    }
    body
}

/// The terminal stream (0.3, slice 1 — read-only): the cache the pane
/// poller fills is scanned ~1 Hz; changed screens leave as compozy v3
/// `output` frames, vanished panes as `exit` — the app is the ONLY
/// emitter (the front never polls, never opens a socket of its own).
/// Logs carry the target and byte count, never the screen text.
async fn terminal_loop(handle: tauri::AppHandle, panes: PaneCache, stop: StopFlag) {
    let mut prev: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    while !stop.requested() {
        for frame in terminal::output_frames(&mut prev, &panes.screens()) {
            match &frame {
                terminal::TerminalFrame::Output { target, data } => {
                    tracing::info!(target = %target, bytes = data.len(), "terminal frame: output");
                }
                terminal::TerminalFrame::Exit { target } => {
                    tracing::info!(target = %target, "terminal frame: exit");
                }
            }
            let _ = handle.emit("terminal", &frame);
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
    let (wake_tx, wake_rx) = tokio::sync::mpsc::channel::<()>(4);
    let (req_tx, req_rx) = tokio::sync::mpsc::channel::<UiRequest>(64);
    let fleet = Fleet {
        board: board.clone(),
        store: store.clone(),
        panes: panes.clone(),
        req: req_tx.clone(),
        wake: wake_tx,
    };

    tauri::Builder::default()
        .manage(fleet.clone())
        .manage(companion_slot.clone())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(tauri::generate_handler![
            state,
            front_report,
            journal_tail,
            pane_send,
            pane_scrollback,
            wf_approve,
            wf_cancel,
            wf_transcript,
            dialog_resume,
            dialog_cancel,
            dialog_steer
        ])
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
                    panes.clone(),
                    stop.clone(),
                ));
                // The push: a frame whenever the snapshot changes.
                tauri::async_runtime::spawn(push_loop(boot_handle.clone(), fleet, stop.clone()));
                // The terminal: v3 frames on screen change (0.3, read-only).
                tauri::async_runtime::spawn(terminal_loop(
                    boot_handle.clone(),
                    panes,
                    stop.clone(),
                ));
                // The white window must TALK (663): a webview that never
                // asks for state means the front did not load — a dead
                // web process or nothing served for the page (assets
                // embed in every build; the old custom-protocol story
                // was the compositing bug misread). Normal boots call
                // state() within the first second.
                tauri::async_runtime::spawn(async {
                    tokio::time::sleep(std::time::Duration::from_secs(15)).await;
                    if !FRONT_ALIVE.load(Ordering::Relaxed) {
                        tracing::error!("{}", missing_front_message());
                    }
                });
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

#[cfg(test)]
mod boot_tests {
    use super::*;

    // --- the board's y/x (0.4): the store decisions, through the real
    // --- command doors ------------------------------------------------------

    fn fleet_with_store(tag: &str) -> (Fleet, Arc<Store>) {
        let dir = std::env::temp_dir().join(format!("drover-app-test-{tag}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = Arc::new(Store::load(dir.join("wf.db")));
        let (wake, _wake_rx) = tokio::sync::mpsc::channel(4);
        let (req, _req_rx) = tokio::sync::mpsc::channel(4);
        let fleet = Fleet {
            board: board::shared(),
            store: store.clone(),
            panes: PaneCache::default(),
            req,
            wake,
        };
        (fleet, store)
    }

    fn gated_row(id: &str, name: &str) -> drover_core::workflow::Workflow {
        use drover_core::workflow::{Join, Workflow};
        Workflow {
            id: id.into(),
            name: name.into(),
            sources: vec![],
            join: Join::All,
            dst_agent: "local".into(),
            prompt: "say the marker".into(),
            verify: None,
            max_iterations: 1,
            require_gate: true,
            state: "armed".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: drover_core::now_ms(),
            state_changed_at: drover_core::now_ms(),
            wake_at: None,
        }
    }

    #[tokio::test]
    async fn wf_approve_releases_a_gate_and_refuses_an_ungated_row() {
        let (fleet, store) = fleet_with_store("approve");
        store.insert(&gated_row("w-a", "approve-me")).unwrap();
        store.set_needs_human("w-a", "gate").unwrap();

        let yes = wf_approve_impl(&fleet, "w-a").expect("the store write must not fail");
        assert!(yes, "a gated row approves");
        let state = store.get("w-a").unwrap().unwrap().state_of().unwrap();
        assert!(
            matches!(state, drover_core::workflow::WfState::Approved),
            "the gate is released in the store: {state:?}"
        );

        let no = wf_approve_impl(&fleet, "w-a").expect("the store write must not fail");
        assert!(!no, "approving twice is an honest false, not an error");
    }

    #[tokio::test]
    async fn wf_cancel_ends_a_live_row_and_is_honest_about_ended_ones() {
        let (fleet, store) = fleet_with_store("cancel");
        store.insert(&gated_row("w-x", "cancel-me")).unwrap();

        let yes = wf_cancel_impl(&fleet, "w-x").expect("the store write must not fail");
        assert!(yes, "a live row cancels");
        let state = store.get("w-x").unwrap().unwrap().state_of().unwrap();
        assert!(
            matches!(
                state,
                drover_core::workflow::WfState::Ended {
                    ending: drover_core::workflow::Ending::Cancelled
                }
            ),
            "the row is ended:cancelled: {state:?}"
        );

        let no = wf_cancel_impl(&fleet, "w-x").expect("the store write must not fail");
        assert!(!no, "cancelling a dead row is an honest false");
    }

    // --- the t door's reply (0.4): task truth + the verify journal ---------

    fn agent_cmd(id: &str, name: &str) -> drover_core::remote_agents_shared::AgentInfo {
        use drover_core::remote_agents_shared::{AgentInfo, AgentMode};
        AgentInfo {
            id: id.into(),
            name: name.into(),
            mode: AgentMode::Bypass,
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "kkk".into(),
            tags: vec![],
            platform: Default::default(),
            autonomous: false,
            accepts_commands: true,
            connected_at: 1,
            version: String::new(),
            session_id: None,
            update_available: None,
            connections: None,
        }
    }

    #[tokio::test]
    async fn wf_transcript_reply_carries_the_task_and_the_verify_journal() {
        use drover_core::remote_agents_shared::{Command, CommandResult};
        use drover_core::UiRequest;

        let dir = std::env::temp_dir().join("drover-app-test-transcript");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = Arc::new(Store::load(dir.join("wf.db")));
        let (wake, _wake_rx) = tokio::sync::mpsc::channel(4);
        let (req, mut req_rx) = tokio::sync::mpsc::channel(4);
        let fleet = Fleet {
            board: board::shared(),
            store: store.clone(),
            panes: PaneCache::default(),
            req,
            wake,
        };

        let mut wf = gated_row("w-tr", "transcript-me");
        wf.require_gate = false;
        wf.state = "fired".into();
        wf.iterations = 1;
        wf.fired_task = Some("task-669".into());
        store.insert(&wf).unwrap();
        store
            .record(
                "verify",
                "w-tr",
                "$ echo MARKER-669-VERIFY\nexit 0\nMARKER-669-VERIFY",
            )
            .unwrap();
        store
            .record("message", "w-tr", "unrelated noise stays out")
            .unwrap();
        {
            let mut b = fleet.board.write().await;
            b.agents.push(agent_cmd("local-id", "local"));
        }

        let responder = tokio::spawn(async move {
            if let Some(UiRequest::Cmd { agent, cmd, reply }) = req_rx.recv().await {
                assert_eq!(agent, "local", "the read rides to the destination");
                assert!(
                    matches!(cmd, Command::TaskGet { .. }),
                    "the console's wired read"
                );
                let _ = reply.send(Ok(CommandResult::Task {
                    task: serde_json::from_value(serde_json::json!({
                        "id": "task-669",
                        "prompt": "say the marker",
                        "status": "done",
                        "result": "MARKER-669-DONE\n",
                        "exit_code": 0,
                        "created_at": 1
                    }))
                    .unwrap(),
                }));
            }
        });

        let reply = wf_transcript_impl(&fleet, "w-tr")
            .await
            .expect("the live door");
        responder.await.expect("the responder must not panic");
        assert_eq!(reply.task.id, "task-669");
        assert!(
            reply.verify.len() >= 3,
            "the journal rides beside the task, not after a second ask: {:?}",
            reply.verify
        );
        assert_eq!(
            reply.verify[1], "── verify journal ──",
            "the console's header word"
        );
        assert!(
            reply.verify.iter().any(|l| l.contains("MARKER-669-VERIFY")),
            "the WHY rides verbatim"
        );
        assert!(
            !reply.verify.iter().any(|l| l.contains("unrelated")),
            "only verify events ride"
        );
    }

    #[test]
    fn the_first_state_call_logs_once_and_the_second_is_quiet() {
        assert!(
            first_state_call_log(false).is_some(),
            "the first call must speak"
        );
        assert!(
            first_state_call_log(true).is_none(),
            "warm calls stay quiet"
        );
    }

    #[test]
    fn the_silent_webview_hint_names_both_the_symptom_and_the_self_check() {
        let m = missing_front_message();
        assert!(m.contains("state()"), "the missed call must be named: {m}");
        assert!(
            m.contains("front is alive"),
            "the self-check answer must be named: {m}"
        );
        assert!(
            m.contains("RUST_LOG"),
            "the way to see it must be named: {m}"
        );
    }

    #[test]
    fn the_boot_flag_starts_cold() {
        // Pins the contract the watchdog relies on: a fresh process has
        // not heard from the front (a flipped initializer would silence
        // the 659-trap diagnosis forever).
        assert!(!FRONT_ALIVE.load(Ordering::Relaxed));
    }

    // --- the desktop NEEDS YOU toast (0.5 slice 1) -------------------------

    #[test]
    fn the_notification_body_speaks_the_console_s_words_and_rides_the_why() {
        assert_eq!(
            notification_body("w671", None),
            "drover: w671 needs you",
            "no note — the console's words alone"
        );
        assert_eq!(
            notification_body("w671", Some("no sources — vacuously met")),
            "drover: w671 needs you\nno sources — vacuously met",
            "the WHY rides: the human reads it before switching"
        );
        assert_eq!(
            notification_body("w671", Some("first line\nsecond line")),
            "drover: w671 needs you\nfirst line",
            "one line only — a toast is not a transcript"
        );
        assert_eq!(
            notification_body("w671", Some("   ")),
            "drover: w671 needs you",
            "a blank note is no note"
        );
        let long = "x".repeat(200);
        let body = notification_body("w671", Some(&long));
        assert_eq!(
            body.chars().count(),
            22 + 120 + 1,
            "the cut marks the long tail"
        );
        assert!(body.ends_with('x'));
    }
}
