//! The console — drover as a **wrapper around agents** (the herdr-app lesson):
//! the main area IS the agent's terminal (live pane screen via `pane_read`,
//! typing goes straight into it via `pane_send`), a quiet sidebar for the
//! fleet, and a board for workflows (the drover lesson: NEEDS YOU is the
//! only loud thing on the screen). Three views — Screen / Workflows /
//! Models — switched with 1/2/3 or Tab; `?` (F1) shows help.
//!
//! ```text
//! ┌ drover ● room iwej … ────────────────────────────────────────────┐
//! │ AGENTS         │ [1] SCREEN        agent's terminal, live:      │
//! │ ◆ local    ▮   │  $ opencode        ← pane_read (1 Hz)          │
//! │   kkk           │  ▍                 typing goes into it         │
//! │                 │ ──────────────────────────────────────────── │
//! │ NEEDS YOU       │ input ▏ hello_                                   │
//! ├─────────────────┴────────────────────────────────────────────────┤
//! │ [screen] tab cycles views · F1 help · ctrl+q quit                │
//! └──────────────────────────────────────────────────────────────────┘
//! ```
//!
//! Views:
//! - **Screen** — the agent wrapper: ↑/↓ pick agent, ←/→ pick its pane,
//!   type + ⏎ to send a line into the pane, Ctrl+P start a pane,
//!   Ctrl+K kill it.
//! - **Workflows** — the board, grouped by state (NEEDS YOU / RUNNING /
//!   VERIFYING / WAITING / ENDED): y approve, x cancel, a arm, s message,
//!   ⏎ details.
//! - **Hosts** — the fleet's hosts as they really are: CLIs, models, keys,
//!   and the host's EXISTING dialogs (auto-indexed at startup via the
//!   remote agent's own history index — nobody presses "detect"):
//!   ⏎ dialogs (pick → resume), / search the whole history,
//!   S search the whole fleet · m model · K key · d re-scan.
//!
//! Everywhere: 1/2/3 switch views, Tab cycles, F1 help, Ctrl+Q quit.

use anyhow::{anyhow, Result};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use drover_core::workflow::WfState;
use drover_core::{models, AgentKind, Board, SharedBoard, Store, UiRequest, Workflow};
// The subtree's paint vocabulary: render children (render/render_modal/
// panes/fleet/jobs) call `Span`/`Line`/`Layout`/… bare — an ancestor's
// bindings are in their scope (Rust privacy is a subtree).
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Layout, Rect},
    style::{Color, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph, Wrap},
    Terminal,
};
use std::sync::Arc;
use tokio::sync::mpsc;

use crate::agent_state::{self, AgentState};
use crate::copy_mode::{self, CopyState, Pos};
use crate::keys;
use crate::palette::{self, Cmd};
use crate::text_editor::TextEditor;

// The product spine lives beside the console by domain (0.12 slices 2–4):
// `impl Ui` continues in the children — Rust privacy is a subtree, so a
// child sees the console's private fields and its methods stay callable
// unchanged from every call site. The paint half (render/render_modal)
// keeps its names importable as `crate::ui::X` for the crate modules and
// the test families: board_rows is re-exported (workflows.rs/mouse.rs
// call it by that path), the rest ride the subtree globs. The shared
// widget library (widgets.rs) rides the same law: re-exported, so the
// crate's `crate::ui::toast`-style imports stay put.
mod board_notes;
mod fleet;
mod jobs;
mod paint_watch;
mod panes;
mod place;
mod reaim;
mod render;
mod render_modal;
mod screen_view;
// pub(crate): tree_tests.rs (a crate-root family) imports the module's
// own path — build_tree/TreeRow ride it, not the ui re-export.
pub(crate) mod tree;
mod widgets;

pub(crate) use render::board_rows;
use render::render;

/// The console's concrete terminal: ratatui over the byte-watching
/// stdout — the flush eye lives in the backend's writer (wave 1103).
type ConsoleTerminal = Terminal<CrosstermBackend<paint_watch::WatchWriter<std::io::Stdout>>>;

/// `ratatui::init()`'s exact steps, repeated so the backend writes
/// through [`paint_watch::WatchWriter`]: raw mode, alternate screen, and
/// a panic hook that restores the terminal before calling the previous
/// one (0.29 keeps its `set_panic_hook` private). An init failure after
/// raw mode restores what it can before returning.
fn init_console_terminal(frame_watch: Arc<paint_watch::FrameWatch>) -> Result<ConsoleTerminal> {
    let original_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = crossterm::terminal::disable_raw_mode();
        let _ = crossterm::execute!(std::io::stdout(), crossterm::terminal::LeaveAlternateScreen);
        original_hook(info);
    }));
    let guard = || -> Result<ConsoleTerminal> {
        crossterm::terminal::enable_raw_mode()?;
        crossterm::execute!(std::io::stdout(), crossterm::terminal::EnterAlternateScreen)?;
        let backend = CrosstermBackend::new(paint_watch::WatchWriter::new(
            std::io::stdout(),
            frame_watch,
        ));
        Ok(Terminal::new(backend)?)
    };
    match guard() {
        Ok(t) => Ok(t),
        Err(e) => {
            let _ = crossterm::terminal::disable_raw_mode();
            let _ =
                crossterm::execute!(std::io::stdout(), crossterm::terminal::LeaveAlternateScreen);
            Err(e)
        }
    }
}

/// Entry (async main): spawn the console thread.
pub fn run(
    board: SharedBoard,
    store: Arc<Store>,
    wake: mpsc::Sender<()>,
    req: mpsc::Sender<UiRequest>,
    cfg: drover_core::config::UiConfig,
    boot: ConsoleBoot,
) -> Result<()> {
    std::thread::Builder::new()
        .name("drover-console".into())
        .spawn(move || {
            let frame_watch = paint_watch::FrameWatch::new();
            let mut terminal = match init_console_terminal(frame_watch.clone()) {
                Ok(t) => t,
                Err(e) => {
                    tracing::error!("drover console: the terminal init failed: {e:#}");
                    return Err(e);
                }
            };
            // Mouse: click a host / a workflow row, wheel to scroll. Capture
            // is best-effort — a dumb terminal must not break the console.
            let _ = crossterm::execute!(std::io::stdout(), crossterm::event::EnableMouseCapture);
            // Bracketed paste (wave 728): the terminal wraps a paste in
            // DCS 200/201 and crossterm delivers it as ONE Event::Paste —
            // without this a paste arrived as a burst of keys (a newline
            // inside submitted the form / fired the compose line halfway
            // through, a Tab switched views). Best-effort like mouse
            // capture: a dumb terminal must not break the console.
            let _ = crossterm::execute!(std::io::stdout(), crossterm::event::EnableBracketedPaste);
            let result = app(
                &mut terminal,
                board,
                store,
                wake,
                req,
                cfg,
                boot,
                &frame_watch,
            );
            let _ = crossterm::execute!(std::io::stdout(), crossterm::event::DisableBracketedPaste);
            let _ = crossterm::execute!(std::io::stdout(), crossterm::event::DisableMouseCapture);
            ratatui::restore();
            // THE TAB BAR FORGETS US: a console that quit (or died) must not
            // keep shouting `!! N needs you` in a title bar nobody drives
            // any more — the restore word is plain `drover` (the same dual
            // raw+passthrough write as the live title).
            emit_title(&crate::title::osc0_bytes(
                crate::title::RESTORE,
                crate::notify::detect_caps_env().tmux,
            ));
            match result {
                Err(ref e) if is_quit(e) => Ok(()),
                Err(ref e) => {
                    // A console death must leave WORDS in the log — the
                    // stderr one-liner never reached the redirected log as
                    // evidence (the wave-732 lesson), and the full chain is
                    // what the next session reads first.
                    tracing::error!("drover console exited: {e:#}");
                    result
                }
                other => other,
            }
        })
        .expect("spawn console thread")
        .join()
        .map_err(|_| anyhow!("console thread panicked"))
        .and_then(|r| r)
}

const QUIT: &str = "__drover_quit__";

/// The pty can die under the console: the tmux SERVER killed (its death
/// HUPs the pane's shell, not us), a terminal closed in a way the kernel
/// does not translate into SIGHUP. Then the loop spins forever on a
/// hung-up slave: crossterm's poll keeps answering "no event", ratatui's
/// diff stays empty so no write ever trips EIO, every `?` stays quiet —
/// the console becomes a zombie drawing to nothing with the companion
/// captive (the wave-828 finding, diagnosed live: console thread RUNNING
/// at wchan=0 for minutes, fd 0 a deleted pts, zero words in the log,
/// watchdog happy — the loop breathes). One poll(2) per tick with a zero
/// timeout: the kernel raises POLLHUP on a slave the moment its master
/// is gone — that is the terminal telling us it is gone. Death = the
/// same clean quit as ctrl+q (the caller's teardown kills the
/// companion; never a zombie).
#[cfg(unix)]
fn stdin_revents() -> i16 {
    let mut fds = [libc::pollfd {
        fd: 0, // stdin — the pane's pty slave (the fd the diagnosis showed "(deleted)")
        events: libc::POLLIN,
        revents: 0,
    }];
    // SAFETY: one fd, owned one-element buffer; a 0 timeout can never block.
    unsafe { libc::poll(fds.as_mut_ptr(), 1, 0) };
    fds[0].revents
}

/// HUP/ERR/NVAL are the terminal's death; POLLIN alone is just input
/// waiting to be read (the poll in the loop consumes it as usual).
#[cfg(unix)]
fn stdin_dead(revents: i16) -> bool {
    revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0
}

/// Windows: no poll(2) on a console's stdin and no pty to hang up — the
/// terminal's death arrives as a Close event through the stop flag
/// instead (signals.rs), so the loop's own tick is all this asks. (The
/// release find of 2026-12-31: the zombie detector's libc constants do
/// not exist in libc for Windows, and the console's Windows build — a
/// Release-only job — died on them.)
#[cfg(not(unix))]
fn stdin_revents() -> i16 {
    0
}

#[cfg(not(unix))]
fn stdin_dead(_revents: i16) -> bool {
    false
}

fn is_quit(e: &anyhow::Error) -> bool {
    e.to_string().contains(QUIT)
}

/// A watchdog's one decision (pure): speak only on the TRANSITION into a
/// stall — a stalled loop must not flood the log on every 5 s check, and a
/// loop that breathes again re-arms the voice.
fn stall_speaks(breath_age_ms: u64, already_spoken: bool) -> bool {
    breath_age_ms > CONSOLE_STALL_MS && !already_spoken
}

/// The console loop cycles at ~250 ms; fifteen silent seconds is 60 missed
/// breaths — a real stall, not a slow frame.
const CONSOLE_STALL_MS: u64 = 15_000;

/// The console's watchdog: every 5 s it reads the liveness stamp the loop
/// breathes on (`boot.liveness`); a loop that stopped drawing speaks ONCE
/// in the log (the wave-732 live find: a frozen console left zero words —
/// the frame on screen was the only "evidence"). Exits when the process
/// does; the stamp lives with the boot.
pub(crate) fn spawn_watchdog(
    liveness: std::sync::Arc<std::sync::atomic::AtomicU64>,
    companion: Option<std::sync::Arc<drover_core::localagent::LocalAgent>>,
) {
    std::thread::Builder::new()
        .name("drover-watchdog".into())
        .spawn(move || {
            let mut spoken = false;
            loop {
                std::thread::sleep(std::time::Duration::from_secs(5));
                // The 828 enforcement: the pty can die under the console
                // (tmux server SIGKILLed, pane closed from outside) and the
                // loop then WEDGES inside crossterm's event::poll — the
                // tty fd answers POLLIN|POLLHUP forever, crossterm spins
                // internally and never returns to the loop's stop-check or
                // the in-loop probe (diagnosed live: zero loop ticks after
                // the server died, console thread RUNNING at wchan=0). The
                // watchdog cannot wedge — it sleeps on a timer. So the
                // terminal-death detection lives HERE: quit gracefully if
                // the loop still can, and kill the companion regardless —
                // never a zombie drawing to nothing with the companion
                // captive.
                if stdin_dead(stdin_revents()) {
                    tracing::error!(
                        "drover console: the terminal is gone (stdin hung up) — quitting; the companion dies with us"
                    );
                    drover_core::signals::request_stop(); // graceful path first
                    std::thread::sleep(std::time::Duration::from_secs(2));
                    if let Some(a) = &companion {
                        // The loop is wedged (or already gone): LocalAgent::kill
                        // takes the CURRENT slot child — a respawned companion
                        // dies with us too. Double-kill is tolerated by design.
                        a.kill();
                    }
                    // The wedged loop cannot unwind — the companion is dead,
                    // the room seat is released; leave without fanfare.
                    std::process::exit(70);
                }
                let age = drover_core::now_ms()
                    .saturating_sub(liveness.load(std::sync::atomic::Ordering::Relaxed));
                if stall_speaks(age, spoken) {
                    spoken = true;
                    tracing::error!(
                        "drover console: no draw for {}s — the loop is STALLED; \
                         the frame on screen is stale (ctrl+q still quits)",
                        age / 1000
                    );
                } else if age <= CONSOLE_STALL_MS && spoken {
                    spoken = false;
                    tracing::info!(
                        "drover console: the loop breathes again after {}s",
                        age / 1000
                    );
                }
            }
        })
        .expect("spawn watchdog thread");
}

/// Reply bound for BACKGROUND wire reads (the 1 Hz pane/screen peeks, pane
/// lists). A live host answers a `PaneRead` in well under a second, even over
/// the relay; a host that went silent (roster entry alive, host gone) costs
/// the console thread THIS much per call — never the full 30 s reply bound
/// serially per pane (the wave-21 console freeze).
pub(crate) const BG_CMD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);
/// How long the manual re-scan (`d`) waits before toasting "still running".
/// The engine runs the scan at its own pace (two wire commands, up to a
/// minute each on a dead host) and writes the board directly — the console
/// parks at most this long, an unbounded wait is the same freeze class.
const RESCAN_WAIT: std::time::Duration = std::time::Duration::from_secs(10);
/// The `D` diagnostics worker's bound: one beat past the core exec bound
/// (6 s) so the engine's honest words win the race, never the worker's.
const DIAG_WAIT: std::time::Duration = std::time::Duration::from_secs(8);

// === palette: one meaning per color (herdr/drover lesson) ==============

pub struct Palette {
    /// Focus, selection, brand, the caret — gruvbox blue (aqua-ish, calm).
    pub accent: Color,
    /// Body text. Left as the terminal's own foreground: on a gruvbox
    /// terminal that IS fg1 #ebdbb2, and a light terminal stays readable.
    pub text: Color,
    /// Secondary info, labels, hints — gruvbox gray.
    pub subtext: Color,
    /// OK / live / done.
    pub green: Color,
    /// Running, waiting-on-a-source, over budget.
    pub yellow: Color,
    /// NEEDS YOU, failures — the one loud colour.
    pub red: Color,
    /// Warnings, dead panes, direct mode.
    pub peach: Color,
    /// Frames and dividers — gruvbox bg3, visible without shouting.
    pub border: Color,
    /// Text drawn ON a strong background (red badge, selected row).
    pub on_accent: Color,
}

// Gruvbox (morhetz/gruvbox, MIT). Dark palette, medium contrast — the theme
// the console is designed against. Truecolor values; a 256-colour terminal
// maps them to the nearest gruvbox cube entry.
pub const PAL: Palette = Palette {
    accent: Color::Rgb(0x83, 0xa5, 0x98),    // blue
    text: Color::Reset,                      // fg1 #ebdbb2 on a gruvbox terminal
    subtext: Color::Rgb(0x92, 0x83, 0x74),   // gray
    green: Color::Rgb(0xb8, 0xbb, 0x26),     // green
    yellow: Color::Rgb(0xfa, 0xbd, 0x2f),    // yellow
    red: Color::Rgb(0xfb, 0x49, 0x34),       // red
    peach: Color::Rgb(0xfe, 0x80, 0x19),     // orange
    border: Color::Rgb(0x66, 0x5c, 0x54),    // bg3
    on_accent: Color::Rgb(0x28, 0x28, 0x28), // bg0 — ink on colour blocks
};

// === views ================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum View {
    Screen,
    Workflows,
    Hosts,
}

/// The views where the strip's pane writers run — the activity peeks AND
/// the ~10 s pane-list poll (the same predicate gates both). The screen
/// view polls its aimed pane separately and peeks the siblings; the tree
/// needs the states for its pane rows; the board too (waves 787/789): a
/// pane that takes its question — or dies — while the operator reads the
/// board is exactly the one the announce is for. A stale list starves the
/// prune: the pane neither flips dead nor vanishes, and nothing speaks.
/// (The same bounded read queue as the tree's view; no new wire surface.)
pub(crate) fn peek_covers(v: View) -> bool {
    matches!(v, View::Screen | View::Hosts | View::Workflows)
}

impl View {
    pub(crate) fn title(self) -> &'static str {
        match self {
            View::Screen => "screen",
            View::Workflows => "workflows",
            View::Hosts => "hosts",
        }
    }
}

// === modal overlays =======================================================

#[derive(Debug, Clone)]
pub(crate) enum Modal {
    /// Start a pane on an agent (the "wrap an agent" action): the CLI is a
    /// PICKER (shell / opencode / claude / codex — auto-detected per host),
    /// not free text — typing an agent CLI by hand was unusable.
    PaneForm {
        field: usize,
        agent: TextEditor,
        name: TextEditor,
        /// Where the pane starts (wave 1152): an absolute path on the
        /// host, OPTIONAL — empty rides as `None` and the pane lands
        /// wherever the host's agent defaults. The wire's `cwd` field
        /// was always sent `None` before; every new pane then began
        /// with a hand `cd` before any work could happen.
        cwd: TextEditor,
        /// Index into `CLI_TEMPLATES` (detected for this host).
        cli_idx: usize,
        /// The CLI snapshot the form CARRIES (wave 822): opened with shell
        /// offered, the host's probe patches it from the drain — the
        /// form's keys wait on NO wire.
        clis: Vec<usize>,
        /// The probe job while the list is in flight (identity for the
        /// patch: a closed or re-aimed form never resurrects).
        job: Option<u64>,
    },
    /// Arm a workflow (name, dst, prompt, verify, gate, src). The dst field
    /// has a hint from the roster (Fleet agents — press ↑↓ in it to pick);
    /// the src row's `p` opens the live-task picker — it starts on dst and
    /// Tab cycles every command-capable host (P3 #10/37).
    ArmForm(ArmFormData),
    /// P3 #10/37: pick the workflow's sources from ANY command-capable host
    /// (starts on dst; Tab cycles), the tasks'
    /// (`task_list` over the wire, same shape as `DialogPicker`). ⏎ toggles a
    /// task, `g` returns with the picks merged into the form, Esc returns
    /// unchanged — the form is carried, never dropped (a closed picker can
    /// not eat keys; guard test `esc_on_src_picker_returns_to_the_arm_form`).
    SrcPicker(SrcPickerState),

    /// Wave 807: pick the host the workflow RUNS on — the roster's
    /// command-capable peers (`p` on the dst row). ⏎ fills dst, Esc
    /// returns unchanged — the form is carried, never dropped (the same
    /// contract as the src picker: a closed picker can not eat keys).
    HostPicker(HostPickerState),

    /// Send a message into a WORKING agent's context. `inbox_return`
    /// carries the reader's place (the envelope's id + the row fallback +
    /// the filter) when the form is armed FROM the inbox (the 930 mirror
    /// of the 838 arm): the submit and esc tails return the reader to
    /// their envelope — the same contract the envelope detail's esc
    /// keeps (the filter and the place ride along; the id is the
    /// identity, rows shift under an open form).
    SendForm {
        field: usize,
        to: TextEditor,
        topic: TextEditor,
        payload: TextEditor,
        inbox_return: Option<crate::inbox::InboxReturn>,
    },
    /// Set the model of (agent, kind): pick from the CLI's LIVE model list
    /// (`opencode models`), not type blind. Empty list = free-text fallback.
    /// BACKLOG #15: `job: Some(_)` = the list is still loading on a detached
    /// worker (the two wire reads used to park the console up to 60 s on a
    /// silent host); `drain_jobs` fills it when the reply lands.
    ModelPicker(crate::model_picker::ModelPickerState),
    /// Host diagnostics (`D` on a tree row, wave 1157): one read-only
    /// probe (uptime / memory / disk) on the host's own exec path. Opens
    /// INSTANTLY with honest reading words — the answer lands in the OPEN
    /// modal by job id (the 822 contract: closed or re-aimed never
    /// resurrects); a send-only peer refuses in words before the wire.
    HostDiag {
        name: String,
        job: u64,
        res: Option<std::result::Result<String, String>>,
    },
    /// Set the API key of (agent, kind), for a picked provider. `path` is
    /// the FILE the write touches — the form says WHERE before ⏎ (wave
    /// 1031, the live find: the frame said only "writes:" while the
    /// write landed in the operator's own auth.json — the local
    /// companion shares XDG_DATA_HOME with the operator by design).
    KeyForm {
        agent: String,
        kind: AgentKind,
        provider: String,
        value: TextEditor,
        path: String,
    },
    /// Set the model as free text (no live list available). `path` is the
    /// FILE the write touches — the form says WHERE before ⏎ (the 1031
    /// contract, model half: the frame said only "writes the config"
    /// while the companion's isolated config vs a shared data root is
    /// exactly the difference the operator needs to see).
    ModelForm {
        agent: String,
        kind: AgentKind,
        value: TextEditor,
        path: String,
    },
    /// The host's indexed dialogs (auto-filled from the board's startup
    /// scan — `SessionList` over the wire): pick one to resume. The modal
    /// carries the agent's ID (`board.sessions` is keyed by id, the wave-766
    /// lesson: name ≠ id) so the render pre-step can follow the board —
    /// wave 802: the open picker rides every scan, not its open-time
    /// snapshot (the 639/797/798 class, last surface).
    DialogPicker {
        agent: String,
        agent_id: String,
        sessions: Vec<drover_core::remote_agents_shared::SessionMeta>,
        active: Vec<String>,
        cursor: usize,
        /// Type-to-filter (the 792–796 family, here too): `/` starts
        /// typing, the verbs gate on `!typing`, esc closes ALWAYS.
        query: crate::text_editor::TextEditor,
        typing: bool,
        /// The dialog-window the renderer LAST painted (wave 870, the
        /// 868/869 contract — the screen_h pattern): the page rides what
        /// was drawn, 0 = not painted yet → the DIALOGS_VISIBLE const.
        win: u16,
    },
    /// Continue one existing dialog on its own host (`SessionResume` — the
    /// agent runs it as an autonomous task with the session's context).
    /// `agent_id` rides the form (the 909 law — the name is display): the
    /// runner-override word names only THIS console's companion, and a
    /// foreign host merely named "local" must never inherit it.
    ResumeForm {
        agent: String,
        agent_id: String,
        provider: String,
        id: String,
        title: String,
        prompt: TextEditor,
    },
    /// Search one host's whole dialog history (the agent's own BM25 index).
    SearchForm { agent: String, query: TextEditor },
    /// Search EVERY drivable host's dialog history with one query (wave
    /// 786): the dialogs live on the hosts and the operator does not
    /// remember which machine holds the conversation. The form stays until
    /// the merged hits replace it (the 747 contract, fleet edition —
    /// same query only).
    FleetSearchForm { query: TextEditor },
    /// Ranked hits of a history search; ⏎ opens the cited context window.
    SearchHits {
        agent: String,
        hits: Vec<drover_core::remote_agents_shared::SessionSearchHit>,
        cursor: usize,
        /// The hit-window the renderer LAST painted (wave 870, the
        /// 868/869 contract): the page rides what was drawn, 0 = the
        /// HITS_VISIBLE const.
        win: u16,
    },
    /// The fleet search's merged hits: rows tagged with the host that owns
    /// the dialog (grouped by host in roster order — scores are never
    /// compared across hosts), the failed hosts as honest notes.
    FleetHits {
        rows: Vec<crate::fleet_search::FleetRow>,
        cursor: usize,
        notes: Vec<String>,
        /// The painted window (wave 870, the 868/869 contract): 0 = the
        /// FLEET_HITS_VISIBLE const.
        win: u16,
    },
    /// A windowed transcript around one hit; Esc goes back to the hits.
    TranscriptView {
        agent: String,
        hits: Vec<drover_core::remote_agents_shared::SessionSearchHit>,
        cursor: usize,
        messages: Vec<drover_core::remote_agents_shared::SessionMessage>,
    },
    /// A windowed transcript around one FLEET hit (its own host answers);
    /// Esc goes back to the fleet hits — with their notes (the failed
    /// hosts' words ride along through the peek).
    FleetTranscript {
        rows: Vec<crate::fleet_search::FleetRow>,
        cursor: usize,
        notes: Vec<String>,
        messages: Vec<drover_core::remote_agents_shared::SessionMessage>,
    },
    /// Yes/no confirm.
    Confirm {
        question: String,
        then_do: Box<Action>,
        /// The modal the question REPLACED (wave 800): the journal's X
        /// stop swaps the journal for this question — resolving it (yes
        /// OR no) hands the reading surface back instead of closing to
        /// nothing. `None` = there was nothing under (a \[1] kill-pane
        /// confirm) — resolve closes, as always. Boxed: Modal is recursive
        /// through this field.
        restore: Option<Box<Modal>>,
    },
    /// Info text (help, host cards, job results) — esc closes (any other
    /// key closes too while no filter line is open: the reading surfaces
    /// have no other hands). The body is findable: `/` opens the live
    /// filter (herdr #1825 — the keybind help narrows as you type), the
    /// matching lines are the body, `⏎` keeps the narrowing and returns to
    /// reading.
    Info {
        title: String,
        body: String,
        /// First visible body line (j/k/PgUp/PgDn scroll; esc closes).
        scroll: usize,
        /// The open filter line (herdr #1825): while `Some`, printable
        /// keys TYPE into it (the 884 rule — on an empty line the browse
        /// grammar still scrolls), and the body narrows LIVE to the
        /// matching lines. `⏎` applies (the line closes, the narrowing
        /// holds), `/` reopens fresh, esc clears the text, then the line,
        /// then closes the modal (the invariant holds at every level).
        filter: Option<crate::text_editor::TextEditor>,
        /// The applied narrowing (after ⏎). Empty = unfiltered.
        applied: String,
    },
    /// P1.4 transcript of a workflow's FIRED task (`t` on the board): the
    /// full `TaskGet` answer — status/exit/error + complete output, not the
    /// 500-char board note. Scrollable; esc closes.
    /// BACKLOG #15: `task: None` + `job: Some(_)` = still loading on a
    /// detached worker (the wire read used to park the console up to 30 s on
    /// a silent host); `drain_jobs` fills it when the reply lands.
    TaskTranscript {
        /// Workflow name (title only).
        wf_name: String,
        /// Destination host the task runs on.
        agent: String,
        /// The full task as the host reports it (nothing truncated);
        /// `None` while the loading job is in flight.
        task: Option<drover_core::remote_agents_shared::AutonomousTask>,
        /// First visible body line (clamped at render).
        scroll: usize,
        /// The ride verdict (wave 1225, the 1155 family): the reader's
        /// tail is visible — the next live refetch advances to the NEW
        /// tail (`follow_tail`), so a running task's output streams under
        /// a reader who sits on it. Up-moves into history unpin (the
        /// top-anchored scroll holds their place by construction); the
        /// paint re-derives the verdict every frame (a short body is
        /// trivially riding; arriving at the tail resumes the ride).
        at_tail: bool,
        /// Horizontal offset (P1.4 dobór): long output lines scroll ←/→;
        /// clamped at render so a short transcript can't drift sidewise.
        hx: usize,
        /// The workflow's recorded verify passes (P1.4 dobór): the run
        /// journal's `verify` events — the WHY behind the verdict.
        verify: Vec<String>,
        /// The workflow this transcript belongs to (`None` on the resume
        /// path — a resumed dialog has no workflow to verify). Wave 799:
        /// the id that lets the verify journal follow the workflow's
        /// board heartbeat while you read.
        wf_id: Option<String>,
        /// The workflow's `state_changed_at` when the verify journal was
        /// last read (wave 799): a board change past it re-reads the
        /// journal — the pass recorded while the modal is open lands
        /// (the engine records the verify BEFORE the board sees ended).
        verify_ts: u64,
        /// The store's resume-ended receipt (wave 771, resume rows only):
        /// shown when the host no longer keeps the task — the evidence
        /// survives where the work's record lives.
        receipt: Option<String>,
        /// The loading job this modal waits on, if any.
        job: Option<u64>,
        /// The open `/` filter line (the 1142 family — herdr #1825): while
        /// `Some`, printable keys TYPE into it and the OUTPUT rows narrow
        /// LIVE (the header facts stay — the task's identity never
        /// filters away). On an empty line the browse grammar still
        /// scrolls; with text the letters type (the 884 rule), ←/→ move
        /// the caret.
        filter: Option<crate::text_editor::TextEditor>,
        /// The applied narrowing (after ⏎). Empty = unfiltered. Both ride
        /// every live refetch — a running task's ~2s refresh must not
        /// silently lift the reader's narrowing (the вчерашнее-состояние
        /// class).
        applied: String,
        /// The workflow's fired tasks (the wave-826 book, 1146's reader):
        /// every iteration's (task id, iteration number), oldest first —
        /// the paper-trail the `p`/`n` walk rides. The `t` door used to
        /// land on the current `fired_task` only, so a verify-loop's
        /// earlier iterations were invisible in the console (their output
        /// survived as a 500-char tail in the ended note). Empty on the
        /// resume path — a resumed dialog has no iterations to walk.
        history: Vec<(String, u32)>,
        /// Which history entry is on screen (an index into `history`).
        /// Moves only by the walk; the open lands on the entry matching
        /// the workflow's `fired_task` (its last iteration).
        hcur: usize,
        /// The modal this transcript REPLACED (wave 843, the 800 family):
        /// the journal's `T` swaps the journal for the transcript, so esc
        /// must return the journal — a reading surface never closes itself
        /// (the 800 rule). `None` (the board's `t`, the detail card) closes
        /// to the view, as always.
        restore: Option<Box<Modal>>,
    },
    /// The console's inbox (P2 parity): the envelopes `s` sent — state
    /// marks, the reply previews, ⏎ opens the full detail of the selection.
    /// Data rides the board (`publish` copies the store) — no wire.
    Inbox {
        /// The envelopes, newest first.
        mail: Vec<drover_core::envelope::Envelope>,
        /// The row under the cursor.
        cursor: usize,
        /// Type-to-filter (the journal's pattern): host/topic/reply text —
        /// a REAL editor (wave 795, the 792/793/794 class): caret,
        /// mid-line kills, honest viewport.
        query: crate::text_editor::TextEditor,
        /// The filter is being typed (letters feed it, Enter keeps it).
        typing: bool,
    },
    /// ⏎ from the inbox: one envelope, full-screen and scrollable (long
    /// replies clip in the inbox list — here they read whole).
    EnvelopeDetail {
        /// The envelope being read.
        env: drover_core::envelope::Envelope,
        /// First visible body line (clamped at render).
        scroll: usize,
        /// Horizontal slice of the long lines (the reading family's ←/→:
        /// a letter that reads whole windows by logical lines and slices
        /// the wide ones — no re-wrap, the wave-19/862 contract).
        hx: usize,
        /// The inbox row the reader came from — esc returns to it (the
        /// place, not the top of the list).
        row: usize,
        /// The inbox filter as it was — esc restores the view as left.
        query: crate::text_editor::TextEditor,
    },
    /// P2 #5 command palette (`ctrl+k`, workflows+hosts views): a
    /// context-aware, type-to-filter menu of the view's commands. Each item
    /// maps to the SAME key the view handler implements, so ⏎ on an item just
    /// clears the modal and re-routes that key (`handle_key`) — discovery
    /// without reimplementing any action.
    Palette {
        /// The full command list for the view the palette was opened in.
        items: Vec<Cmd>,
        /// The filter the user types ("N of M" shown) — a REAL editor
        /// (wave 795, the 792/793/794 class): caret, mid-line kills;
        /// ←/Home once CLOSED the palette mid-typo (the old catch-all
        /// arm), now they edit.
        query: crate::text_editor::TextEditor,
        /// Index into the FILTERED list (clamped on filter change).
        cursor: usize,
    },
    /// The fleet navigator (ctrl+g): type-to-filter jump over every agent
    /// and pane the console sees — the herdr Navigator/Go-To contract on
    /// drover's fleet cache (the wave-876 peek). NO snapshot: rows
    /// recompute from the caches every key and frame (the journal's live
    /// rule) — a pane that dies or a host that joins while the popup is
    /// open tells the truth on the next press.
    Navigator {
        /// The filter the user types ("N of M" shown) — a REAL editor,
        /// the palette's grammar (795).
        query: crate::text_editor::TextEditor,
        /// Index into the FILTERED rows (clamped on filter change).
        cursor: usize,
    },
    /// P2 #9 orchestrator event journal (F3): the tail of what the engine and
    /// peer observed — connection lifecycle, hosts joining/leaving, task
    /// transitions, auto-scans. Read-only; type to filter, esc closes.
    /// P2 #9 dobór: `entries` is the *last frame's* view — `render` refreshes
    /// it against the live board every frame (`journal::refresh`), so the
    /// modal follows the engine as events arrive instead of a frozen snapshot.
    Journal {
        /// The most recent snapshot (newest first) as rendered last frame;
        /// replaced live from `board.journal` each redraw.
        entries: Vec<drover_core::board::JournalLine>,
        /// The filter the user types (against host + line) — a REAL
        /// editor (wave 793): caret, mid-line kills, honest viewport.
        query: crate::text_editor::TextEditor,
        /// Index into the FILTERED (visible) list.
        cursor: usize,
        /// The SELECTED row's verb truth (wave 773): `X` stops a live
        /// resumed task, `T` reads any task row — the footer advertises
        /// them only where they ACT (a hint that refuses is a small lie).
        /// Recomputed at open, on every key, on the per-frame refresh.
        can_stop: bool,
        can_read: bool,
        /// Horizontal offset (P2 #9 dobór): long event lines scroll ←/→.
        hx: usize,
    },
    /// P3 #11 UI settings (`F4`): the resolved `[ui]` values — config.toml
    /// path, effective notify / scrollback / poll rate, and the flags that
    /// override them. Read-only; any key (including esc) closes. No
    /// payload: the renderer reads `ui.cfg` — the RUNNING config (the
    /// live reload updates it mid-read), never an open-time snapshot.
    Settings,
}

/// The modal's word in a SENTENCE (the 914 dictionary, wave 1458): the
/// trace name above is the fact a LOG needs; the toast needs the word an
/// operator reads — "the dialogs picker", not "dialogs". No wildcard arm
/// (the same compile law): a future variant must name itself.
pub(crate) fn authored_surface_word(modal: &Modal) -> &'static str {
    match modal {
        Modal::PaneForm { .. } => "the pane form",
        Modal::ArmForm(_) | Modal::SrcPicker(_) | Modal::HostPicker(_) => "the arm form",
        Modal::SendForm { .. } => "the letter form",
        Modal::KeyForm { .. } => "the key form",
        Modal::ModelPicker(_) | Modal::ModelForm { .. } => "the model form",
        Modal::DialogPicker { .. } => "the dialogs picker",
        Modal::ResumeForm { .. } => "the resume form",
        Modal::SearchForm { .. } => "the search form",
        Modal::FleetSearchForm { .. } => "the fleet search",
        Modal::SearchHits { .. } | Modal::FleetHits { .. } => "the search hits",
        Modal::TaskTranscript { .. }
        | Modal::TranscriptView { .. }
        | Modal::FleetTranscript { .. } => "the transcript",
        Modal::Inbox { .. } | Modal::EnvelopeDetail { .. } => "the inbox",
        Modal::Palette { .. } => "the palette",
        Modal::Navigator { .. } => "the navigator",
        Modal::Confirm { .. } => "the question",
        // The reading family never reaches the toast (the verb pass-through
        // at `surface_verb_over_reading` answers first — the 1311 law); the
        // arm exists so the match stays total.
        Modal::Info { .. } | Modal::Settings | Modal::Journal { .. } | Modal::HostDiag { .. } => {
            "the reading surface"
        }
    }
}

/// Does THIS modal silently eat ctrl+k? (the 1459 classifier — the
/// 1458 leftover). The chord has two lives in the authored family: over
/// a TextEditor it is the kill-to-end chord (the README's form contract —
/// handled, never silent), over an editor-less reader or an idle `/`
/// filter list it fell into `_ => {}` and vanished. The fields OWN the
/// answer: a typing filter edits, an idle one ate. Confirm never counts
/// as silent — its frame ANSWERS any other key with "no". The reading
/// family never reaches the swallow (the 1311 pass-through); the arms
/// keep the match total (the modal_name compile law).
pub(crate) fn ctrl_k_silent(modal: &Modal) -> bool {
    match modal {
        // Editors: the chord is kill-to-end — handled, never silent.
        Modal::PaneForm { .. }
        | Modal::ArmForm(_)
        | Modal::SendForm { .. }
        | Modal::KeyForm { .. }
        | Modal::ModelForm { .. }
        | Modal::ResumeForm { .. }
        | Modal::SearchForm { .. }
        | Modal::FleetSearchForm { .. }
        | Modal::Palette { .. }
        | Modal::Navigator { .. } => false,
        // The / filter family: typing feeds the editor; the idle list ate.
        Modal::DialogPicker { typing, .. } | Modal::Inbox { typing, .. } => !*typing,
        Modal::SrcPicker(p) => !p.typing,
        Modal::HostPicker(p) => !p.typing,
        Modal::ModelPicker(p) => !p.typing,
        // The transcript's line: an open line edits, a closed line ate.
        Modal::TaskTranscript { filter, .. } => filter.is_none(),
        // Editor-less readers: the chord was silent meat.
        Modal::SearchHits { .. }
        | Modal::FleetHits { .. }
        | Modal::TranscriptView { .. }
        | Modal::FleetTranscript { .. }
        | Modal::EnvelopeDetail { .. } => true,
        // The question ANSWERS any other key ("any other key no").
        Modal::Confirm { .. } => false,
        // Reading family — passes through at surface_verb_over_reading.
        Modal::Info { .. } | Modal::Settings | Modal::Journal { .. } | Modal::HostDiag { .. } => {
            false
        }
    }
}

/// Does THIS modal silently eat Tab? (the 1460 classifier — the view
/// family's leftover after the F-family's 1458 and ctrl+k's 1459). Tab has
/// lives in the authored family: over the MULTI-FIELD forms (pane/arm/
/// send) it MOVES THE FIELD (handled, never silent), over an idle src
/// picker it CYCLES THE HOST (handled). The single-field forms' editors
/// pass it through and nothing owns it — eaten, like everywhere else with
/// no Tab handler: the header's own "tab views" hint dying in silence.
/// Confirm never counts as silent — its frame ANSWERS any other key with
/// "no". The match stays total (the modal_name compile law).
pub(crate) fn tab_silent(modal: &Modal) -> bool {
    match modal {
        // The multi-field forms: Tab moves the field — handled, never
        // silent.
        Modal::PaneForm { .. } | Modal::ArmForm(_) | Modal::SendForm { .. } => false,
        // The src picker: idle Tab cycles the host (handled); a typing
        // picker passes the editor's "no" and eats it.
        Modal::SrcPicker(p) => p.typing,
        // The question ANSWERS any other key ("any other key no"); the
        // settings and the diag ANSWER by closing ("any key (including
        // esc) closes" — the surface's own contract). An answered press
        // is never silence: a waits-word there would lie twice.
        Modal::Confirm { .. } | Modal::Settings | Modal::HostDiag { .. } => false,
        // Everywhere else no handler owns Tab: the swallow is real.
        Modal::DialogPicker { .. }
        | Modal::Inbox { .. }
        | Modal::HostPicker(_)
        | Modal::ModelPicker(_)
        | Modal::ModelForm { .. }
        | Modal::KeyForm { .. }
        | Modal::ResumeForm { .. }
        | Modal::SearchForm { .. }
        | Modal::FleetSearchForm { .. }
        | Modal::Palette { .. }
        | Modal::Navigator { .. }
        | Modal::TaskTranscript { .. }
        | Modal::SearchHits { .. }
        | Modal::FleetHits { .. }
        | Modal::TranscriptView { .. }
        | Modal::FleetTranscript { .. }
        | Modal::EnvelopeDetail { .. }
        | Modal::Info { .. }
        | Modal::Journal { .. } => true,
    }
}

/// Does THIS modal silently eat ctrl+g? (the 1461 classifier — the last
/// of the swallowed-verb family after the F-verbs' 1458, ctrl+k's 1459 and
/// the view family's 1460). The chord is modifier-blind in the vim
/// grammar: the bare-`g` arms match by CODE, so over an IDLE list ctrl+g
/// walks to the top (or back to the form) — an ACTION, never silence.
/// A typing list passes the editor's "no" and eats it. The navigator
/// toggles ITSELF closed on the chord (the 891 rule); the always-on
/// readers own it as vim-top; the forms' editors pass it through and the
/// `_ => {}` eats it. Confirm never counts as silent — its frame ANSWERS
/// any other key with "no". The match stays total (the modal_name law).
pub(crate) fn ctrl_g_silent(modal: &Modal) -> bool {
    match modal {
        // The vim-'g' lists: idle — the arm acts (no word); typing — the
        // editor passed the chord through and nothing took it.
        Modal::DialogPicker { typing, .. } | Modal::Inbox { typing, .. } => *typing,
        Modal::SrcPicker(p) => p.typing,
        Modal::HostPicker(p) => p.typing,
        // The transcript's line: an open line eats the chord, a closed
        // line's vim-`g` walks to the top.
        Modal::TaskTranscript { filter, .. } => filter.is_some(),
        // The navigator toggles ITSELF closed on the chord.
        Modal::Navigator { .. } => false,
        // Always-on readers: the chord is vim-top. The info popup is
        // field-owned: a CLOSED line's vim-`g` walks to the top, an OPEN
        // line's editor passes the chord through and it is eaten.
        Modal::EnvelopeDetail { .. } | Modal::SearchHits { .. } | Modal::FleetHits { .. } => false,
        Modal::Info { filter, .. } => filter.is_some(),
        // The question ANSWERS any other key ("any other key no"); the
        // settings and the diag ANSWER by closing ("any key (including
        // esc) closes" — the surface's own contract). An answered press
        // is never silence: a waits-word there would lie twice.
        Modal::Confirm { .. } | Modal::Settings | Modal::HostDiag { .. } => false,
        // Everywhere else nothing owns the chord: the forms' editors pass
        // it through, the palette/navigator filter editors likewise, the
        // reading family has no `g` arm — the `_ => {}` eats it while the
        // help promises the navigator "from any view".
        Modal::PaneForm { .. }
        | Modal::ArmForm(_)
        | Modal::SendForm { .. }
        | Modal::ModelForm { .. }
        | Modal::KeyForm { .. }
        | Modal::ResumeForm { .. }
        | Modal::SearchForm { .. }
        | Modal::FleetSearchForm { .. }
        | Modal::ModelPicker(_)
        | Modal::Palette { .. }
        | Modal::TranscriptView { .. }
        | Modal::FleetTranscript { .. }
        | Modal::Journal { .. } => true,
    }
}

/// Does THIS modal silently eat ctrl+o? (the 1462 classifier — the last
/// "Everywhere" verb: the help promises "ctrl+o jump back" among the keys
/// that work everywhere, and over a modal it died in silence while the
/// family around it learned to speak). The bench `o` is modifier-blind
/// like the vim `g`: the arms match by CODE, so over the envelope detail
/// and the hits readers ctrl+o JUMPS TO THE SCREEN (an action, never
/// silence), over an IDLE inbox list it jumps too, over a TYPING one the
/// editor passes it through and it was eaten. Everywhere else nothing
/// owns it — eaten. Confirm never counts as silent — its frame ANSWERS
/// any other key with "no". The match stays total (the modal_name law).
pub(crate) fn ctrl_o_silent(modal: &Modal) -> bool {
    match modal {
        // The inbox list: idle — the `o` bench verb jumps to the mail's
        // screen (an action); typing — the editor passed the chord
        // through and nothing took it.
        Modal::Inbox { typing, .. } => *typing,
        // The always-on bench readers: the chord is the `o` door.
        Modal::EnvelopeDetail { .. } | Modal::SearchHits { .. } | Modal::FleetHits { .. } => false,
        // The question ANSWERS any other key ("any other key no").
        Modal::Confirm { .. } => false,
        // The settings and the diag ANSWER by closing ("any key
        // (including esc) closes" — the surface's own contract): the
        // press is answered, a waits-word there would lie twice.
        Modal::Settings | Modal::HostDiag { .. } => false,
        // Everywhere else no handler owns the chord — the pickers, the
        // forms' editors, the navigator, the palette, the reading family,
        // the transcript views: the `_ => {}` ate it while the help
        // promised the jump back "everywhere".
        Modal::PaneForm { .. }
        | Modal::ArmForm(_)
        | Modal::SendForm { .. }
        | Modal::ModelForm { .. }
        | Modal::KeyForm { .. }
        | Modal::ResumeForm { .. }
        | Modal::SearchForm { .. }
        | Modal::FleetSearchForm { .. }
        | Modal::DialogPicker { .. }
        | Modal::SrcPicker(_)
        | Modal::HostPicker(_)
        | Modal::ModelPicker(_)
        | Modal::Palette { .. }
        | Modal::Navigator { .. }
        | Modal::TaskTranscript { .. }
        | Modal::TranscriptView { .. }
        | Modal::FleetTranscript { .. }
        | Modal::Info { .. }
        | Modal::Journal { .. } => true,
    }
}

/// Does THIS modal silently eat `?`? (the 1464 classifier — the family's
/// last gap after the F-verbs' 1458, ctrl+k's 1459, the view family's
/// 1460, `M`+ctrl+g's 1461, ctrl+o's 1462 and the 1463 answering law).
/// The list views' help verb ("`?` opens it from the list views") is a
/// LETTER: every open line types it — the forms' editors, the `/`
/// filters, the journal's type-to-filter (from the first keystroke) —
/// and the answering faces ANSWER it (the info's idle tail closes the
/// popup, the settings and the diag close on any key, the confirm says
/// "any other key no"). The word fires only where the press fell into
/// `_ => {}` meat. The gate lives in [`verb_waits_word`]: the verb's own
/// home is the list views — on \[1\] `?` types into the pane (the help's
/// own words), a word there would lie. The match stays total (the
/// modal_name compile law).
pub(crate) fn qmark_silent(modal: &Modal) -> bool {
    match modal {
        // Editors own letters: the `?` types into the line.
        Modal::PaneForm { .. }
        | Modal::ArmForm(_)
        | Modal::SendForm { .. }
        | Modal::KeyForm { .. }
        | Modal::ModelForm { .. }
        | Modal::ResumeForm { .. }
        | Modal::SearchForm { .. }
        | Modal::FleetSearchForm { .. }
        | Modal::Palette { .. }
        | Modal::Navigator { .. } => false,
        // The / filter family: typing feeds the editor (a letter is
        // meat); the idle list ate it (only `/` starts the line).
        Modal::DialogPicker { typing, .. } | Modal::Inbox { typing, .. } => !*typing,
        Modal::SrcPicker(p) => !p.typing,
        Modal::HostPicker(p) => !p.typing,
        Modal::ModelPicker(p) => !p.typing,
        // The transcript's line: an open line edits, a closed line ate.
        Modal::TaskTranscript { filter, .. } => filter.is_none(),
        // The journal's type-to-filter owns letters FROM THE FIRST
        // KEYSTROKE — idle browse types too, never silent.
        Modal::Journal { .. } => false,
        // The help popup ANSWERS with both faces: an open line edits, a
        // closed line's idle tail CLOSES the popup (any non-arm key
        // does). An answered press is never silence (the 1463 law).
        Modal::Info { .. } => false,
        // Editor-less readers: the letter was silent meat.
        Modal::SearchHits { .. }
        | Modal::FleetHits { .. }
        | Modal::TranscriptView { .. }
        | Modal::FleetTranscript { .. }
        | Modal::EnvelopeDetail { .. } => true,
        // The question ANSWERS any other key ("any other key no"); the
        // settings and the diag ANSWER by closing ("any key (including
        // esc) closes"). An answered press is never silence.
        Modal::Confirm { .. } | Modal::Settings | Modal::HostDiag { .. } => false,
    }
}

/// The digit's target view in a sentence. The pattern bounds the char to
/// '1'..='3'; a fourth view names itself here to compile.
fn view_waits_word(d: char) -> &'static str {
    match d {
        '1' => "view 1 waits",
        '2' => "view 2 waits",
        _ => "view 3 waits",
    }
}

/// The F-family's word at the swallow (the live find, wave 1458): over an
/// AUTHORED modal F1/F3/F4 died in TOTAL silence — the operator pressed a
/// header-hinted verb ("F1 help · F3 journal" rides every view) and the
/// screen answered nothing; the live hunt spent minutes learning a centered
/// picker held the keys. The swallow law STANDS (a verb never destroys
/// authored input — esc is the way out, key_close_tests); the SILENCE goes:
/// the toast names the surface and the key that leaves it (the 841 grammar
/// — the words name what acts NOW). ctrl+k joined in 1459 with a classifier
/// ([`ctrl_k_silent`]) and a view gate: the word fires only where the chord
/// IS the palette verb (on \[1\] screen ctrl+k is the pane's kill chord —
/// naming the palette there would be a lie; the chord world differs). The
/// view family joined in 1460: Tab (the header's own "tab views" hint,
/// behind [`tab_silent`] and the direct handover — there the agent owns
/// every key, Tab included) and the view digits (their word borrows the
/// global arms' OWN gate: off \[1\] — there digits type into the compose
/// line — and outside a typing board filter, the 726 find). The last two
/// joined in 1461: `M` (the gate is the global arm's OWN condition
/// verbatim — the list views, outside a typing board filter; no modal
/// handler owns the letter) and ctrl+g (behind [`ctrl_g_silent`] — the
/// vim grammar matches the chord by code, so idle lists ACT on it and
/// must not speak). ctrl+o closed the family in 1462 ([`ctrl_o_silent`] —
/// the bench `o` is modifier-blind the same way). `?` joined in 1464
/// ([`qmark_silent`], F1's word — the same verb): behind the verb's own
/// home gate (the list views; on \[1\] the letter types into the pane) and
/// only over eaten meat — every open line types the letter, the info's
/// idle tail answers by closing, the confirm answers "no", the settings
/// and the diag answer by closing.
pub(crate) fn verb_waits_word(ui: &mut Ui, modal: &Modal, key: &KeyEvent) {
    let list_view_verbs_live = ui.view != View::Screen && !ui.wf_filter.typing;
    let waits = match key.code {
        KeyCode::F(1) => "help waits",
        KeyCode::F(3) => "the journal waits",
        KeyCode::F(4) => "settings wait",
        // The list views' own help verb speaks F1's word (the same verb,
        // the 1464 arm): only where the press was eaten meat — a letter
        // types into every open line, the answered faces answer.
        KeyCode::Char('?') if list_view_verbs_live && qmark_silent(modal) => "help waits",
        KeyCode::Char('k')
            if key.modifiers.contains(KeyModifiers::CONTROL)
                && ui.view != View::Screen
                && !ui.direct
                && ctrl_k_silent(modal) =>
        {
            "the palette waits"
        }
        KeyCode::Tab if !ui.direct && tab_silent(modal) => "the views wait",
        KeyCode::Char(d @ '1'..='3') if list_view_verbs_live => view_waits_word(d),
        KeyCode::Char('M') if list_view_verbs_live => "the inbox waits",
        KeyCode::Char('g')
            if key.modifiers.contains(KeyModifiers::CONTROL)
                && !(ui.direct && ui.view == View::Screen)
                && ctrl_g_silent(modal) =>
        {
            "the navigator waits"
        }
        KeyCode::Char('o')
            if key.modifiers.contains(KeyModifiers::CONTROL)
                && !(ui.direct && ui.view == View::Screen)
                && ctrl_o_silent(modal) =>
        {
            "the jump back waits"
        }
        _ => return,
    };
    toast(
        ui,
        format!(
            "{waits} — esc leaves {} first",
            authored_surface_word(modal)
        ),
        false,
    );
}

/// The trace's short word for the modal (wave 1104): the eyes' traces
/// fired `?modal` Debug PER FRAME and PER SWALLOWED KEY, printing whole
/// payloads — the help body, transcripts, picker rows. The wave-1103 F1
/// hunt alone flooded the log 6.9MB a minute and `trim_log` evicted the
/// hunt's own evidence mid-hunt. The name is the fact a trace needs
/// (WHICH modal); the payload lives in the capture and the flush eye's
/// needle. No wildcard arm: a future variant must name itself to compile.
pub(crate) fn modal_name(modal: &Modal) -> &'static str {
    match modal {
        Modal::PaneForm { .. } => "pane_form",
        Modal::SendForm { .. } => "send_form",
        Modal::KeyForm { .. } => "key_form",
        Modal::ModelForm { .. } => "model_form",
        Modal::DialogPicker { .. } => "dialogs",
        Modal::ResumeForm { .. } => "resume_form",
        Modal::SearchForm { .. } => "search_form",
        Modal::FleetSearchForm { .. } => "fleet_search_form",
        Modal::SearchHits { .. } => "search_hits",
        Modal::FleetHits { .. } => "fleet_hits",
        Modal::TranscriptView { .. } => "transcript_view",
        Modal::FleetTranscript { .. } => "fleet_transcript",
        Modal::Confirm { .. } => "confirm",
        Modal::Info { .. } => "info",
        Modal::TaskTranscript { .. } => "task_transcript",
        Modal::Inbox { .. } => "inbox",
        Modal::EnvelopeDetail { .. } => "envelope_detail",
        Modal::Palette { .. } => "palette",
        Modal::Navigator { .. } => "navigator",
        Modal::Journal { .. } => "journal",
        Modal::ArmForm(_) => "arm_form",
        Modal::SrcPicker(_) => "src_picker",
        Modal::HostPicker(_) => "host_picker",
        Modal::ModelPicker(_) => "model_picker",
        Modal::HostDiag { .. } => "host_diag",
        Modal::Settings => "settings",
    }
}

/// A finished async user-verb wire job (BACKLOG #15). A detached worker
/// parks on the reply bound OFF the console thread and sends the result
/// here; the app loop drains the channel each frame and fills the modal
/// whose job id matches. A modal closed (esc) before the reply lands drops
/// its result — a closed modal is never resurrected. Size differences
/// between variants are irrelevant: a short-lived channel message, moved,
/// never copied nor stored.
#[allow(clippy::large_enum_variant)]
pub(crate) enum JobDone {
    /// The `m` model picker's payload: the current model + the live list.
    /// `err` = the `inspect` probe never answered (silent host) — toast and
    /// close; the free-text fallback is for a host that IS there.
    Models {
        job: u64,
        current: Option<String>,
        list: Vec<String>,
        err: Option<String>,
    },
    /// The pane form's CLI probe landed (wave 822): the ctrl+p form opened
    /// instantly with shell offered, the worker's `command -v` probe
    /// patches the carried list — the form's keys never wait on the wire
    /// (the 747 tail: the probe rode on ctrl+p and again on EVERY key).
    /// `err` = the probe never answered: keep the shell-only snapshot and
    /// say so once.
    Clis {
        job: u64,
        agent: String,
        clis: Vec<usize>,
        err: Option<String>,
    },
    /// A model set finished (wave 822 — the last sync write verb): the
    /// picker's/form's ⏎ closed at once, the drain speaks the verb's words.
    ModelSet {
        kind: drover_core::models::AgentKind,
        model: String,
        outcome: std::result::Result<(), String>,
    },
    /// An API key set finished. The drain speaks the MASKED key — the
    /// secret never leaves the worker (it rides neither the job payload
    /// nor any surface).
    KeySet {
        kind: drover_core::models::AgentKind,
        provider: String,
        masked: String,
        outcome: std::result::Result<(), String>,
    },
    /// The `t` transcript payload. `Ok(None)` = the task vanished on the
    /// host (restarted?); `Err` = the wire call failed.
    Task {
        job: u64,
        task:
            std::result::Result<Option<drover_core::remote_agents_shared::AutonomousTask>, String>,
    },
    /// A detached pane send finished (wave 745): the keypress returned at
    /// once, the ack speaks late — in the drain, with the verb's own words.
    /// `screen` is the compose echo (the worker's post-ack PaneRead:
    /// target, history, text) — `None` for every other verb and for a
    /// failed send.
    Sent {
        kind: SendKind,
        agent: String,
        result: std::result::Result<drover_core::remote_agents_shared::CommandResult, String>,
        screen: Option<(String, u32, String)>,
    },
    /// A detached USER verb answered late (wave 747, the tail of the
    /// wave-22/23/745 class): the key returned at once, the answer lands in
    /// the drain with the verb's own words. The modal-identity rule holds —
    /// a closed/replaced surface is never resurrected; the drain drops what
    /// has nothing to land on.
    /// Resume: the form closed at submit; the toast is the answer.
    Resumed {
        agent: String,
        title: String,
        outcome: std::result::Result<drover_core::remote_agents_shared::CommandResult, String>,
    },
    /// History search: the form stays open until the hits replace it (same
    /// host AND same query — an edited query means a newer search is due).
    Searched {
        agent: String,
        query: String,
        outcome:
            std::result::Result<Vec<drover_core::remote_agents_shared::SessionSearchHit>, String>,
    },
    /// One host's answer in the FLEET search (wave 786): the drain
    /// accumulates while the same-query fleet form is open; the last piece
    /// merges every host's answer in roster order.
    FleetPiece {
        agent: String,
        query: String,
        outcome:
            std::result::Result<Vec<drover_core::remote_agents_shared::SessionSearchHit>, String>,
    },
    /// The src picker's task list (open path and Tab): fills the picker for
    /// THAT host, or opens it over the form the operator is in — the
    /// CURRENT arm form's editors (wave 1316: the clone dispatch keeps
    /// them live while the wire flies; the old carried press-time
    /// snapshot resurrected text the operator had already out-typed, and
    /// a submitted form's corpse over a fresh one).
    HostTasks {
        agent: String,
        outcome: std::result::Result<drover_core::remote_agents_shared::CommandResult, String>,
    },
    /// The cited-context jump from the hits view: opens the transcript only
    /// while the cursor still sits on the cited hit; `None` = the host
    /// answered without a transcript (the hits view stays).
    Cited {
        agent: String,
        session_id: String,
        seq: u32,
        outcome: std::result::Result<
            Option<Vec<drover_core::remote_agents_shared::SessionMessage>>,
            String,
        >,
    },
    /// The cited-context jump from the FLEET hits (wave 786): the hit's own
    /// host answers; the fleet hits must still be open with the cursor on
    /// that hit. `None` = answered without a transcript (the hits stay).
    FleetCited {
        session_id: String,
        seq: u32,
        outcome: std::result::Result<
            Option<Vec<drover_core::remote_agents_shared::SessionMessage>>,
            String,
        >,
    },
    /// Pane start (ctrl+p ⏎): the toast is the answer; the strip learns
    /// about the pane from a follow-up detached pane list.
    PaneStarted {
        agent: String,
        name: String,
        cli: usize,
        outcome: std::result::Result<drover_core::remote_agents_shared::CommandResult, String>,
    },
    /// A detached pane read answered late (wave 748): the switch/poll/peek
    /// enqueued and returned, the answer lands in the drain by the kind's
    /// own rules. A failed read is "no news" — the surface keeps its last
    /// honest frame, the tick re-asks.
    Read {
        kind: ReadKind,
        agent: String,
        outcome: std::result::Result<drover_core::remote_agents_shared::CommandResult, String>,
    },
    /// The `d` re-scan: the outcome speaks from the drain, words pre-computed
    /// by the worker (success / verbatim error / the still-running note).
    /// The drain retires the host's "scan of X started" toast FIRST (wave
    /// 1440): the outcome ends the started promise — a stale started-fact
    /// stacked next to the verdict lies about a scan that already ended.
    Scanned {
        host: String,
        words: String,
        err: bool,
    },
    /// The `D` diagnostics probe (wave 1157): fills the OPEN HostDiag modal
    /// whose job matches; a closed modal drops the answer (never resurrects).
    Diag {
        job: u64,
        res: std::result::Result<String, String>,
    },
}

/// One detached pane verb (wave 745, the last of the wave-22/23/24 class in
/// the key handler): the keypress enqueues and returns; a single FIFO
/// worker (`drover-sends`) parks on the reply bound OFF the console thread
/// and reports back as `JobDone::Sent`. FIFO because order IS semantics:
/// the typed burst must land before the key that flushes it, and
/// successive ⏎s must not swap.
pub(crate) struct SendJob {
    pub(crate) agent: String,
    pub(crate) cmd: drover_core::remote_agents_shared::Command,
    pub(crate) kind: SendKind,
}

/// Which verb a detached send was FOR — the drain speaks the verb's own
/// words and side effects (the wave-23 rule: the keypress enqueues, the
/// drain speaks).
pub(crate) enum SendKind {
    /// direct mode: the typed burst flush
    Direct,
    /// direct mode: one special key
    DirectKey,
    /// compose ⏎: the worker re-reads the screen right after the ack, so
    /// the echo keeps its send→read order without parking the loop
    Compose { target: String, history: u32 },
    /// a pasted chunk, direct mode
    DirectPaste,
    /// the confirm's `y`: kill the pane on the host
    KillPane { agent: String, target: String },
    /// the inbox's `x` on a delivered letter: cancel its task on the host
    Withdraw {
        task: String,
        host: String,
        envelope: String,
    },
    /// The journal's `X` on a live resumed task (wave 770): cancel it on
    /// the host. The END itself arrives through the engine's resume poll —
    /// the journal row speaks `ended <status>` there, the ack only says
    /// whether the cancel landed.
    ResumeStop { task: String, host: String },
    /// The tick's background screen poll (wave 745): a fresh pane text for
    /// the visible pane. Speaks only in pixels — a failed poll is no news
    /// (the poll_panes rule), never a toast.
    ScreenRead { target: String, history: u32 },
}

/// How many sends may sit in flight for one silent host before the console
/// starts refusing with an honest toast. 32 is far past any real burst of
/// typed keys, and small enough that a dead host's 2-s-each backlog stays
/// bounded (the wave-24 send-side honesty, now for the console's own
/// sends).
pub(crate) const SEND_QUEUE_CAP: usize = 32;

/// How many pane READS may sit in flight before the console silently drops
/// further ones. Reads are freshness, not commands: a dropped read is the
/// poll's "no news" (the strip/screen keep their last honest frame, the
/// tick re-asks), so unlike sends they never toast — a silent host must not
/// fill the screen with read complaints every second.
pub(crate) const READ_QUEUE_CAP: usize = 32;

/// One detached pane read (wave 748, the tail of the wave-22/23/745/747
/// class): the switch fills, the kill follow-up and the tick's peek/poll
/// all enqueue and return; a single FIFO worker (`drover-reads`) parks on
/// each 2-s reply bound OFF the console thread and reports as
/// [`JobDone::Read`].
pub(crate) struct ReadJob {
    pub(crate) agent: String,
    pub(crate) cmd: drover_core::remote_agents_shared::Command,
    pub(crate) kind: ReadKind,
}

/// Which surface a detached read was FOR — the drain applies each by its
/// own rules (the poll's "no news" for a failed read, never an error
/// toast: reads are freshness, not commands).
pub(crate) enum ReadKind {
    /// The pane LIST: the switch fill, the kill follow-up, the ~10 s tick
    /// poll. Lands through [`Ui::drain_panes`] (apply + prune), keyed by
    /// agent — another host's list is dropped, never clamps this one.
    List,
    /// A pane TEXT for the activity marks (the tick's peek): lands in
    /// `note_pane_text` while that pane is still in the strip; never the
    /// screen.
    Peek { target: String },
    /// A pane TEXT for the SCREEN surface (pane select, the view landing,
    /// the read that follows a landed list): lands only while the operator
    /// is still on that pane — and never under copy mode's pin.
    Screen { target: String, history: u32 },
    /// A FOREIGN agent's pane LIST into the fleet cache (wave 876): the
    /// announce hears questions on other agents, and the foreign peek
    /// walks these targets. Never the strip — that belongs to the aimed
    /// agent alone.
    FleetList,
    /// A FOREIGN pane's text for the state map (wave 876): lands in
    /// `note_pane_text` — the same detect + announce path, with
    /// `watching` false by definition (the operator is not there). Never
    /// the strip, never the screen.
    FleetPeek { target: String },
}

/// Job ids are globally unique: a stale drain result can never match a newer
/// modal opened for the same verb (m → esc → m must not fill the new picker
/// with the old host's list).
pub(crate) fn next_job_id() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1
}

/// One detached USER wire verb (wave 747, the tail of the wave-22/23/745
/// class): the key handler spawns, returns at once, and the answer lands in
/// the drain with the verb's own words. The worker keeps the FULL
/// command-reply bound — the console never waits, and a slow-but-alive host
/// still gets its answer (a silent one costs the drain a verbatim error).
/// The caller owns the send-only guard at press time: a peer that runs
/// nothing refuses instantly, before any thread exists.
pub(crate) fn spawn_wire_job<F>(
    ui: &Ui,
    agent: &str,
    cmd: drover_core::remote_agents_shared::Command,
    wrap: F,
) where
    F: FnOnce(
            std::result::Result<drover_core::remote_agents_shared::CommandResult, String>,
        ) -> JobDone
        + Send
        + 'static,
{
    let tx = ui.job_tx.clone();
    let req = ui.req.clone();
    let agent = agent.to_string();
    let _ = std::thread::Builder::new()
        .name("drover-job".into())
        .spawn(move || {
            let outcome =
                models::run_bounded(&req, &agent, cmd, drover_core::models::CMD_REPLY_TIMEOUT)
                    .map_err(|e| e.to_string());
            let _ = tx.send(wrap(outcome));
        });
}

/// The single read worker (wave 748): consumes `ReadJob`s FIFO, parks on
/// each 2-s reply bound off the console thread, and reports every outcome
/// to the job channel. Separate from the send worker on purpose: on a
/// slow-or-silent host the tick's reads must never crowd typed keys out of
/// the send queue — typing wins, freshness waits.
pub(crate) fn spawn_read_worker(
    req: mpsc::Sender<UiRequest>,
    rx: std::sync::mpsc::Receiver<ReadJob>,
    job_tx: std::sync::mpsc::Sender<JobDone>,
) {
    let _ = std::thread::Builder::new()
        .name("drover-reads".into())
        .spawn(move || {
            for job in rx {
                let outcome = models::run_bounded(&req, &job.agent, job.cmd, BG_CMD_TIMEOUT)
                    .map_err(|e| e.to_string());
                let _ = job_tx.send(JobDone::Read {
                    kind: job.kind,
                    agent: job.agent,
                    outcome,
                });
            }
        });
}

/// The single sender worker (wave 745): consumes `SendJob`s FIFO, parks on
/// each 2-s reply bound off the console thread, and reports every outcome
/// to the job channel. Compose also re-reads the screen right after the
/// ack — the echo keeps its send→read order without the loop waiting for
/// either. One worker (not one per send) so delivery order equals press
/// order: the typed burst before the key, the letters before the ⏎.
pub(crate) fn spawn_send_worker(
    req: mpsc::Sender<UiRequest>,
    rx: std::sync::mpsc::Receiver<SendJob>,
    job_tx: std::sync::mpsc::Sender<JobDone>,
) {
    let _ = std::thread::Builder::new()
        .name("drover-sends".into())
        .spawn(move || {
            for job in rx {
                // A ScreenRead IS the read itself: the text rides back as
                // the screen payload, and a failed poll is no news (the
                // poll_panes rule) — never an error toast.
                if let SendKind::ScreenRead { .. } = job.kind {
                    let screen =
                        match models::run_bounded(&req, &job.agent, job.cmd, BG_CMD_TIMEOUT) {
                            Ok(drover_core::remote_agents_shared::CommandResult::PaneText {
                                text,
                            }) => match &job.kind {
                                SendKind::ScreenRead { target, history } => {
                                    Some((target.clone(), *history, text))
                                }
                                _ => None,
                            },
                            _ => None,
                        };
                    let _ = job_tx.send(JobDone::Sent {
                        kind: job.kind,
                        agent: job.agent,
                        result: Ok(drover_core::remote_agents_shared::CommandResult::Ok),
                        screen,
                    });
                    continue;
                }
                let outcome = models::run_bounded(&req, &job.agent, job.cmd, BG_CMD_TIMEOUT);
                let mut screen = None;
                if let (SendKind::Compose { target, history }, Ok(_)) = (&job.kind, &outcome) {
                    if let Ok(drover_core::remote_agents_shared::CommandResult::PaneText { text }) =
                        models::run_bounded(
                            &req,
                            &job.agent,
                            drover_core::remote_agents_shared::Command::PaneRead {
                                target: target.clone(),
                                history: *history,
                            },
                            BG_CMD_TIMEOUT,
                        )
                    {
                        screen = Some((target.clone(), *history, text));
                    }
                }
                let result = outcome.map_err(|e| e.to_string());
                let _ = job_tx.send(JobDone::Sent {
                    kind: job.kind,
                    agent: job.agent,
                    result,
                    screen,
                });
            }
        });
}

/// The arm form's editable state — a struct so the source picker (P3 #10)
/// can carry the form out and back instead of dropping your typed fields.
#[derive(Debug, Clone)]
pub(crate) struct ArmFormData {
    pub field: usize,
    pub name: TextEditor,
    pub dst: TextEditor,
    pub prompt: TextEditor,
    pub verify: TextEditor,
    /// Host the verify command runs on (empty = dst — CLI `--verify-on`).
    pub verify_on: TextEditor,
    /// Verify-loop budget (CLI `--max-iter`; empty = 1 = single pass).
    pub max_iter: TextEditor,
    /// Seconds to wait before firing even with the join unmet (CLI
    /// `--wake-in`; empty = no timer).
    pub wake_in: TextEditor,
    /// Join semantics over the sources (CLI `--join`): false = `all`,
    /// true = `any`.
    pub join_any: bool,
    pub gate: bool,
    /// The src row (P3 #10-dobor): a free-typed `agent:task` buffer — the
    /// same `--src a:t` text the CLI accepts. `p` opens the live tasks —
    /// dst first, `Tab` cycles every command-capable host (P3 #10/37). The
    /// task picker, which appends into this buffer on `g`. `parse_sources_text`
    /// turns it into `Workflow.sources` on submit.
    pub src: TextEditor,
}

/// The src-picker modal state (P3 #10/37): the browsed host's live tasks
/// (Tab cycles all command-capable hosts), the
/// toggled picks, and the form they are returned to.
#[derive(Debug, Clone)]
pub(crate) struct SrcPickerState {
    /// The form this picker was opened from — returned to on g/Esc.
    pub form: ArmFormData,
    /// Host whose live tasks we list (starts at dst; Tab cycles).
    pub agent: String,
    /// Command-capable hosts to cycle through (P3 #10-добор).
    pub hosts: Vec<String>,
    pub host_idx: usize,
    pub tasks: Vec<drover_core::remote_agents_shared::AutonomousTask>,
    /// Tasks toggled on with ⏎ (SourceRef{agent, task} pairs).
    pub picked: Vec<drover_core::SourceRef>,
    pub cursor: usize,
    /// The type-to-filter query (the 792–806 family, here too): `/`
    /// starts typing, the verbs gate on `!typing`, the shown rows are
    /// walked by the family helpers.
    pub query: TextEditor,
    pub typing: bool,
    /// The task-window the renderer LAST painted (wave 868 — the
    /// screen_h pattern): on a short terminal the popup shrinks and the
    /// page rides what was actually visible, not the TASKS_VISIBLE
    /// const. 0 = not painted yet → the const applies.
    pub win: u16,
}

/// The dst-host picker's state (wave 807): the command-capable hosts of
/// the roster (send-only peers can't run the workflow's tasks — they are
/// not destinations), and the form it returns to. The arm form had no
/// way to SEE the fleet: a fresh `a` opens an empty dst row and the
/// operator typed the host blind (live friction, wave 806, twice).
#[derive(Debug, Clone)]
pub(crate) struct HostPickerState {
    /// The form this picker was opened from — returned to on ⏎/Esc.
    pub target: PickerTarget,
    /// Command-capable hosts to pick from (sorted, deduped — the
    /// `src_picker::src_hosts` rule).
    pub hosts: Vec<String>,
    pub cursor: usize,
    /// The type-to-filter query (the 792–806 family, here too — wave
    /// 809): `/` starts typing, the verbs gate on `!typing`, the shown
    /// rows are walked by the family helpers.
    pub query: TextEditor,
    pub typing: bool,
    /// The host-window the renderer LAST painted (wave 869, the 868
    /// contract — the screen_h pattern): on a short terminal the popup
    /// shrinks and the page rides what was actually visible, not the
    /// HOSTS_VISIBLE const. 0 = not painted yet → the const applies.
    pub win: u16,
}

/// Whom the host picker serves (wave 953 — the 807 rule completed): the
/// arm form's dst row picked hosts since 807, while the send form's `to`
/// row stayed blind — and a typo'd receiver is WORSE than a typo'd dst:
/// the submit's roster check can only refuse PROVABLE impossibilities
/// (send-only, 808), a wrong-but-command-capable id queues a letter that
/// never lands. The same fleet list (`src_picker::src_hosts` — a
/// send-only peer runs nothing, so it is not a receiver either), the
/// same pick/Esc contract; the target carries the form home.
#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)] // the carried forms ARE the payload (Modal's own precedent)
pub(crate) enum PickerTarget {
    /// The arm form's dst row (807): the pick fills dst, focus rides it.
    Arm(ArmFormData),
    /// The send form's `to` row: the pick fills `to`, the caret stays —
    /// Tab continues to the topic (the letter's next field).
    Send {
        to: TextEditor,
        topic: TextEditor,
        payload: TextEditor,
        inbox_return: Option<crate::inbox::InboxReturn>,
    },
}

impl PickerTarget {
    /// The editor the picker would fill — the ✓ marker reads it (the
    /// row the form already names is marked, the 807 render rule).
    pub(crate) fn current(&self) -> &str {
        match self {
            PickerTarget::Arm(f) => f.dst.trim(),
            PickerTarget::Send { to, .. } => to.trim(),
        }
    }

    /// The form the picker returns to on Esc — unchanged, whatever path
    /// led here (the esc contract: the VISIBLE form comes back).
    pub(crate) fn back(&self) -> Modal {
        match self {
            PickerTarget::Arm(f) => Modal::ArmForm(f.clone()),
            PickerTarget::Send {
                to,
                topic,
                payload,
                inbox_return,
            } => Modal::SendForm {
                field: 0,
                to: to.clone(),
                topic: topic.clone(),
                payload: payload.clone(),
                inbox_return: inbox_return.clone(),
            },
        }
    }

    /// The popup's title word (wave 953): the picker serves two rows —
    /// the arm form's dst (807) and the letter's to; the title names the
    /// row it fills (a dst-host title on a letter names a row it never
    /// touches).
    pub(crate) fn title(&self) -> &'static str {
        match self {
            PickerTarget::Arm(_) => " pick the dst host ",
            PickerTarget::Send { .. } => " pick the receiver ",
        }
    }

    /// The form with the picked host written in — the family prefill
    /// semantics (typing replaces it, BSpace edits; the 136 wave).
    pub(crate) fn filled(&self, host: &str) -> Modal {
        match self {
            PickerTarget::Arm(f) => {
                let mut f = f.clone();
                f.dst = crate::text_editor::TextEditor::new(host, true);
                f.field = 1; // the dst row — Tab continues to the prompt
                Modal::ArmForm(f)
            }
            PickerTarget::Send {
                topic,
                payload,
                inbox_return,
                ..
            } => Modal::SendForm {
                field: 0, // the to row — Tab continues to the topic
                to: crate::text_editor::TextEditor::new(host, true),
                topic: topic.clone(),
                payload: payload.clone(),
                inbox_return: inbox_return.clone(),
            },
        }
    }
}

/// Pane CLI templates: what a "wrap an agent" pane runs. The first that
/// resolves on the host wins (checked per host at modal open).
pub(crate) const CLI_TEMPLATES: &[(&str, &str)] = &[
    ("shell", ""), // plain bash — you type the rest
    ("opencode", "opencode"),
    ("claude", "claude"),
    ("codex", "codex"),
];

/// Which templates actually exist on `agent` (by PATH probe through the wire).
pub(crate) fn detect_cli_templates(
    cmd: &models::ReqCmd<'_>,
    agent: &str,
) -> Result<Vec<usize>, String> {
    use drover_core::models::Cmd;
    let probe = CLI_TEMPLATES
        .iter()
        .enumerate()
        .skip(1) // shell always offered
        .map(|(i, (_, bin))| format!("command -v {bin} >/dev/null 2>&1 && echo yes_{i}"))
        .collect::<Vec<_>>()
        .join("; ");
    let mut out = vec![0usize];
    // The wire's own failure speaks (wave 822): a silent host is an Err —
    // the caller keeps the shell-only snapshot and says so; an answered
    // probe (any CommandResult shape) just parses.
    match cmd.run(
        agent,
        drover_core::remote_agents_shared::Command::Exec {
            command: format!("{{ {probe}; }} 2>/dev/null"),
            timeout_ms: Some(10_000),
            cwd: None,
        },
    ) {
        Ok(drover_core::remote_agents_shared::CommandResult::Exec { stdout, .. }) => {
            for (i, _) in CLI_TEMPLATES.iter().enumerate().skip(1) {
                if stdout.contains(&format!("yes_{i}")) {
                    out.push(i);
                }
            }
            Ok(out)
        }
        Ok(_) => Ok(out),
        Err(e) => Err(e.to_string()),
    }
}

#[derive(Debug, Clone)]
pub(crate) enum Action {
    KillPane {
        agent: String,
        target: String,
    },
    /// The confirm's `y`: cancel the workflow. `name` rides along — the
    /// confirm's question spoke it ("cancel workflow '{name}'?"), so the
    /// outcome speaks the same word, not the raw id.
    CancelWorkflow {
        id: String,
        name: String,
    },
    /// The board's batch cancel (compozy's selection verbs): the selection's
    /// ACTIVE rows die in ONE confirm — the ask names its own count, the
    /// outcome is ONE summary toast, not N refusals. Each item carries its
    /// name so the summary speaks names-adjacent words, not raw ids.
    CancelWorkflows {
        items: Vec<(String, String)>,
    },
    /// The board's broom (`c`, compozy's archived-cleanup parity): delete
    /// EVERY ended row at once. The ask names the count the operator saw;
    /// the store's own count answers in the toast (the board is a 2-s
    /// snapshot — the store is the truth). Active rows are never touched.
    SweepEnded,
    /// The journal's `X` on a live resumed task (wave 770): cancel it on
    /// the host — the waves-767/769 pain (a hanging resume was stopped
    /// with kill -9 OUTSIDE the product) closes here.
    StopResumeTask {
        task: String,
        host: String,
    },
}

// === toasts ===============================================================

#[derive(Debug, Clone)]
pub(crate) struct Toast {
    text: String,
    added: std::time::Instant,
    err: bool,
}

impl Toast {
    /// Test-only: the moved modules' behavior tests assert on toast TEXT
    /// (the view-only history, the spine refusals) without reaching into
    /// the private field.
    #[cfg(test)]
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    fn age(&self) -> std::time::Duration {
        self.added.elapsed()
    }
}

// === UI state =============================================================

#[derive(Clone, Debug)]
pub(crate) enum Detail {
    Workflow(String),
}

/// Everything the fleet-wide announce needs beyond the aimed strip
/// (wave 876). One struct so Ui's construction sites grow one defaulted
/// line, not five.
#[derive(Default)]
pub(crate) struct FleetWatch {
    /// Per-agent pane lists — the foreign peek's targets, keyed by the
    /// agent's ID (the wave-912 address truth: two same-named hosts keep
    /// their cached lists apart). The aimed agent's strip stays the single
    /// LIVE list; this cache refreshes slowly (one foreign list per
    /// [`Ui::PANE_LIST_TICKS`]) and prunes with the roster.
    panes: std::collections::HashMap<String, Vec<drover_core::remote_agents_shared::PaneInfo>>,
    /// Round-robin cursor over the foreign agents' LIST polls.
    poll_cursor: usize,
    /// Round-robin cursor over the foreign panes' state reads.
    peek_cursor: usize,
    /// A ctrl+n cross-agent aim (agent, target) waiting for its strip:
    /// select_agent landed the console on the agent; when the list
    /// arrives, the cursor drops on the announced pane. Any newer
    /// select_agent cancels it — a manual move outranks the jump.
    pending_jump: Option<(String, String)>,
}

impl FleetWatch {
    /// The navigator's door (crate::navigator is not a `ui` child module,
    /// so the fields keep their privacy): set a cross-agent pane jump and
    /// read the cache's pane lists.
    pub(crate) fn set_pending_jump(&mut self, agent: String, target: String) {
        self.pending_jump = Some((agent, target));
    }

    /// The cached pane lists by agent id (the navigator's foreign rows).
    pub(crate) fn cached_panes(
        &self,
    ) -> &std::collections::HashMap<String, Vec<drover_core::remote_agents_shared::PaneInfo>> {
        &self.panes
    }
}

pub(crate) struct Ui {
    pub(crate) board: SharedBoard,
    pub(crate) store: Arc<Store>,
    /// The console's OWN tmux session, when it runs inside one. Panes of
    /// this session are the console's own pty — offering them turns a
    /// compose ⏎ into a mirror loop (text lands back in the console,
    /// wave 31). `None` = not in tmux (or detection failed): filter no-op.
    pub(crate) own_session: Option<String>,
    pub(crate) wake: mpsc::Sender<()>,
    /// The local companion's resume truth (the live-walk find, wave 1426):
    /// the peer's resume leg derives the command from the dialog's PROVIDER
    /// (`resume_runner` in remote-agent) and ignores the `[autonomous]
    /// runner` this console pinned in the companion's config — an operator
    /// who sandboxed dispatched tasks with `--local-runner` still runs the
    /// host's real CLI from a resume. The door speaks that before the
    /// token is spent: `(companion agent_id, the override)` — `None` when
    /// there is no companion or no override (no surprise, no word — the
    /// conditional-word law).
    pub(crate) companion_runner: Option<(String, String)>,
    /// The log mouth's truth (see [`ConsoleBoot::log_mouth`]): `Some` =
    /// the file diagnostics go to; `None` = the boot's open refused — the
    /// mouth is dropped this session and the settings row says so.
    pub(crate) log_mouth: Option<std::path::PathBuf>,
    /// Envelope ids the operator JUST withdrew (`x` in the inbox): the row's
    /// ✗ is local truth until the engine's next publish confirms it. The
    /// board is a tick-cadence (`BOARD_TICK_SECS`) snapshot and the live refresh used to clobber
    /// the flip back onto the screen (wave 743 live find: press x, the toast
    /// says "withdrawn", the row kept `→ in the agent's context` for a full
    /// TICK). `inbox::refresh` keeps the flip and forgets the id once the
    /// board agrees (or the row is gone).
    pub(crate) locally_failed_mail: Vec<String>,
    /// The workflows the operator cancelled FROM THIS CONSOLE (the confirm's
    /// `y`): the board's caught-up `ended:cancelled` transition is the
    /// operator's own verdict arriving, not news — the toast must not
    /// re-announce it (the 962 ghost, the envelope's 961 twin: the press
    /// speaks `cancelled {name}`, then the wake-driven tick stacked a RED
    /// `{name} ended: cancelled` over it). The SET, not the seen-map, holds
    /// the knowledge across the stale window: the console reads the live
    /// board every ~250 ms and a stale frame overwrites the map silently
    /// (the 961 lesson). Spent when the board row agrees
    /// (`ended:cancelled`) or the row is gone — the mail set's retain rule.
    pub(crate) locally_cancelled_wf: Vec<String>,
    /// Wire-command channel into the engine's live peer.
    pub(crate) req: mpsc::Sender<UiRequest>,
    /// Async user-verb jobs (BACKLOG #15): workers spawned for modal-opening
    /// verbs (`m`, `t`) send their results here; the app loop drains
    /// `jobs` every frame and fills the modal that started the job.
    pub(crate) job_tx: std::sync::mpsc::Sender<JobDone>,
    /// The receiving half of the job channel — owned by the console thread.
    pub(crate) jobs: std::sync::mpsc::Receiver<JobDone>,
    /// Detached pane sends (wave 745): keypress verbs enqueue here and the
    /// single `drover-sends` worker answers into `jobs`. Nothing in the key
    /// handler parks on the wire.
    pub(crate) send_tx: std::sync::mpsc::SyncSender<SendJob>,
    /// Detached pane reads (wave 748): the switch fills, the kill
    /// follow-up and the tick's peek/poll enqueue here and the single
    /// `drover-reads` worker answers into `jobs`. A channel of its own, so
    /// freshness never crowds typed keys out of the send queue.
    pub(crate) read_tx: std::sync::mpsc::SyncSender<ReadJob>,
    /// Which agent the pane strip (and the screen with it) currently
    /// DESCRIBES. The wheel on \[3] moves the selection without touching the
    /// strip, so after a wheel move the strip belongs to the PREVIOUS
    /// agent — the landing on \[1] must clear it (the "alien screen under a
    /// new header" class, wave 745/#24), while a plain Tab cycle (same
    /// agent) keeps the frame and lets fresh data replace it in place —
    /// no flash (wave 748). Holds the strip owner's ID (the wave-912
    /// address truth): the strip's list and every drain compare against
    /// the aimed agent's id, so two same-named hosts keep their strips
    /// apart.
    pub(crate) strip_host: Option<String>,

    pub(crate) view: View,
    /// Sidebar agent selection (index into board.agents).
    pub(crate) agent_idx: usize,
    /// The ID the selection is aimed at — the roster re-aim's key (wave
    /// 745 live find, id edition: the wave-909 address truth): the roster
    /// is the engine's (sorted in publish), so a peer leaving or a host
    /// joining shifts rows UNDER a bare index and it starts pointing at a
    /// neighbour. Every selection change records the id; each tick re-aims
    /// by it ([Self::retarget_agent]). The ID, not the name: two hosts may
    /// share a name (two consoles, two companions named `local`) — the
    /// name is display, the id is the address ([Self::agent_id]).
    pub(crate) sel_id: String,
    /// The NAME the selection carries for WORDS only (the gone-from-roster
    /// toast needs it after the roster already lost the host — an id can no
    /// longer be resolved to a name by then). Never compared against the
    /// roster; the address truth lives in [Self::sel_id].
    pub(crate) sel_name: String,
    /// Whether a non-empty roster has reached this console at least once.
    /// The re-aim's discriminator between the BOOT (the roster has not
    /// published yet — a restored place, wave 1153, holds an id the roster
    /// has to deliver; hold) and the LIVE loss (every peer left — the
    /// gone-branch speaks, as it always has). A name cannot tell these
    /// apart: the restored aim carries its name from the file.
    pub(crate) roster_seen: bool,
    /// The place the operator came FROM — the ctrl+o record (the
    /// jump-back's [`crate::jump_back::PrevAim`]). Every authoritative move
    /// ([Self::select_agent] / [Self::select_pane]) snapshots the current
    /// place before overwriting it; the async landing of a pending jump
    /// re-aims WITHOUT re-recording (the landing is that move's completion,
    /// not a new origin). Roster churn leaves the record alone — it speaks
    /// ids, and a host that left the roster holds its way back until it
    /// returns.
    pub(crate) prev_aim: Option<crate::jump_back::PrevAim>,
    /// Panes of the selected agent (from `pane_list`).
    pub(crate) panes: Vec<drover_core::remote_agents_shared::PaneInfo>,
    pub(crate) pane_idx: usize,
    /// The pane the cursor points at (its target) — the strip's list is
    /// refreshed by the tick poll, and a pane dying above or a new one
    /// starting above must not slide the cursor onto a neighbor: the
    /// screen and the typing stay with the pane the operator aimed at
    /// (the wave-746 roster lesson, pane edition).
    pub(crate) pane_sel: Option<String>,
    /// The pane aim each host's operator LEFT behind (agent id → pane
    /// target): an agent round-trip restores the aimed pane instead of
    /// sliding onto index 0 — the same law the board rows (`wf_sel_id`,
    /// wave 1324) and the tree rows (`tree_key`, wave 784) live by. The
    /// pin itself (`pane_sel`) belongs to ONE host's list and dies on
    /// every switch (the 746 hygiene); this memory is what makes the
    /// RETURN aim true. An entry dies with its pane (the kill and unpin
    /// paths) or when a landing finds it gone (the list is the judge).
    pub(crate) last_pane_sel: std::collections::HashMap<String, String>,
    /// The pane start the operator just asked for (PaneForm ⏎): the moment
    /// the name shows up in `pane_list`, it becomes the selected pane —
    /// the input targets what you started, not the pane that happened to
    /// be selected before (wave 703, live find: the input stayed aimed at
    /// an old `ra:bash.0` after `ctrl+p ⏎` started `shell`). The before-
    /// state rides along so a fresh list can VERDICT the start: a name
    /// that was already listed is not a started pane, and a name that
    /// never shows up speaks honestly (wave 782, BACKLOG #31: the peer
    /// answers Ok to a duplicate name and starts nothing — the success
    /// toast lied forever).
    pub(crate) pending_pane: Option<PendingStart>,
    /// The fleet search in flight (FleetSearchForm ⏎, wave 786): one ask
    /// per drivable host; the answers accumulate until every host has
    /// spoken, then merge in roster order. The query rides along — an
    /// edited query means a newer search is due, and stale pieces are
    /// dropped (the drain_searched contract, fleet edition). A closed or
    /// replaced form makes every piece inert: the drain requires the form.
    pub(crate) fleet_search: Option<FleetPending>,
    /// The SINGLE-host history search's outstanding ask (wave 1313, the
    /// 1312 sibling): (agent, query) while the host's BM25 is still
    /// working. The form says it is waiting (a counting row), a repeat
    /// ⏎ speaks instead of re-asking, and the answer — hit list, honest
    /// empty, or error — clears the wait wherever it lands.
    pub(crate) search_pending: Option<(String, String)>,
    /// The src picker's outstanding ask (wave 1314, the 1312/1313
    /// sibling): the host whose `task_list` is still working while the arm
    /// form's src row waits. The form says it is fetching (a conditional
    /// row), a repeat `p` speaks instead of re-asking, and the answer —
    /// task list, honest "old host?", or error — clears the wait wherever
    /// it lands.
    pub(crate) src_pending: Option<String>,
    /// The cited-context jump's outstanding ask (wave 1315, the family's
    /// last silent doors): (agent, session_id, seq) while a hit's
    /// transcript is being fetched. BOTH hits doors share it — the
    /// per-host list (SearchHits ⏎) and the fleet merge (FleetHits ⏎).
    /// The view says it is fetching (a conditional row under the header),
    /// a repeat ⏎ on the same row speaks instead of re-asking, esc
    /// cancels the wait, and the answer — transcript, no-transcript, or
    /// error — clears it wherever it lands.
    pub(crate) cited_pending: Option<(String, String, u32)>,
    /// Last pane screen (from `pane_read`), rendered as-is.
    pub(crate) screen: String,
    /// Lines scrolled UP from the live bottom (0 = follow the agent).
    pub(crate) scroll: u16,
    /// Screen viewport height in lines, set by the renderer — `PageUp` and the
    /// scrollbar need it, and the renderer is the only one that knows it.
    pub(crate) screen_h: u16,
    /// Screen viewport width in display columns, set by the renderer (the
    /// screen_h pattern) — copy mode's cursor motions clamp to it (wave 932:
    /// the cursor lives in the visible columns). Defaults to the standard
    /// console's width, not 0: a width ceiling of 1 would pin the cursor to
    /// column 0 before the first paint (a page degrades gracefully, a width
    /// does not).
    pub(crate) screen_w: u16,
    /// Tree viewport height in ROWS, set by the renderer — the fleet tree's
    /// `PageUp`/`PageDown` page by it (the screen_h pattern: the renderer is
    /// the only one that knows how tall the tree panel is right now).
    pub(crate) tree_h: u16,
    /// Scrollback lines the last `pane_read` asked for (0 = visible only).
    pub(crate) history: u32,
    /// Composing input line (sent into the pane on ⏎). A real editor
    /// (the herdr TextEditor): cursor, mid-line editing, kill ring — see
    /// `screen_keys` for the editing regime (with text in the line the
    /// cursor keys edit it; empty line, they browse as before).
    pub(crate) input: crate::text_editor::TextEditor,
    /// The compose line's sent-line history (readline semantics): with
    /// text in the line ↑/↓ walk what was actually sent, the interrupted
    /// draft waits in the stash. Pure layer in `input_history.rs`.
    pub(crate) hist: crate::input_history::InputHistory,
    /// Direct mode: every key goes to the pane (Tab completion, arrows,
    /// ctrl+c, Esc) instead of composing a local line. Protocol: the pure
    /// mapping lives in `keys.rs`; this flag only says "we are in it".
    pub(crate) direct: bool,
    /// Printable keys typed in direct mode, coalesced into one send.
    pub(crate) direct_buf: String,
    /// The console holds what it copies (wave 1151): every yank — copy
    /// mode's `y`, a mouse drag, the inbox's `y` — rides the one mouth
    /// (`yank_out`) that puts the text here after the OSC52 write, and
    /// ctrl+v in the compose line pastes it at the caret. One slot (the
    /// last yank): a ring is settings-for-settings until pain. Direct
    /// mode never sees the chord — ctrl+v there is the pane's C-v byte.
    pub(crate) clip: String,
    /// Tick counter for the screen poll (every ~1 s).
    pub(crate) ticks: u32,

    pub(crate) wf_idx: usize,
    /// The workflow the cursor points at (its id) — rows re-sort on every
    /// publish (state sections move), so the tick re-aims by id, not by
    /// place (the agents' sel_name lesson, board edition).
    pub(crate) wf_sel_id: String,
    /// The board's multi-select (compozy's selection bar): workflow ids the
    /// operator marked for a BATCH verb (`X` cancels the selection in one
    /// confirm). Rows re-sort on every publish, so the set holds ids, not
    /// places (the `wf_sel_id` lesson); `Space` toggles the row under the
    /// cursor, `A` selects the SHOWN rows (a narrowed board selects its own),
    /// `Esc` clears. Not a cursor: `j/k` and the place pin never touch it.
    pub(crate) wf_multi: Vec<String>,
    /// P2 #6 live filter on the workflows board (`/` to type, Esc to clear).
    pub(crate) wf_filter: crate::wf_filter::WfFilter,
    /// Last seen workflow states — the console turns transitions into
    /// toasts (a workflow that needs you or ends must not go unnoticed).
    pub(crate) seen_wf: std::collections::HashMap<String, String>,
    /// The workflows' boot-seed pass has run (the 983 law, the mail's
    /// twin): the FIRST note_changes call seeds silently — history is not
    /// news — but a row that arrives AFTER that pass is judged by the
    /// seed truth table (needs-human speaks; a break-ending speaks,
    /// #57; done/cancelled stay silent). Unlike `seen_wf.is_empty()`,
    /// this flag lifts the boot quiet even when the room carried no
    /// workflows at boot — an empty map must not mean "still seeding",
    /// or the first hour of arrivals would all be boot history.
    pub(crate) wf_boot_seeded: bool,
    /// The envelope states already toasted (the mail lifecycle, once per
    /// transition — the needs-you pattern).
    pub(crate) seen_env: std::collections::HashMap<String, String>,
    /// The mail's boot-seed pass has run (the 983 law): the FIRST
    /// note_envelopes call seeds silently — history is not news — but a
    /// letter that arrives already dead AFTER that pass is news (the CLI
    /// twin queued it, a roster-provable refusal dies within the same
    /// tick, and the console's first sighting is the verdict). Unlike
    /// `seen_env.is_empty()`, this flag lifts the boot quiet even when
    /// the room has carried no letters yet.
    pub(crate) mail_boot_seeded: bool,
    /// Rectangles of the last frame, for the mouse hit-testing.
    pub(crate) hit: Hit,
    /// Map from workflow index to board item index (group headers are items).
    pub(crate) wf_item_of: Vec<usize>,
    /// Hosts view: the tree row under the cursor.
    pub(crate) tree_idx: usize,
    /// The tree row the cursor is aimed at (its [`tree_key`]) — the rows
    /// rebuild on every publish and every pane poll (a pane dying above,
    /// a host joining, a scan recounting a sibling's subtree), and a bare
    /// index points at a PLACE: the card and the verbs would speak a row
    /// nobody aimed at (the 745/781/782 lesson, tree edition). Each tick
    /// — and each pane merge — re-aims by the key; a row that is gone
    /// keeps the cursor's PLACE, clamped: the eye keeps its row.
    pub(crate) tree_sel: Option<String>,
    /// First tree row painted (manual windowing → click mapping stays exact).
    pub(crate) tree_offset: usize,
    /// Open tree branches ("host:ID" / "cli:ID:label").
    pub(crate) expanded: std::collections::HashSet<String>,

    /// Per-pane activity (P1.2): last seen screen + detected state,
    /// keyed `agent\0target`. Fed by `refresh_screen` + `peek_panes`.
    pub(crate) pane_activity: std::collections::HashMap<String, PaneActivity>,
    /// The fleet watch (wave 876): the ◐ announce hears questions on OTHER
    /// agents too — the foreign legs walk [`FleetWatch::panes`], and
    /// ctrl+n reaches the pane it announced across agents.
    pub(crate) fleet: FleetWatch,
    /// Copy mode (P1.1): read-only cursor + selection over `screen`;
    /// keyboard is routed here while `Some`; screen re-reads are paused.
    pub(crate) copy: Option<CopyState>,
    /// Copy search (P1.1 dobor): the `/` prompt buffer while editing.
    /// The copy-mode `/` prompt's query — a REAL editor (wave 796, the
    /// 792/793/794/795 class): caret, mid-line kills; Esc cancels the
    /// prompt, Enter commits the jump.
    pub(crate) copy_search: Option<crate::text_editor::TextEditor>,
    /// The open prompt's aim: `/` = down (forward), `?` = up (backward,
    /// toward older output). Enter commits the jump that way; cancel,
    /// commit and exit all clear it — a stale aim must not leak into a
    /// later prompt (the resurrected-state class).
    pub(crate) copy_search_back: bool,
    /// The last COMMITTED search's aim — `n` repeats it, `N` inverts
    /// (vim semantics, herdr #1230). Default `false` IS the legacy
    /// contract: `n` next (down), `N` prev (up) even before any search.
    pub(crate) copy_last_back: bool,
    /// Last committed search query — what `n`/`N` repeat.
    pub(crate) copy_last: Option<String>,
    /// Where the last search jump landed: (0-based index, total matches) for
    /// the footer `⌕ i/n`. Computed at jump time (copy mode pauses screen
    /// re-reads, so the lines cannot drift under a live indicator).
    pub(crate) copy_hit: Option<(usize, usize)>,
    /// The live mouse-drag selection on \[1] (mouse_sel.rs): pane-scoped,
    /// cleared by any key press or an agent/pane switch — the selection
    /// must never paint under a foreign pane's header.
    pub(crate) mouse_sel: Option<crate::mouse_sel::MouseSel>,
    /// Double-click detection + the edge-hold of a live drag (mouse_sel::
    /// Gestures): one struct, the `Hit::default` precedent.
    pub(crate) mouse_gest: crate::mouse_sel::Gestures,
    /// The link under the pointer on \[1] (copy_mode::LinkHover): set by a
    /// ctrl-motion — the mouse twin of copy mode's `o` — cleared by any
    /// key, an agent/pane switch, or a ctrl-motion off the span. The
    /// underline must never outlive the pane it was read on.
    pub(crate) link_hover: Option<crate::copy_mode::LinkHover>,
    pub(crate) modal: Option<Modal>,
    pub(crate) detail: Option<Detail>,
    /// The full-screen contract's reading window (the transcript family):
    /// vertical scroll, horizontal slice offset, and the renderer's inner
    /// height (the screen_h/tree_h pattern — the keys page by what you SEE).
    /// Reset whenever the contract opens; clamped by the render each frame.
    pub(crate) detail_scroll: usize,
    pub(crate) detail_hx: usize,
    pub(crate) detail_h: u16,
    /// The hosts view' card reading windows (the reading family, card
    /// edition): vertical scroll PER HOST, keyed by the host id (the
    /// screen_h/tree_h pattern). A fresh host starts at the head (no
    /// slot yet = 0, the 862 fresh-open contract) and a host visited
    /// before keeps its OWN reading place across a cursor round trip —
    /// the 1111 live leg caught the single slot forgetting on every
    /// host change while its own doc comment promised the keeping.
    /// `usize::MAX` = "as far as it goes" (G); the render clamps the
    /// SHOWN host's slot every frame.
    pub(crate) card_scroll: std::collections::HashMap<String, usize>,
    pub(crate) card_h: u16,
    pub(crate) card_agent: Option<String>,
    /// The OPEN MODAL's inner height (the screen_h/tree_h/card_h pattern):
    /// the renderer publishes it every frame, and a modal's paging keys
    /// page by what is actually VISIBLE — on a short terminal the popup
    /// shrinks (centered_abs/picker_popup clamp), and a window computed
    /// from a constant would page the cursor into rows nobody painted
    /// (wave 868).
    pub(crate) modal_h: u16,
    pub(crate) toasts: Vec<Toast>,

    /// P1.3 terminal notifications on NEEDS YOU transitions.
    pub(crate) notify_mode: crate::notify::NotifyMode,
    /// P3 #11: resolved `[ui]` settings (config.toml + CLI overrides) — the
    /// F4 settings modal shows the effective values and their source.
    pub(crate) cfg: drover_core::config::UiConfig,
    /// Effective scrollback lines (from `cfg`): how far back a scrolled read
    /// may reach. Copied in so the hot loop never re-reads the config.
    pub(crate) scrollback: u32,
    /// Screen refresh cadence in TICKS (derived from `cfg.poll_ms`): how
    /// often the no-key loop re-reads the agent screen.
    pub(crate) poll_ticks: u32,
    /// Detected terminal capabilities (OSC 9 / tmux passthrough).
    pub(crate) term_caps: crate::notify::TermCaps,
    /// Last seen states for notification edge detection (id → state),
    /// `None` = first snapshot (seed only). Independent of toast seeding.
    pub(crate) notif_prev: Option<drover_core::needs_you::SeenStates>,
}

/// Last frame's interactive areas, so a mouse click can be mapped back to
/// "that agent" / "that pane" / "that workflow" (herdr-style directness).
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Hit {
    pub(crate) agents: Rect,
    pub(crate) needs: Rect,
    pub(crate) panes: Rect,
    pub(crate) screen: Rect,
    /// The buffer row painted at `screen`'s top inner edge — recorded by
    /// the same slice that paints the viewport, so mouse selection maps
    /// screen cells onto the buffer through ONE source of truth.
    pub(crate) screen_first_row: usize,
    pub(crate) wf_list: Rect,
    /// The hosts view' card pane (\[3\]'s right half): the wheel over it
    /// scrolls the CARD's own window, not the tree cursor (wave 867 —
    /// the mouse drives the visible thing under the pointer).
    pub(crate) card: Rect,
}

impl Hit {
    pub(crate) fn has(&self, r: Rect, col: u16, row: u16) -> bool {
        !r.is_empty()
            && col >= r.x
            && col < r.x.saturating_add(r.width)
            && row >= r.y
            && row < r.y.saturating_add(r.height)
    }
}

/// The console's OWN tmux session name, when it runs inside tmux. Panes of
/// this session are the console's own pty — the kkk agent lists them like
/// any pane, and picking one turns compose ⏎ into a mirror loop (the sent
/// keystrokes land right back in the console; wave 31). Detection is
/// startup-only and cheap: `tmux display-message -p '#S'` (works only with
/// `$TMUX` set). Failure/absence → `None`: no filtering.
fn detect_own_session() -> Option<String> {
    std::env::var_os("TMUX")?;
    let out = std::process::Command::new("tmux")
        .args(["display-message", "-p", "#S"])
        .output()
        .ok()?;
    let s = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// Drop the console's own-session panes from a pane list (pure; order
/// preserved). `own = None` → no-op. The pane the console itself runs in
/// is not an agent surface: typing into it feeds the console.
pub(crate) fn filter_own_panes(
    panes: Vec<drover_core::remote_agents_shared::PaneInfo>,
    own: Option<&str>,
) -> Vec<drover_core::remote_agents_shared::PaneInfo> {
    match own {
        Some(sess) => panes.into_iter().filter(|p| p.session != sess).collect(),
        None => panes,
    }
}

/// The pane start the operator just asked for (PaneForm ⏎) and the strip's
/// knowledge AT THE MOMENT of the ask: the verdict "did the host really
/// start it" needs the before-state — a name that was already listed is
/// not a started pane (wave 782 live find: the peer answers Ok to a
/// duplicate window name and starts nothing).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PendingStart {
    /// The pane's OWN host — the host the ask went to. The verdict
    /// consumes ONLY this host's lists (the 895 lie: a start made via
    /// the form's editable `on agent` field — host ≠ the aimed agent —
    /// was judged by the AIMED host's lists and declared "never
    /// appeared" while the pane lived on its own host's tmux).
    pub(crate) agent: String,
    pub(crate) name: String,
    /// Was a pane with this name already listed when the ask went out?
    /// Known only while the strip holds THAT agent's list; from anywhere
    /// else the ask falls back to "presence = appeared" (the best the
    /// console can say without the before-state).
    pub(crate) was_listed: bool,
    /// Pane lists received since the ask without the pane — the patience
    /// counter behind the honest "never appeared".
    pub(crate) polls: u32,
}

/// How many pane lists a start may miss before the ask speaks. The first
/// detached list lands right after the ask; the tick's poll ~10 s later —
/// two silent checks ≈ 10–20 s, then the words instead of eternal silence.
const PENDING_PANE_POLLS: u32 = 2;

/// The fleet search's in-flight state (wave 786): the hosts that were asked
/// (roster order — the merge's presentation order) and the answers as they
/// arrive (any order). Ready when every asked host has spoken.
pub(crate) struct FleetPending {
    pub(crate) query: String,
    pub(crate) asked: Vec<String>,
    pub(crate) answers: Vec<(
        String,
        Result<Vec<drover_core::remote_agents_shared::SessionSearchHit>, String>,
    )>,
}

impl FleetPending {
    pub(crate) fn ready(&self) -> bool {
        self.answers.len() >= self.asked.len()
    }
}

/// The verdict a fresh pane list returns on a pending start (wave 783,
/// BACKLOG #31: the pane list is the judge of "did it appear").
#[derive(Debug)]
pub(crate) enum PendingVerdict {
    /// The name is listed now and was NOT at the ask: the start took
    /// effect — aim at it (wave 703), no extra words.
    AimedNew(usize),
    /// The name was already listed AT the ask: nothing new appeared —
    /// aim at the existing pane and correct the success toast (the host
    /// may have refused the duplicate).
    AimedExisting(usize),
    /// Still not listed; the ask rides along (patience left).
    Still(PendingStart),
    /// Not listed after [`PENDING_PANE_POLLS`] checks: the ask speaks its
    /// honest word and is spent — nothing to aim at, the selection stands.
    Never(String),
}

/// Wave 703 (live find): the pane the operator just asked for (PaneForm ⏎)
/// becomes the selected pane the moment it shows up in `pane_list` — the
/// input targets what you STARTED, not whatever was selected before. The
/// verdict needs the before-state (see [`PendingStart`]); a manual
/// pane/agent change clears the ask (`select_agent`; pane arrows just lose
/// to the next refresh, which is honest: the last word is the operator's).
pub(crate) fn pending_verdict(
    pending: PendingStart,
    panes: &[drover_core::remote_agents_shared::PaneInfo],
) -> PendingVerdict {
    match panes.iter().position(|p| p.window == pending.name) {
        Some(i) => {
            if pending.was_listed {
                PendingVerdict::AimedExisting(i)
            } else {
                PendingVerdict::AimedNew(i)
            }
        }
        None => {
            let polls = pending.polls + 1;
            if polls >= PENDING_PANE_POLLS {
                PendingVerdict::Never(pending.name)
            } else {
                PendingVerdict::Still(PendingStart { polls, ..pending })
            }
        }
    }
}

impl Ui {
    /// The SHOWN host card's reading place (the per-host slot, the 1111
    /// leg): a host with no slot yet reads 0 — the fresh-open head.
    pub(crate) fn card_scroll_of(&self, host: &str) -> usize {
        self.card_scroll.get(host).copied().unwrap_or(0)
    }

    /// Write the card's reading place into ITS host's slot (g/G, the
    /// wheel, the render's per-frame clamp).
    pub(crate) fn set_card_scroll(&mut self, host: &str, v: usize) {
        self.card_scroll.insert(host.to_string(), v);
    }

    /// Wave 197: apply a freshly loaded `[ui]` config live — notify mode,
    /// scrollback, poll cadence. The file edits apply without a restart.
    /// The log mouth THIS console writes (the wave-1431 re-root of the
    /// wave-1219 law): the boot's fact, not a formula re-derived from the
    /// store's path — a refused open hands back `None` and the settings
    /// row must say "dropped" instead of masquerading a dead path.
    pub(crate) fn log_mouth(&self) -> Option<&std::path::Path> {
        self.log_mouth.as_deref()
    }

    pub(crate) fn apply_ui_config(&mut self, cfg: &drover_core::config::UiConfig) {
        self.cfg = cfg.clone();
        self.scrollback = cfg.scrollback;
        self.poll_ticks = (cfg.poll_ms.max(250) / 250).max(1) as u32;
        self.notify_mode = crate::notify::NotifyMode::parse(&cfg.notify).unwrap_or_default();
    }
}

/// The live-reload source (wave 197): the config file's dir + the CLI
/// overrides — `None` in headless (nothing to re-read into).
pub(crate) type ConfigReload = (std::path::PathBuf, Option<u32>, Option<u64>);

/// What the console boot hands the loop: the preloaded toast notes and
/// the config live-reload source, plus the installed stop flag — SIGTERM
/// must quit the console the SAME way ctrl+q does (wave 656: a bare
/// SIGTERM killed the process mid-flight and orphaned the companion).
pub(crate) struct ConsoleBoot {
    pub boot_notes: Vec<String>,
    pub reload: Option<ConfigReload>,
    pub stop: drover_core::signals::StopFlag,
    /// The console loop breathes on this every iteration; the watchdog
    /// reads it. A stalled loop becomes a log line, not archaeology.
    pub liveness: std::sync::Arc<std::sync::atomic::AtomicU64>,
    /// The companion fact the resume door speaks (see
    /// [`Ui::companion_runner`]): the pinned id + the `--local-runner`
    /// override, when both exist.
    pub companion_runner: Option<(String, String)>,
    /// The log mouth's truth (the wave-1431 find): the file THIS console
    /// opened for diagnostics, `None` when it refused at boot — the
    /// session runs mouthless (stderr carried the drop word) and F4 must
    /// say so instead of masquerading the dead path (the wave-1219 law:
    /// the row answers where diagnostics ACTUALLY go, now a boot fact
    /// rather than a formula re-derived from the store's path).
    pub log_mouth: Option<std::path::PathBuf>,
}

/// Has config.toml changed since the last check? Updates the tracker.
/// A missing file counts as changed only if we saw one before (a deleted
/// config triggers one reload attempt, then goes quiet).
fn config_file_changed(dir: &std::path::Path, last: &mut Option<std::time::SystemTime>) -> bool {
    let mtime = std::fs::metadata(dir.join("config.toml"))
        .and_then(|m| m.modified())
        .ok();
    let changed = mtime != *last;
    if changed {
        *last = mtime;
    }
    changed
}

#[allow(clippy::too_many_arguments)] // the loop's full plumbing + the flush eye
fn app(
    terminal: &mut ConsoleTerminal,
    board: SharedBoard,
    store: Arc<Store>,
    wake: mpsc::Sender<()>,
    req: mpsc::Sender<UiRequest>,
    cfg: drover_core::config::UiConfig,
    boot: ConsoleBoot,
    frame_watch: &paint_watch::FrameWatch,
) -> Result<()> {
    let notify_mode = crate::notify::NotifyMode::parse(&cfg.notify).unwrap_or_default();
    // The clear-on-transition guard's state (wave 1103): whether the last
    // frame had a modal — the change re-arms the diff baseline with one
    // clear(), the anti-diff-blind fix for the 1101 ghost's root.
    let mut modal_was = false;
    // Wave 197: the last seen mtime of config.toml — a change reloads the
    // [ui] values live (the file stays the source; the flags still win).
    let mut last_cfg_mtime: Option<std::time::SystemTime> = None;
    // Wave 199: the broken declared files already toasted (the live
    // re-scan's dedup — a known broken file must not re-toast every scan).
    let mut reported_broken: std::collections::HashSet<String> = std::collections::HashSet::new();
    // The tab bar's change guard: the title writes only when the words
    // moved (the module doc of `title`); the caps ride at construction so
    // EVERY write carries the tmux twin.
    let mut win_title = crate::title::WinTitle::new(crate::notify::detect_caps_env().tmux);
    let scrollback = cfg.scrollback;
    let poll_ticks = (cfg.poll_ms.max(250) / 250).max(1) as u32;
    let (job_tx, jobs) = std::sync::mpsc::channel::<JobDone>();
    // The single sender worker (wave 745): pane verbs enqueue and speak
    // from the drain — no keypress parks on the wire (the wave-22 lineage,
    // finished at the keyboard).
    let (send_tx, send_rx) = std::sync::mpsc::sync_channel::<SendJob>(SEND_QUEUE_CAP);
    spawn_send_worker(req.clone(), send_rx, job_tx.clone());
    // The single read worker (wave 748): the switch fills, the kill
    // follow-up and the tick's peek/poll enqueue — the console never waits
    // for a pane read either.
    let (read_tx, read_rx) = std::sync::mpsc::sync_channel::<ReadJob>(READ_QUEUE_CAP);
    spawn_read_worker(req.clone(), read_rx, job_tx.clone());
    let mut ui = Ui {
        own_session: detect_own_session(),
        board,
        store,
        wake,
        locally_failed_mail: Vec::new(),
        locally_cancelled_wf: Vec::new(),
        req,
        job_tx,
        jobs,
        send_tx,
        read_tx,
        companion_runner: boot.companion_runner,
        log_mouth: boot.log_mouth,
        strip_host: None,
        view: View::Screen,
        agent_idx: 0,
        sel_id: String::new(),
        sel_name: String::new(),
        roster_seen: false,
        panes: Vec::new(),
        pane_idx: 0,
        pane_sel: None,
        last_pane_sel: Default::default(),
        pending_pane: None,
        fleet_search: None,
        search_pending: None,
        src_pending: None,
        cited_pending: None,
        screen: String::new(),
        scroll: 0,
        screen_h: 0,
        screen_w: 150,
        tree_h: 0,
        history: 0,
        input: crate::text_editor::TextEditor::new("", false),
        hist: crate::input_history::InputHistory::default(),
        direct: false,
        direct_buf: String::new(),
        clip: String::new(),
        ticks: 0,
        wf_idx: 0,
        wf_sel_id: String::new(),
        wf_multi: Vec::new(),
        wf_filter: crate::wf_filter::WfFilter::default(),
        seen_wf: std::collections::HashMap::new(),
        wf_boot_seeded: false,
        seen_env: std::collections::HashMap::new(),
        mail_boot_seeded: false,
        hit: Hit::default(),
        wf_item_of: Vec::new(),
        tree_idx: 0,
        tree_sel: None,
        tree_offset: 0,
        expanded: std::collections::HashSet::new(),
        pane_activity: std::collections::HashMap::new(),
        fleet: Default::default(),
        prev_aim: None,
        copy: None,
        copy_search: None,
        copy_search_back: false,
        copy_last_back: false,
        copy_last: None,
        copy_hit: None,
        mouse_sel: None,
        mouse_gest: Default::default(),
        link_hover: None,
        modal: None,
        detail: None,
        detail_scroll: 0,
        detail_hx: 0,
        detail_h: 0,
        card_scroll: std::collections::HashMap::new(),
        card_h: 0,
        card_agent: None,
        modal_h: 0,
        // Boot notes (workflows.d skips, wave 146) surface as the FIRST
        // toasts — the operator sees why a declared file did not arm.
        toasts: boot
            .boot_notes
            .into_iter()
            .map(|text| Toast {
                text,
                added: std::time::Instant::now(),
                err: true,
            })
            .collect(),
        notify_mode,
        term_caps: crate::notify::detect_caps_env(),
        notif_prev: None,
        cfg,
        scrollback,
        poll_ticks,
    };
    // THE CONSOLE KEEPS THE PLACE (wave 1153): the boot reads
    // `<config-dir>/place.json` — the last standing place — and lands on
    // it: the aimed agent (by id; the roster seats the index on its
    // first tick), its pane pin, the view, the board row, the sent-line
    // ring and the unsent draft. No file (first run) or a bare place
    // (the console was never aimed): today's boot — the roster's first
    // row. The keeper writes only when the live place moves off the
    // saved one (the slow tick) and at every quit path.
    let mut keeper = boot.reload.as_ref().map(|(dir, _, _)| {
        crate::place::PlaceKeep::new(dir.clone(), crate::place::Place::load(dir))
    });
    let restored = keeper.as_ref().and_then(|k| k.restored().cloned());
    match &restored {
        Some(p) if !p.agent_id.is_empty() => ui.apply_restored(p),
        _ => ui.record_sel(0),
    }
    if let Some(p) = &restored {
        // The memory half (ring + draft) rides even a bare place.
        ui.apply_restored_memory(p);
    }
    // First paint: prime the pane list — and record the name, so the
    // first tick's roster re-aim sees the selection already in sync (no
    // double refresh). With a restored aim the roster delivers the id
    // instead (the keeper's `last` holds the file's place, so a boot
    // that changes nothing writes nothing).
    ui.refresh_panes();
    ui.refresh_screen();
    ui.strip_host = Some(ui.agent_name());
    loop {
        // The liveness breath (the watchdog's heart): first thing every
        // iteration — a stall between breaths is what it exists to catch.
        boot.liveness
            .store(drover_core::now_ms(), std::sync::atomic::Ordering::Relaxed);
        // SIGTERM == ctrl+q: the same clean quit (terminal restored, mouse
        // released, companion dropped by the caller) — never a mid-flight
        // murder (wave 656).
        if boot.stop.requested() {
            // SIGTERM == ctrl+q: the place file gets the same final
            // flush the key path gives (the console's last words stay
            // true — where it stood when the stop landed).
            if let Some(k) = keeper.as_mut() {
                k.flush(&ui);
            }
            return Err(anyhow!(QUIT));
        }
        // The 828 probe: the terminal can die under the console (tmux
        // server killed, pane closed from outside — no signal reaches us),
        // and the loop would spin forever drawing to nothing with the
        // companion captive. One poll(2) per tick: POLLHUP on stdin = the
        // pty is gone = the same clean quit as ctrl+q.
        if stdin_dead(stdin_revents()) {
            tracing::error!(
                "drover console: the terminal is gone (stdin hung up) — quitting cleanly; the companion dies with us"
            );
            if let Some(k) = keeper.as_mut() {
                k.flush(&ui);
            }
            return Err(anyhow!(QUIT));
        }
        let snapshot: Board = ui.board.blocking_read().clone();
        // The roster may have moved under the selection (a peer left, a host
        // joined): re-aim by name BEFORE anything consumes agent_idx —
        // toasts, render, keys (wave 745 live find). The board's rows
        // re-sort on every publish too (state sections move) — the board
        // cursor follows its WORKFLOW by the same rule.
        ui.retarget_agent(&snapshot);
        ui.retarget_workflow(&snapshot);
        // Deliver finished async user-verb jobs (model lists, transcripts)
        // into the modal that started them — BEFORE the draw, so a reply
        // that landed during the last poll paints immediately.
        ui.drain_jobs();
        // Wave 197: config.toml changed on disk? Reload the [ui] values
        // live (one stat per tick; the CLI overrides re-apply on top).
        if let Some((dir, sb_override, poll_override)) = &boot.reload {
            if config_file_changed(dir, &mut last_cfg_mtime) {
                let fresh = drover_core::config::UiConfig::load(dir, *sb_override, *poll_override);
                ui.apply_ui_config(&fresh);
                if let Some(word) = &fresh.broken {
                    // The 1116 law at the live-reload mouth: the edit the
                    // operator JUST made dies silently otherwise — the
                    // defaults ride (the console stays up) and the words
                    // go to the toast (the operator's mouth) and the log.
                    tracing::warn!("drover: config.toml broken — defaults ride: {word}");
                    toast(
                        &mut ui,
                        format!("config.toml broken — defaults ride: {word}"),
                        true,
                    );
                } else {
                    tracing::info!(
                        "drover: config.toml reloaded live — notify {}, scrollback {}, poll {} ms",
                        fresh.notify,
                        fresh.scrollback,
                        fresh.poll_ms
                    );
                }
            }
        }
        // Wave 199: workflows.d LIVE re-scan (~every 10 s) — a dropped
        // declared file arms without a restart. The loader is idempotent
        // per name; NEW broken files toast ONCE (the dedup set), known
        // ones stay quiet (no spam every scan).
        if ui.ticks % 40 == 0 {
            if let Some((dir, _, _)) = &boot.reload {
                let wf_dir = dir.join("workflows.d");
                if let Ok((armed, _known, broken)) =
                    drover_core::declare::load_declared(&ui.store, &wf_dir)
                {
                    if armed > 0 {
                        toast(
                            &mut ui,
                            format!(
                                "workflows.d: {armed} declared {} armed",
                                drover_core::workflow::plural(armed, "workflow", "workflows")
                            ),
                            false,
                        );
                    }
                    for b in broken {
                        if reported_broken.insert(b.clone()) {
                            toast(&mut ui, format!("workflows.d: {b}"), true);
                        }
                    }
                }
            }
        }
        // Transitions (needs you / ended) become toasts, whatever view you
        // are in — the drover lesson: NEEDS YOU is the one loud thing.
        ui.note_changes(&snapshot);
        // The mail lifecycle toasts too — a FAILED delivery is loud
        // (audit: the operator's message could vanish unheard).
        ui.note_envelopes(&snapshot);
        // ANTI-DIFF-BLIND GUARD (wave 1103, the 1101 ghost's named root):
        // a modal transition re-arms the diff baseline with one clear().
        // If the ONE flush that carried a popup's first paint is lost
        // below us, ratatui's diff never re-emits what its baseline
        // already holds — the modal stays invisible FOREVER (keys eaten,
        // capture clean, SIGWINCH-blind: the 1101 sighting). One clear()
        // per transition costs a full repaint a few times a minute and
        // caps the invisibility at one tick, both for opening (an
        // invisible eater) and closing (a visible zombie).
        if paint_watch::repaint_on_modal_transition(modal_was, ui.modal.is_some()) {
            terminal.clear()?;
        }
        modal_was = ui.modal.is_some();
        terminal.draw(|f| render(f, &snapshot, &mut ui))?;
        // THE FLUSH EYE (wave 1103, the third instrument after the 1102
        // state/paint eyes): what the backend ACTUALLY wrote this frame —
        // the diff's own output; in 0.29 the diff baseline is unreachable,
        // so the bytes are the honest probe. Beside the paint traces the
        // streams name every ghost branch live: paint claims content and
        // the bytes CARRY the confirm's question → the paint went out (a
        // clean capture then lies below us — transport, the owner's desk);
        // bytes flow but DON'T carry it → the diff skipped the popup, its
        // baseline already held it — diff-blindness caught red-handed;
        // zero bytes under a paint claim → nothing was emitted at all.
        let (bytes, text) = frame_watch.drain();
        if ui.modal.is_some() {
            // The needle matches the STRIPPED+SQUASHED stream (the
            // wave-1103 live lessons: escapes split runs AND the diff
            // drops space cells equal to the baseline, so the words
            // arrive spaceless, separated by cursor moves) — carries()
            // handles both; a carried=false here names the diff, not
            // the needle.
            let needle = match &ui.modal {
                Some(Modal::Confirm { question, .. }) => Some(question.as_str()),
                _ => None,
            };
            match needle {
                Some(q) => {
                    let carried = paint_watch::carries(&text, q);
                    tracing::trace!(target: "paint", bytes, carried, "flush");
                }
                None => {
                    let plain = paint_watch::strip_ansi(&text);
                    let head = plain.chars().take(60).collect::<String>();
                    tracing::trace!(target: "paint", bytes, head = %head, "flush");
                }
            }
        }

        // THE TAB BAR SPEAKS (herdr `ui.window_title`): the outer terminal's
        // title carries the place you drive and the `!! N needs you` shout —
        // reachable from ANOTHER tab, where no toast or badge goes. Once per
        // tick; the guard writes only when the words moved.
        let needs = snapshot
            .workflows
            .iter()
            .filter(|w| w.is_needs_human())
            .count();
        let focus_pane = ui.pane();
        let on_screen = ui.view == View::Screen;
        let focus = crate::title::focus_word(
            ui.view.title(),
            on_screen,
            snapshot
                .agents
                .get(ui.agent_idx)
                .map(|a| a.name.as_str())
                .unwrap_or(""),
            focus_pane.as_ref().map(|p| p.window.as_str()),
            ui.panes.len(),
        );
        if let Some(bytes) = win_title.sync(&crate::title::compose(&focus, needs)) {
            emit_title(&bytes);
        }

        let deadline = std::time::Duration::from_millis(250);
        if crossterm::event::poll(deadline)? {
            match crossterm::event::read()? {
                Event::Key(key) => {
                    // The ghost's eyes (the 894 sighting: surface keys died
                    // while the loop read bytes and kept drawing): every key
                    // event speaks its kind BEFORE the Press guard — if a
                    // terminal/protocol flip ever delivers non-Press (or the
                    // bytes stop parsing into events at all), the trace
                    // names it instead of the operator guessing.
                    tracing::trace!(
                        target: "keys",
                        kind = ?key.kind,
                        code = ?key.code,
                        modifiers = ?key.modifiers,
                        "key event"
                    );
                    if key.kind == KeyEventKind::Press {
                        // A quit rides this `?`: the place gets its final
                        // flush on the way out — ctrl+q right after a
                        // keystroke leaves the freshest place behind.
                        handle_key(&mut ui, &snapshot, key).inspect_err(|_e| {
                            if let Some(k) = keeper.as_mut() {
                                k.flush(&ui);
                            }
                        })?;
                    }
                }
                Event::Mouse(m) => crate::mouse::handle_mouse(&mut ui, &snapshot, m),
                // Bracketed paste (wave 728): one chunk, routed like a
                // delivery — never as a burst of key events.
                Event::Paste(text) => crate::paste::paste_text(&mut ui, &text)?,
                _ => {}
            }
        } else {
            // No key. In direct mode the user is typing INTO the agent: the
            // screen must answer at the poll rate (4 Hz) and the typed burst
            // is flushed once the keyboard goes quiet. Otherwise ~1 Hz.
            ui.ticks = ui.ticks.wrapping_add(1);
            // THE PLACE FLUSH (wave 1153): every 8 idle ticks (~2 s) the
            // live place is captured and written only when it moved off
            // the saved one — navigation, sends and draft edits land in
            // the file within one cadence, without a write per keystroke.
            if ui.ticks % 8 == 0 {
                if let Some(k) = keeper.as_mut() {
                    k.flush(&ui);
                }
            }
            // A drag held at the pane's edge keeps walking the buffer:
            // events only arrive on movement, the tick is what makes a
            // HELD edge scroll (mouse_sel.rs, herdr selection_autoscroll).
            ui.step_drag_autoscroll();
            // BACKLOG #20: the strip's pane LIST gets a cheap PaneList every
            // ~10 s — a pane killed outside drops without an agent switch, a
            // pane started elsewhere appears. The same views as the peeks
            // (wave 789: on the board the list MUST keep running too — the
            // vanish announce reads it; a stale list starves the prune and
            // the death never arrives), nothing modal open.
            if ui.ticks % Ui::PANE_LIST_TICKS == 0
                && ui.modal.is_none()
                && ui.detail.is_none()
                && peek_covers(ui.view)
            {
                ui.poll_panes();
                ui.poll_fleet(&snapshot.agents);
            }
            // Wave 798: the open transcript LIVES — a task finishing while
            // you read re-fetches itself into the open modal (~every 2 s,
            // idle ticks only; a terminal task and a receipt stop it).
            ui.refresh_transcript(ui.ticks);
            if ui.direct && ui.modal.is_none() && ui.detail.is_none() {
                ui.flush_direct();
                ui.poll_screen_detached();
                ui.peek_panes();
                ui.peek_fleet(&snapshot.agents);
            } else if ui.ticks % ui.poll_ticks.max(1) == 0 {
                match ui.view {
                    // No key: poll the agent screen at ~1 Hz in the screen view…
                    View::Screen
                        if ui.modal.is_none() && ui.copy.is_none() && ui.detail.is_none() =>
                    {
                        ui.poll_screen_detached();
                        ui.peek_panes(); // …and the rest of the strip (P1.2)
                        ui.peek_fleet(&snapshot.agents);
                    }
                    // …and peek every pane on the selected host in the tree
                    // AND on the board (wave 787): the pane that takes its
                    // question while the operator reads the board is exactly
                    // the one the waiting-announce is for — without the
                    // peeks there the state never moves and nothing speaks.
                    _ if crate::ui::peek_covers(ui.view)
                        && ui.modal.is_none()
                        && ui.detail.is_none() =>
                    {
                        ui.peek_panes();
                        ui.peek_fleet(&snapshot.agents);
                    }
                    _ => {}
                }
            }
        }
        ui.toasts
            .retain(|t| t.age() < std::time::Duration::from_secs(5));
    }
}

// === key handling =========================================================

pub(crate) fn handle_key(ui: &mut Ui, board: &Board, key: KeyEvent) -> Result<()> {
    // Non-Latin layouts (wave 1150, herdr #1079/#4961): a bare-CONTROL
    // Cyrillic chord IS the physical Latin key — ctrl+с on ЙЦУКЕН is
    // ctrl+c. The rewrite lands HERE, once: every chord arm below routes
    // the key the layout reports, and the direct-mode translate receives
    // the byte-carrying key (ctrl+с must SIGINT the pane like ctrl+c).
    // Plain typing passes through untouched — Russian stays Russian.
    let key = crate::layout::latinize_ctrl(key);
    let code = key.code;
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);

    // The keyboard takes the screen back: a mouse drag is transient
    // feedback, not a mode — typing must never find a stale highlight
    // pretending otherwise (the palette's re-routes pass through here too:
    // a deliberate action clears the gesture either way).
    ui.mouse_sel = None;
    ui.mouse_gest = Default::default();
    ui.link_hover = None;

    // Quit is reachable EVERYWHERE — a modal must never swallow the exit
    // (the "dead keyboard" bug: with a form open, ctrl+q did nothing and
    // the console felt hung).
    //
    // ctrl+c is the ONE exception, and only in direct mode: there it belongs
    // to the agent (interrupt the running command), which is the whole point
    // of handing over the keyboard. ctrl+q still quits from anywhere.
    if ctrl && (code == KeyCode::Char('q') || (code == KeyCode::Char('c') && !ui.direct)) {
        return Err(anyhow!(QUIT));
    }

    // Copy mode swallows the rest (only its own keys; quit above stays).
    if ui.copy.is_some() {
        tracing::trace!(target: "keys", "swallow: copy mode");
        return crate::copy_mode::copy_key(ui, &key);
    }
    // A surface verb always speaks its surface (the 759 family made
    // total, the live 1311 find): over a read-only overlay the F-verbs
    // and ctrl+k open, never vanish. Authored modals keep the swallow.
    if surface_verb_over_reading(ui, board, &key) {
        return Ok(());
    }
    // A modal swallows the rest. The variant rides the trace (wave-894's
    // "the ghost's eyes" completed, wave 1101: an invisible modal held the
    // keyboard for minutes and the log could not name it — the operator
    // guessed instead of reading).
    if let Some(modal) = ui.modal.clone() {
        let question = match &modal {
            Modal::Confirm { question, .. } => Some(question.as_str()),
            _ => None,
        };
        tracing::trace!(target: "keys", variant = modal_name(&modal), question, "swallow: modal");
        // The F-family speaks at the swallow (the 1458 law): over an
        // authored modal the header-hinted verbs used to die in silence —
        // the toast names the surface and esc's way out. AFTER the trace,
        // BEFORE the dispatch: the handler's own `_ => {}` stays the law.
        verb_waits_word(ui, &modal, &key);
        return modal_key(ui, board, modal, &key);
    }
    // A detail screen: Esc/⏎ back (its verbs live in detail.rs).
    if ui.detail.is_some() {
        tracing::trace!(target: "keys", "swallow: detail");
        return crate::detail::detail_key(ui, code);
    }

    // Direct mode: the agent owns the keyboard. Only ctrl+t (out) and ctrl+q
    // (quit, checked above) are drover's.
    if ui.direct && ui.view == View::Screen && ui.copy.is_none() {
        tracing::trace!(target: "keys", "swallow: direct");
        ui.direct_key(&key);
        return Ok(());
    }

    // Global keys.
    match code {
        KeyCode::Char('q') if ctrl => return Err(anyhow!(QUIT)),
        KeyCode::Char('c') if ctrl => return Err(anyhow!(QUIT)),
        // Help is F1 only: `?` belongs to the agent (and to forms) — it was
        // swallowed here, which made `Continue?`, `ls ?`, `echo ?` impossible
        // to type into a pane (found live in wave 2).
        KeyCode::F(1) => open_help(ui),
        // P2 #9: F3 — the orchestrator event journal: the peer/engine tail
        // the board collected but nothing showed until now. Works from any
        // view; read-only, type to filter, esc closes.
        KeyCode::F(3) => open_journal(ui, board),
        // P3 #11: F4 — the UI settings modal: the resolved `[ui]` values
        // (config.toml + CLI overrides). Read-only; esc closes, and the
        // Esc handler never recreates it (guard: key_close_tests).
        KeyCode::F(4) => open_settings(ui),
        KeyCode::Tab => {
            ui.view = match ui.view {
                View::Screen => View::Workflows,
                View::Workflows => View::Hosts,
                View::Hosts => View::Screen,
            };
            // Landing on the screen view re-targets the strip/screen to the
            // agent under the cursor — the digit jumps do the same. The
            // hosts-view wheel moves the selection WITHOUT a refresh (a
            // cursor move, not a switch), so cycling back with Tab used to
            // hang the PREVIOUS agent's panes under the new header (the
            // "alien screen under a new header" class, wave 745/#24).
            // Wave 748: the landing refresh rides the read worker — the
            // keypress never waits for the wire.
            if ui.view == View::Screen {
                ui.landing_refresh();
            }
            // The landing aims the highlighted row (the record_wf_sel
            // law): a row arming above before the first movement must
            // not slide the aim onto a stranger.
            if ui.view == View::Workflows {
                ui.land_workflows(board);
            }
            return Ok(());
        }
        KeyCode::Char('r') if ui.view != View::Screen && !ui.wf_filter.typing => {
            let _ = ui.wake.try_send(());
            return Ok(());
        }
        // P2 #5 command palette (ctrl+k) — management views only. In the
        // Screen view ctrl+k stays "kill pane", and the palette is for the
        // list views. Type to filter, ⏎ runs the highlighted command.
        KeyCode::Char('k') if ctrl && ui.view != View::Screen && !ui.direct => open_palette(ui),
        // `M` (mail): the inbox from ANY list view (the screen view is a
        // typing context — `M` types there). The opener reads the STORE
        // (the 963 rule on the read side): the board's envelope mirror
        // repaints on the engine's 5-s tick, and `M → ⏎` inside that
        // window opened the NEIGHBOR's detail (the wave-979 live race).
        KeyCode::Char('M') if ui.view != View::Screen && !ui.wf_filter.typing => {
            ui.modal = Some(Modal::Inbox {
                mail: crate::inbox::store_mail(ui.store.envelopes(), &board.envelopes),
                cursor: 0,
                query: crate::text_editor::TextEditor::default(),
                typing: false,
            });
            return Ok(());
        }
        // Digit jumps work in the LIST views; the screen view is a typing
        // context (digits go into the input line — it IS the agent's
        // keyboard). So is the board's filter while it types (the 726 live
        // find: `w726` lost the `2` to the switch — same view, invisible —
        // and `1` yanked the view mid-word). Tab still cycles; esc leaves
        // the filter, and THEN the digits jump.
        KeyCode::Char('1'..='3') if ui.view != View::Screen && !ui.wf_filter.typing => {
            ui.view = match code {
                KeyCode::Char('1') => View::Screen,
                KeyCode::Char('2') => View::Workflows,
                _ => View::Hosts,
            };
            if ui.view == View::Screen {
                ui.landing_refresh();
            }
            // Same landing law as Tab: the digit jump aims the
            // highlighted row (pressing `2` on [2] re-records the current
            // aim — the pin stays fresh).
            if ui.view == View::Workflows {
                ui.land_workflows(board);
            }
            return Ok(());
        }
        // The fleet navigator (ctrl+g): one type-to-filter door over every
        // agent and pane the console sees — the keyboard's way between
        // screens (the herdr Navigator/Go-To lesson). From any view; the
        // popup closes with esc or the chord again. Behind the direct
        // handover: there the agent owns every key, ctrl+g included.
        KeyCode::Char('g') if ctrl => {
            ui.modal = Some(Modal::Navigator {
                query: crate::text_editor::TextEditor::new("", true),
                cursor: 0,
            });
            return Ok(());
        }
        // The announce's last mile (waves 787–791): a ◐ toast says WHERE a
        // question is held — ctrl+n puts the cursor on it, from any view.
        // The walk runs over the AIMED agent's pane states (the peek keeps
        // them fresh on every view — wave 787's peek_covers); landing goes
        // through select_pane — an honest re-aim (pane_sel pin + a fresh
        // read), so strip, tree and screen all speak the same pane. Nobody
        // waits → the honest words, selection untouched. The branch sits
        // behind the direct handover: there the agent owns the keyboard,
        // ctrl+n is its own.
        KeyCode::Char('n') if ctrl => {
            let id = ui.agent_id();
            let name = ui.agent_name(); // words only
            let states: Vec<Option<drover_core::agent_state::AgentState>> = ui
                .panes
                .iter()
                .map(|p| ui.pane_state(&id, &p.target))
                .collect();
            match drover_core::agent_state::next_waiting(&states, ui.pane_idx) {
                Some(i) => {
                    if ui.view != View::Screen {
                        ui.view = View::Screen;
                    }
                    ui.select_pane(i);
                }
                None => {
                    // The aimed strip holds no question — the fleet might
                    // (wave 876): the announce hears every agent, so the
                    // last mile must reach the pane it announced. The
                    // first Waiting outside the aimed agent, in roster
                    // order; the strip lands after the switch and the
                    // cursor drops on the pane (the pending jump). The
                    // walk speaks IDS (the wave-912 keyspace): the jump
                    // lands on the host the cache named — never on the
                    // first name-twin the roster happens to hold.
                    let waiting = ui.first_fleet_waiting(&board.agents, &id);
                    let jump = waiting.clone().and_then(|(agent, target)| {
                        board
                            .agents
                            .iter()
                            .position(|a| a.id == agent)
                            .map(|idx| (agent, target, idx))
                    });
                    match jump {
                        Some((agent, target, idx)) => {
                            if ui.view != View::Screen {
                                ui.view = View::Screen;
                            }
                            ui.select_agent(idx);
                            ui.fleet.pending_jump = Some((agent, target));
                            // No press toast: the screen moving to the
                            // asking agent IS the feedback; the landing
                            // speaks its quiet `→ pane (agent)` when the
                            // strip arrives.
                        }
                        None => {
                            // A jump already IN FLIGHT for the agent the
                            // console just landed on (the strip is still
                            // empty — the cleared state): the honest
                            // empty would LIE here ("no waiting panes on
                            // kkk" while the cursor rides to kkk's
                            // question). The second press re-affirms the
                            // ride instead (wave 877).
                            if let Some((agent, target)) = ui.fleet.pending_jump.clone() {
                                let host = ui.display_name(&agent);
                                toast(ui, format!("→ {target} ({host})"), false);
                            } else {
                                // Nobody addressable holds the question:
                                // the cache's id left the roster (the
                                // walk names ids — a stale entry finds no
                                // row), or nobody waits at all. Either
                                // way the honest words stand and the
                                // selection stays (the wave-909 rule: no
                                // blind ride).
                                let msg = if name.is_empty() {
                                    "no waiting panes".to_string()
                                } else {
                                    format!("no waiting panes on {name}")
                                };
                                toast(ui, msg, false);
                            }
                        }
                    }
                }
            }
            return Ok(());
        }
        // Jump back (ctrl+o): the fleet's alternate screen (herdr's
        // `last_pane` lesson — "prefix+tab for global back-and-forth").
        // Every move snapshots where the console stood; this chord returns
        // to it — agent AND pane — and flips again: the operator's
        // ping-pong between two places is one key, not a re-search. The
        // verdict is pure ([crate::jump_back::plan]): nothing recorded →
        // the honest zero; the record IS here → words, no churn; the
        // recorded host left the roster → words, the record HELDS (hosts
        // rejoin); otherwise the landing — cross-host through select_agent
        // + the pending jump (the ctrl+n order: the move clears a jump, so
        // the jump is set AFTER), same-host through select_pane, a missing
        // pane through the same pending jump whose arrival speaks its
        // honest `gone`. Behind the direct handover: there the agent owns
        // the keyboard, ctrl+o is its own. In copy mode the chord waits —
        // the copy grammar holds the keys (the ctrl+g rule).
        KeyCode::Char('o') if ctrl => {
            use crate::jump_back::Plan;
            let roster: Vec<(String, String)> = board
                .agents
                .iter()
                .map(|a| (a.id.clone(), a.name.clone()))
                .collect();
            let cur_agent = ui.sel_id.clone();
            let cur_pane = ui.pane().map(|p| p.target);
            match crate::jump_back::plan(
                ui.prev_aim.as_ref(),
                &cur_agent,
                cur_pane.as_deref(),
                &roster,
            ) {
                Plan::Nowhere => {
                    toast(
                        ui,
                        "no earlier place yet — ctrl+o remembers where you came from".into(),
                        false,
                    );
                }
                Plan::AlreadyThere => {
                    toast(ui, "jump back: you are at the earlier place".into(), false);
                }
                Plan::HostGone { name } => {
                    toast(
                        ui,
                        format!("{name} left the roster — the way back holds until it returns"),
                        false,
                    );
                }
                Plan::Land { idx, pane } => {
                    if ui.view != View::Screen {
                        ui.view = View::Screen;
                    }
                    let land_id = roster[idx].0.clone();
                    let same = land_id == cur_agent;
                    match pane {
                        None => {
                            // The recorded place was the host itself: the
                            // same-host verdict is AlreadyThere upstream —
                            // this arm only ever moves.
                            if !same {
                                ui.select_agent(idx);
                            }
                        }
                        Some(t) => {
                            if same {
                                match ui.panes.iter().position(|p| p.target == t) {
                                    Some(pi) => ui.select_pane(pi),
                                    None => ui.fleet.set_pending_jump(land_id, t),
                                }
                            } else {
                                ui.select_agent(idx);
                                // select_agent clears a pending jump (a
                                // manual move outranks it) — the jump is
                                // set AFTER the move, exactly the ctrl+n
                                // order.
                                ui.fleet.set_pending_jump(land_id, t);
                            }
                        }
                    }
                }
            }
            return Ok(());
        }
        _ => {}
    }

    match ui.view {
        View::Screen => screen_keys(ui, board, key),
        View::Workflows => crate::workflows::workflow_keys(ui, board, key),
        View::Hosts => crate::hosts::host_keys(ui, board, key),
    }
}

/// Write an OSC 52 set-clipboard sequence to the terminal (best-effort;
/// terminals without OSC52 ignore it). No external clipboard tool needed.
/// `y` → clipboard. Outside tmux: the raw OSC52. Inside tmux: the raw
/// sequence PLUS the tmux passthrough wrapper — modern tmux (`set-clipboard
/// external`, the default) forwards the raw one to the outer terminal
/// itself, older/locked-down tmuxes drop it but forward the wrapped copy
/// when `allow-passthrough` is on. The payload is identical, so a terminal
/// that sees both applies the same clipboard twice — harmless.
pub(crate) fn osc52_bytes(text: &str, in_tmux: bool) -> Vec<u8> {
    let seq = copy_mode::osc52_sequence(text);
    if !in_tmux {
        return seq.into_bytes();
    }
    let mut bytes = seq.clone().into_bytes();
    bytes.extend_from_slice(&crate::notify::wrap_tmux_passthrough(seq.as_bytes()));
    bytes
}

/// The ONE mouth every yank rides (wave 1151): the OSC52 write to the
/// system clipboard, the held slot ctrl+v pastes from, and the teaching
/// toast. Four sites converged here (copy mode's `y`, a mouse drag, the
/// inbox list and detail) — the old code emitted + toasted per-site, so
/// the held text existed nowhere inside the console and the only way from
/// "read an error in the pane" to "paste it into a prompt" was the outer
/// terminal's clipboard dance.
pub(crate) fn yank_out(ui: &mut Ui, text: &str) {
    emit_osc52(text, ui.term_caps.tmux);
    ui.clip = text.to_string();
    let n = text.chars().count();
    toast(ui, format!("copied {n} chars · ctrl+v pastes"), false);
}

pub(crate) fn emit_osc52(text: &str, in_tmux: bool) {
    let bytes = osc52_bytes(text, in_tmux);
    #[cfg(test)]
    {
        // The suite is not a terminal: under test the "stdout" is the
        // harness's log, and a raw OSC52 in it is a clipboard WRITE for
        // every OSC52-capable viewer of that log (kitty / ghostty /
        // wezterm / tmux-passthrough) — the old emitter bypassed the
        // harness capture and sprayed `]52;c;…` ten times per `cargo
        // test`. The bytes land in a sink tests assert on; the
        // production path below stays byte-identical.
        osc52_sink()
            .lock()
            .expect("osc52 sink")
            .extend_from_slice(&bytes);
    }
    #[cfg(not(test))]
    {
        use std::io::Write;
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(&bytes);
        let _ = out.flush();
    }
}

/// Test-only receiver for the bytes a yank WOULD write (see
/// [`emit_osc52`]): under `cfg(test)` the emitter feeds this instead of
/// the harness's stdout. Process-wide — yank tests share it, so pins
/// assert on their own payload's presence, never on the sink's whole
/// content.
#[cfg(test)]
pub(crate) fn osc52_sink() -> &'static std::sync::Mutex<Vec<u8>> {
    static SINK: std::sync::Mutex<Vec<u8>> = std::sync::Mutex::new(Vec::new());
    &SINK
}

/// Write the title bytes to the terminal (best-effort). Under test the
/// bytes land in the shared console-sequences sink (see [`emit_osc52`] and
/// `osc52_sink`) — an OSC 0 in the harness's captured log would repaint
/// every log viewer's title bar (the osc52 lesson, one family further).
pub(crate) fn emit_title(bytes: &[u8]) {
    #[cfg(test)]
    {
        osc52_sink()
            .lock()
            .expect("osc52 sink")
            .extend_from_slice(bytes);
    }
    #[cfg(not(test))]
    {
        use std::io::Write;
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(bytes);
        let _ = out.flush();
    }
}

// === screen view (the agent wrapper) =====================================

fn screen_keys(ui: &mut Ui, _board: &Board, key: KeyEvent) -> Result<()> {
    let code = key.code;
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    match code {
        // Agent / pane selection — the ←/→ twin's vertical half: the verbs
        // belong to the EMPTY line. With text IN the line it is being
        // edited; a single line has no vertical motion, so ↑/↓ are a no-op
        // — never a silent fleet switch under an unsent draft (live find,
        // wave 852: a draft on `local` aimed itself at a send-only host on
        // a stray ↓, the line still showing the words it would never send
        // there).
        KeyCode::Up if ui.input.as_str().is_empty() => {
            let n = ui.agents().len();
            if n > 0 {
                let next = ui.agent_idx.saturating_sub(1).min(n - 1);
                // A verb that cannot move switches nothing (live find,
                // wave 917): at the TOP of the roster the re-pick ran the
                // whole select_agent — the pane snapped to the first one
                // and the screen cleared, for an arrow that changed
                // neither the agent nor anything else. The ↓ arm's end
                // guard was already honest; the twin arms now match it.
                if next != ui.agent_idx {
                    ui.select_agent(next);
                }
            }
        }
        KeyCode::Down if ui.input.as_str().is_empty() => {
            let n = ui.agents().len();
            if n > 0 && ui.agent_idx + 1 < n {
                ui.select_agent(ui.agent_idx + 1);
            }
        }
        // With TEXT in the line ↑/↓ walk the sent-line history (readline
        // semantics): ↑ recalls the older sent entry, ↓ comes back, and ↓
        // past the newest hands the interrupted draft back. The fleet verbs
        // stay the EMPTY line's — the 852 contract keeps both halves: no
        // fleet switch ever happens under a draft, and the draft is never
        // silently lost (the stash returns it).
        KeyCode::Up if !ui.input.as_str().is_empty() => {
            if let Some(line) = ui.hist.older(ui.input.as_str()) {
                ui.input = crate::text_editor::TextEditor::from(line.as_str());
            }
        }
        KeyCode::Down if !ui.input.as_str().is_empty() => {
            if let Some(line) = ui.hist.newer() {
                ui.input = crate::text_editor::TextEditor::from(line.as_str());
            }
        }
        // ←/→: an EMPTY line browses panes (the documented verb); a line
        // with text is being edited — the cursor moves instead. ONE arm
        // each, so the regime can't shadow and can't lose the editor (the
        // first draft had the browse arm first: ← with text switched the
        // pane and never moved the cursor — caught by the routing pin
        // before any commit).
        KeyCode::Left => {
            if ui.input.as_str().is_empty() {
                if !ui.panes.is_empty() {
                    // The ← twin of the ↑ guard: at the FIRST pane the
                    // re-pick cleared the screen and reset the scroll for
                    // an arrow that moved nothing (wave 917).
                    let next = ui.pane_idx.saturating_sub(1);
                    if next != ui.pane_idx {
                        ui.select_pane(next);
                    }
                }
            } else {
                ui.input.handle_key(&key);
            }
        }
        KeyCode::Right => {
            if ui.input.as_str().is_empty() {
                if ui.pane_idx + 1 < ui.panes.len() {
                    ui.select_pane(ui.pane_idx + 1);
                }
            } else {
                ui.input.handle_key(&key);
            }
        }
        // The input line. With text IN the line it is being edited — the
        // cursor/editing keys belong to it (the herdr rule for a text
        // field): ←/→ move the cursor, Home/End, ctrl+a/e line ends,
        // ctrl+u/k kill, ctrl+w kill word, ctrl+b/ctrl+f (and ctrl+←/→)
        // word motion, ctrl+d delete forward, Delete forward. An EMPTY
        // line has nothing to edit — ←/→ browse panes and ctrl+u/d/e/End
        // scroll/snap as documented. esc clears (browse again); ctrl+y/F2
        // copy mode and ctrl+t/p verbs stay theirs in BOTH regimes;
        // ctrl+k is the pane verb only while the line is EMPTY — with
        // text it is the editor's kill-to-end (the same herdr rule as
        // ctrl+u/w above, and the words README/F1/help speak).
        KeyCode::Enter => ui.send_input(),
        KeyCode::Backspace | KeyCode::Delete | KeyCode::Home => {
            ui.input.handle_key(&key);
        }
        KeyCode::End if !ui.input.as_str().is_empty() => {
            ui.input.handle_key(&key);
        }
        // End = the same snap-to-live (HELP documents "ctrl+e (or End)";
        // the key used to fall into `_ => {}` — a documented dead key).
        // With text in the line End is the line's cursor-end (above).
        KeyCode::End => ui.scroll_by(-i32::from(ui.max_scroll())),
        KeyCode::Esc => {
            ui.input.clear();
            // Clearing ends the walk too: the stash dies with the line
            // (bash's ctrl+c semantics — the draft was abandoned).
            ui.hist.end_walk();
        }
        // Scrollback (the herdr lesson: the terminal IS the screen, so it
        // must scroll). Wheel does the same; End/ctrl+e snaps back to live.
        KeyCode::PageUp => ui.scroll_by(i32::from(ui.screen_h.max(1))),
        KeyCode::PageDown => ui.scroll_by(-i32::from(ui.screen_h.max(1))),
        KeyCode::Char('u') if ctrl && ui.input.as_str().is_empty() => {
            ui.scroll_by(i32::from((ui.screen_h / 2).max(1)))
        }
        KeyCode::Char('d') if ctrl && ui.input.as_str().is_empty() => {
            ui.scroll_by(-i32::from((ui.screen_h / 2).max(1)))
        }
        KeyCode::Char('e') if ctrl && ui.input.as_str().is_empty() => {
            ui.scroll_by(-i32::from(ui.max_scroll()))
        }
        // With text in the line the editor also owns ctrl+a/e (line ends),
        // ctrl+u (kill to start — the empty line still half-pages), ctrl+w
        // (kill word), ctrl+d (delete forward).
        KeyCode::Char(c)
            if ctrl
                && matches!(c, 'a' | 'e' | 'u' | 'w' | 'd')
                && !ui.input.as_str().is_empty() =>
        {
            ui.input.handle_key(&key);
        }
        KeyCode::Char(c) if ctrl && matches!(c, 'b' | 'f') => {
            // Readline word motion (ctrl+b/ctrl+f) — no empty-line meaning
            // existed, the editor takes it in both regimes.
            ui.input.handle_key(&key);
        }
        KeyCode::Char(c) if !ctrl => {
            // Typing while scrolled = you want to write: snap to live first.
            if ui.scroll > 0 {
                ui.scroll_by(-i32::from(ui.max_scroll()));
            }
            ui.input.insert(&c.to_string());
        }
        // Copy mode (P1.1): pin the screen, move a cursor, select, yank
        // via OSC52. ctrl+y / F2 (plain `y` still types into the pane).
        KeyCode::Char('y') if ctrl => ui.enter_copy_mode(),
        KeyCode::F(2) => ui.enter_copy_mode(),
        // Direct mode (wave 5): hand the keyboard to the agent — Tab
        // completion, arrows, ctrl+c, Esc. ctrl+t again returns.
        KeyCode::Char('t') if ctrl => ui.enter_direct(),
        // The held paste (wave 1151): ctrl+v inserts what the console
        // copied — the compose line is the surface the yank was FOR
        // (read an error in the pane, paste it into the next prompt).
        // Same path a bracketed paste takes (fold to one line, land at
        // the caret, no early Enter); nothing held says so instead of
        // being a dead key. In direct mode the chord never arrives here
        // — it is the pane's C-v byte (the 1014 law).
        KeyCode::Char('v') if ctrl => {
            if ui.clip.is_empty() {
                toast(
                    ui,
                    "nothing held — copy-mode y, a drag or an inbox y fills ctrl+v".into(),
                    true,
                );
            } else {
                let held = ui.clip.clone();
                ui.paste_compose(&held);
            }
        }
        // Pane lifecycle.
        KeyCode::Char('p') if ctrl => {
            let name = ui.agent_name();
            if ui.agent().is_some_and(|a| !a.accepts_commands) {
                toast(
                    ui,
                    format!("{name} is send-only — pick a host that runs things"),
                    true,
                );
                return Ok(());
            }
            // Wave 822: the CLI probe is a wire Exec — it used to ride ON
            // the ctrl+p keypress (the form opened only after the reply,
            // up to a full reply bound on a silent host) and again on
            // EVERY key inside the form. The form opens instantly with
            // shell offered; the probe lands from the worker and patches
            // the carried list (the 747 tail: no key waits on the wire).
            // The probe and the form's prefill speak the AIM word (wave
            // 914): the name when it uniquely resolves (the human word
            // rides the wire exactly), the host's ID on twins — the
            // wave-913 keyspace, the shared name would ride into the
            // resolver's honest ambiguity refusal.
            let id = ui.agent_id();
            let aim = aim_prefill(&ui.agents(), &name, &id);
            let job = next_job_id();
            let (tx, req, aid) = (ui.job_tx.clone(), ui.req.clone(), aim.clone());
            std::thread::spawn(move || {
                let (clis, err) = match detect_cli_templates(&models::ReqCmd(&req), &aid) {
                    Ok(v) => (v, None),
                    Err(e) => (vec![0], Some(e)),
                };
                let _ = tx.send(JobDone::Clis {
                    job,
                    agent: aid,
                    clis,
                    err,
                });
            });
            ui.modal = Some(Modal::PaneForm {
                field: 0,
                agent: TextEditor::new(aim.as_str(), true),
                name: TextEditor::new("", true),
                cwd: TextEditor::new("", true),
                cli_idx: 0,
                clis: vec![0],
                job: Some(job),
            });
        }
        // With TEXT in the line ctrl+k belongs to the editor (kill to
        // end — the herdr rule, and the words README/F1/help speak: "with
        // text in the line these edit it"). A readline ctrl+k mid-edit
        // must never land one `y` away from killing the pane (live find,
        // wave 1442: the confirm opened over a half-typed line and ate
        // the next key as its "no").
        KeyCode::Char('k') if ctrl && !ui.input.as_str().is_empty() => {
            ui.input.handle_key(&key);
        }
        KeyCode::Char('k') if ctrl => {
            if let Some(p) = ui.pane() {
                let target = p.target.clone();
                // The question speaks the name (the words), the action
                // rides the id (the wire — wave 913): on twins the kill
                // lands on the aimed host, never on the first name match
                // the resolver refuses anyway.
                let name = ui.agent_name();
                let id = ui.agent_id();
                ui.modal = Some(Modal::Confirm {
                    question: format!("kill pane {target} on {name}?"),
                    then_do: Box::new(Action::KillPane { agent: id, target }),
                    restore: None, // nothing under the question on [1]
                });
            } else {
                // Wave 841 (the 839 class): the footer advertises
                // `ctrl+k kill`, and a no-pane press used to swallow
                // silently — an advertised verb has only two honest
                // states, action or words. The words are the situation's
                // own: on a send-only host the pane can never exist (the
                // ctrl+p guard's words, never advice a key that refuses
                // back), otherwise the compose-send refusal names the key
                // that acts.
                let name = ui.agent_name();
                if ui.send_only_check(&name).is_err() {
                    toast(
                        ui,
                        format!("{name} is send-only — pick a host that runs things"),
                        true,
                    );
                } else {
                    toast(ui, "no pane to kill — ctrl+p starts one".into(), true);
                }
            }
        }
        _ => {}
    }
    Ok(())
}

// === workflows view (the board) ==========================================

/// P1.4: `t` on a board row → the FIRED task in full (`TaskGet` on the
/// destination host — through the `UiRequest` channel, with the send-only
/// guard; never a private wire connection) in a scrollable transcript.
/// BACKLOG #15: the modal opens IMMEDIATELY in a loading state and a
/// detached worker parks on the reply bound — a silent host costs the
/// console nothing (it used to eat the full 30 s `CMD_REPLY_TIMEOUT` before
/// the toast). A workflow that hasn't fired has nothing to show.
pub(crate) fn open_task_transcript(ui: &mut Ui, wf: &Workflow, restore: Option<Box<Modal>>) {
    use drover_core::remote_agents_shared::Command;
    let Some(task_id) = wf.fired_task.clone() else {
        toast(ui, "no fired task yet — nothing to show".into(), true);
        return;
    };
    let agent = wf.dst_agent.clone();
    // Send-only guard first (local roster check, no wire): never spawn a job
    // for a peer that runs nothing.
    if let Err(e) = ui.send_only_check(&agent) {
        toast(ui, format!("transcript: {e:#}"), true);
        return;
    }
    // The verify journal rides at open time (store read, no wire): the
    // WHY behind the verdict, below the task's own output. The core door
    // is the one detector both fronts share.
    let verify = drover_core::tasks::verify_journal(&ui.store, &wf.id);
    // The iteration paper-trail (the 826 book): every fired task of this
    // workflow, oldest first. The open lands on the CURRENT `fired_task`
    // (its last iteration); `p`/`n` walk the rest (wave 1146).
    let history = ui.store.fire_history(&wf.id).unwrap_or_default();
    let hcur = history
        .iter()
        .position(|(id, _)| id == &task_id)
        .unwrap_or(history.len().saturating_sub(1));
    let job = next_job_id();
    let tx = ui.job_tx.clone();
    let req = ui.req.clone();
    let wire_agent = agent.clone();
    std::thread::spawn(move || {
        let res = models::task_get_outcome(
            models::run_bounded(
                &req,
                &wire_agent,
                Command::TaskGet {
                    id: task_id.clone(),
                },
                drover_core::models::CMD_REPLY_TIMEOUT,
            ),
            &task_id,
        );
        let _ = tx.send(JobDone::Task { job, task: res });
    });
    ui.modal = Some(Modal::TaskTranscript {
        wf_name: wf.name.clone(),
        agent,
        task: None,
        scroll: 0,
        hx: 0,
        at_tail: false,
        verify,
        wf_id: Some(wf.id.clone()),
        verify_ts: wf.state_changed_at,
        receipt: None,
        job: Some(job),
        restore,
        filter: None,
        applied: String::new(),
        history,
        hcur,
    });
}

/// The journal's `T` (wave 771): a resumed dialog's task in FULL — the
/// receipt door 768 gave the CLI (`drover log <task-id>`) reachable from
/// the row that speaks the task. The host's TaskGet is the truth (the
/// detached job, the board-transcript way); if the host no longer keeps
/// the task, the modal falls back to the store's receipt — the evidence
/// survives where the work's record lives (the read is local, no wire).
pub(crate) fn open_resume_transcript(
    ui: &mut Ui,
    rt: &drover_core::store::ResumeTask,
    restore: Option<Box<Modal>>,
) {
    use drover_core::remote_agents_shared::Command;
    let agent = rt.agent.clone();
    // Send-only guard first (local roster check, no wire): never spawn a
    // job for a peer that runs nothing.
    if let Err(e) = ui.send_only_check(&agent) {
        toast(ui, format!("transcript: {e:#}"), true);
        return;
    }
    let receipt = ui.store.events(&rt.task_id).ok().and_then(|ev| {
        ev.iter()
            .rev()
            .find(|e| e.kind == "resume-ended")
            .map(|e| e.detail.clone())
    });
    let job = next_job_id();
    let tx = ui.job_tx.clone();
    let req = ui.req.clone();
    let wire_agent = agent.clone();
    let task_id = rt.task_id.clone();
    std::thread::spawn(move || {
        let res = models::task_get_outcome(
            models::run_bounded(
                &req,
                &wire_agent,
                Command::TaskGet {
                    id: task_id.clone(),
                },
                drover_core::models::CMD_REPLY_TIMEOUT,
            ),
            &task_id,
        );
        let _ = tx.send(JobDone::Task { job, task: res });
    });
    // The title carries the dialog the operator picked, cut to the
    // modal's frame (92 cols) — the full label stays in the store. The
    // cut speaks DISPLAY COLUMNS (the 868/872 discipline): 48 wide-glyph
    // chars painted 96 columns and the frame clipped the ellipsis off
    // the tail — the cut now ends at a glyph boundary inside the budget.
    let title = crate::ui::shorten(&drover_core::workflow::strip_ansi(rt.dialog.trim()), 48);
    ui.modal = Some(Modal::TaskTranscript {
        wf_name: title,
        agent,
        task: None,
        scroll: 0,
        hx: 0,
        at_tail: false,
        verify: Vec::new(),
        wf_id: None,
        verify_ts: 0,
        receipt,
        job: Some(job),
        restore,
        filter: None,
        applied: String::new(),
        history: Vec::new(),
        hcur: 0,
    });
}

/// `R` (re-arm): open the arm form pre-filled from an ENDED workflow's
/// contract. Shared by the board row and the workflow detail. An active
/// workflow refuses (it would fight its own loop).
pub(crate) fn open_rearm_form(ui: &mut Ui, wf: &Workflow) {
    if !drover_core::workflow::rearmable(&wf.state) {
        toast(ui, "re-arm (R) works on ended workflows only".into(), true);
        return;
    }
    let src = crate::src_picker::append_sources_to_text("", &wf.sources);
    // The form rides ON TOP of an open detail (the 800 rule, wave 860: a
    // reading surface never closes itself — the detail re-renders beneath,
    // esc returns to the contract; the board row has nothing open).
    ui.modal = Some(Modal::ArmForm(ArmFormData {
        field: 0,
        name: TextEditor::new(wf.name.as_str(), true),
        dst: TextEditor::new(wf.dst_agent.as_str(), true),
        // The contract's prompt rides VERBATIM (the 972 lesson, workflow
        // hand): the rows survive the prefill, so a CLI-born multi-line
        // prompt re-arms as itself — the renderer shows one row per line
        // and the form arms what it shows. The first keystroke still
        // replaces the whole field (the 136 semantics).
        prompt: TextEditor::new_verbatim(&wf.prompt, true),
        verify: TextEditor::new(wf.verify.as_ref().map_or("", |v| v.command.as_str()), true),
        verify_on: TextEditor::new(wf.verify.as_ref().map_or("", |v| v.agent.as_str()), true),
        max_iter: TextEditor::new(wf.max_iterations.to_string().as_str(), true),
        join_any: matches!(wf.join, drover_core::Join::Any),
        // The wake carries the REMAINING seconds — a stale absolute
        // deadline would fire instantly.
        wake_in: TextEditor::new(
            wf.wake_at
                .map(|t| (t.saturating_sub(drover_core::now_ms()) / 1000).to_string())
                .unwrap_or_default()
                .as_str(),
            true,
        ),
        gate: wf.require_gate,
        src: TextEditor::new(src.as_str(), true),
    }));
}

/// P3 #10/37: the arm form's src row → open live autonomous tasks (dst
/// first; Tab cycles all command-capable hosts)
/// (`task_list` over the wire — through `Ui::cmd`, the `UiRequest` channel, with
/// the send-only guard; never a private connection). The form is carried in
/// the picker, so g/Esc return to it. An empty task list falls back to the
/// CLI's `--src a:t` text form.
pub(crate) fn open_src_picker(ui: &mut Ui, form: ArmFormData, dst: &str) {
    use drover_core::remote_agents_shared::Command;
    // P3 #10-добор: the picker cycles ALL command-capable hosts, not just
    // dst — sources may live anywhere in the room.
    let Some(start) = crate::src_picker::src_start_host(&ui.agents(), dst) else {
        // Nothing cycles — an open picker with (0/0) in the header is a
        // dead modal. Say it and keep the form (the src row still accepts
        // typed agent:task pairs) — the refusal puts the carried form
        // back itself (the 864 guard: the contract holds under either
        // dispatch).
        toast(
            ui,
            "no command-capable hosts — type agent:task in the src row".into(),
            true,
        );
        ui.modal = Some(Modal::ArmForm(form));
        return;
    };
    // The repeat guard (wave 1314, the 1312/1313 sibling): a second `p`
    // on the same outstanding ask re-fired the host's `task_list` — the
    // form's silence read as a lost key. The repeat speaks; a CHANGED dst
    // (a different start host) is a new question and fires.
    if ui.src_pending.as_deref() == Some(start.as_str()) {
        toast(
            ui,
            format!("already fetching tasks on {start} — the picker lands here"),
            true,
        );
        ui.modal = Some(Modal::ArmForm(form));
        return;
    }
    // Send-only guard at press (wave 747): a peer that runs nothing
    // refuses before any thread exists — no loading limbo (§5 invariant).
    if let Err(e) = ui.send_only_check(&start) {
        toast(ui, format!("sources: {e}"), true);
        ui.modal = Some(Modal::ArmForm(form));
        return;
    }
    // The wire read detached (the tail of the wave-22/23 class): the form
    // rides with the job (the press emptied the modal's own editors); the
    // answer lands in the drain and builds the picker over it.
    ui.src_pending = Some(start.clone());
    let host = start.clone();
    spawn_wire_job(ui, start.as_str(), Command::TaskList, move |outcome| {
        JobDone::HostTasks {
            agent: host,
            outcome,
        }
    });
}

/// The picker construction with tasks in hand — the shared tail of the
/// press-time open path and of the drain's landing (wave 747). The form is
/// carried as-is (g/Esc return to what the operator actually typed).
fn open_src_picker_with_tasks(
    ui: &mut Ui,
    form: ArmFormData,
    dst: &str,
    tasks: Vec<drover_core::remote_agents_shared::AutonomousTask>,
) {
    let hosts = crate::src_picker::src_hosts(&ui.agents());
    if hosts.is_empty() {
        toast(
            ui,
            "no command-capable hosts — type agent:task in the src row".into(),
            true,
        );
        // The drain refusal keeps the form (the 864 guard): the carried
        // form comes back while the arm form is still what the operator
        // sees (this fn is only called from that landing).
        ui.modal = Some(Modal::ArmForm(form));
        return;
    }
    let host_idx = hosts.iter().position(|h| h == dst).unwrap_or(0);
    // hosts is non-empty here (the empty roster refused above) and
    // host_idx is in bounds (found, or 0) — the old `unwrap_or_else`
    // with a dst fallback was unreachable dead code (it read as if a
    // typed unknown dst could become the start host; it never could —
    // the 864 live drive chased it and came back empty-handed).
    let start = hosts[host_idx].clone();
    if tasks.is_empty() {
        toast(
            ui,
            format!("no tasks on {start} yet — arm via --src a:t"),
            true,
        );
        // The same guard: the words ride with the form they belong to —
        // the operator's typing never dies in a refusal (the 864 live
        // drive proved the old path kept it by dispatch accident; now it
        // holds by contract).
        ui.modal = Some(Modal::ArmForm(form));
        return;
    }
    ui.modal = Some(Modal::SrcPicker(SrcPickerState {
        form,
        agent: start.clone(),
        hosts,
        host_idx,
        tasks,
        picked: Vec::new(),
        cursor: 0,
        query: TextEditor::new("", true),
        typing: false,
        win: 0,
    }));
}

// === hosts view: the fleet as a tree =====================================
//
// The drover session-list lesson: things that belong to a host nest UNDER it
// and draw with tree rails (├─ / └─), collapsed until asked. Here a host
// opens into the CLIs found on it, and a CLI into the panes running it.

/// Per-pane activity (P1.2): last seen screen + detected state.
pub(crate) struct PaneActivity {
    state: AgentState,
    last_text: String,
}

/// Key for `Ui::pane_activity`.
fn pane_key(agent: &str, target: &str) -> String {
    format!("{agent}\u{0}{target}")
}

/// The aim word for the pane form's prefill and its CLI probe (wave 914):
/// the NAME when it is itself the unambiguous address — the resolver takes
/// it to exactly this host, so the human word rides the wire — and the ID
/// when the name is ambiguous (the twins' wave-913 contract: the shared
/// name would refuse honest-ambiguous and no pane would ever start on
/// either twin). Either way the submitted field text is an exact address.
pub(crate) fn aim_prefill(roster: &[drover_core::AgentInfo], name: &str, id: &str) -> String {
    match drover_core::peer::resolve_target(roster, name) {
        Ok(_) => name.to_string(),
        Err(_) => id.to_string(),
    }
}

/// Host diagnostics (`D` on a tree row, wave 1157): the modal opens
/// INSTANTLY with honest reading words; a detached worker parks on the
/// reply bound OFF the console thread and the drain fills the open modal
/// by job id (the 822 contract). SEND-ONLY gate first — a send-only peer
/// runs nothing, the probe would park its lane for nothing (the same
/// instant-fail contract as rescan/cmd).
pub(crate) fn host_diag(ui: &mut Ui, a: &drover_core::AgentInfo) {
    if !a.accepts_commands {
        toast(
            ui,
            format!("{} is send-only (it runs nothing)", a.name),
            true,
        );
        return;
    }
    let job = next_job_id();
    ui.modal = Some(Modal::HostDiag {
        name: a.name.clone(),
        job,
        res: None,
    });
    let (tx, rx) = tokio::sync::oneshot::channel();
    let sent = drover_core::models::send_bounded(
        &ui.req,
        UiRequest::Diag {
            agent: a.id.clone(),
            reply: tx,
        },
    );
    match sent {
        Ok(()) => {
            let (name, job_tx) = (a.name.clone(), ui.job_tx.clone());
            let _ = std::thread::Builder::new()
                .name("drover-diag".into())
                .spawn(move || {
                    // The core exec is bounded at 6 s; the worker waits a
                    // beat longer so the ENGINE's own words win the race.
                    let res = match drover_core::models::recv_bounded(rx, DIAG_WAIT) {
                        Ok(res) => res,
                        Err(_) => Err(format!(
                            "{name} went quiet — no answer in {} s (esc closes; try again)",
                            DIAG_WAIT.as_secs()
                        )),
                    };
                    let _ = job_tx.send(JobDone::Diag { job, res });
                });
        }
        Err(e) => {
            // The lane was full (a stalled wire call) — the modal is open
            // and honest: fill it here instead of promising an answer.
            if let Some(Modal::HostDiag { job: j, res, .. }) = &mut ui.modal {
                if *j == job {
                    *res = Some(Err(e.to_string()));
                }
            }
        }
    }
}

/// Manual "go look again": the engine auto-scans at startup and once a
/// minute; this is the impatient version.
/// Re-scan `a`'s CLIs and dialogs. The host comes from the caller (the row
/// under the cursor) — the verbs act on the host they show.
pub(crate) fn rescan(ui: &mut Ui, a: &drover_core::AgentInfo) {
    // SEND-ONLY gate (wave 28 lead): a send-only peer runs nothing, so a
    // re-scan can never be answered — the request would park that agent's
    // lane for up to the peer's command timeout while the console sits out
    // its 10 s bound for nothing. Same instant-fail contract as cmd/cmd_bg.
    if !a.accepts_commands {
        toast(
            ui,
            format!("{} is send-only (it runs nothing)", a.name),
            true,
        );
        return;
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    // BOUNDED send (BACKLOG #16): a full request queue means the engine is
    // stalled on a wire call — the old `blocking_send` here parked the whole
    // console. The scan is dropped at the door, honestly, instead.
    let sent = drover_core::models::send_bounded(
        &ui.req,
        UiRequest::Rescan {
            agent: a.id.clone(),
            reply: tx,
        },
    );
    match sent {
        Ok(()) => {
            // The WAIT moved off the console (wave 747 — the last bounded
            // park in a key path, this one 10 s): the worker keeps the
            // RESCAN_WAIT bound and the outcome speaks from the drain with
            // the same three words. The engine writes the board directly —
            // the operator sees it land whenever it lands.
            toast(ui, format!("scan of {} started", a.name), false);
            let (name, job_tx) = (a.name.clone(), ui.job_tx.clone());
            let _ = std::thread::Builder::new()
                .name("drover-scan".into())
                .spawn(move || {
                    let (words, err) = match drover_core::models::recv_bounded(rx, RESCAN_WAIT) {
                        // The reply carries the journal's own verdict words
                        // (engine::scan_words) — the toast composes them
                        // exactly like the F3 row does (name + words): one
                        // fact, both mouths, no bare "re-scanned" without
                        // the counts.
                        Ok(Ok(verdict)) => (format!("{name} {verdict}"), false),
                        Ok(Err(e)) => (e, true),
                        Err(_) => (
                            format!("scan of {name} still running — board updates when it lands"),
                            false,
                        ),
                    };
                    let _ = job_tx.send(JobDone::Scanned {
                        host: name,
                        words,
                        err,
                    });
                });
        }
        Err(e) => toast(ui, e.to_string(), true),
    }
}

/// The detected CLIs of `agent` from the board's auto-scan. None = the scan
/// hasn't landed yet (host joined a moment ago).
pub(crate) fn board_detected<'b>(
    board: &'b Board,
    agent: &str,
) -> Option<&'b Vec<models::Detected>> {
    board.detected.get(agent)
}

/// The model picker for (agent, kind) — the `m` verb, shared by the host row
/// and the CLI row (on a CLI row it edits THAT CLI, not "the first editable").
/// BACKLOG #15: the picker opens IMMEDIATELY, empty, with a loading row —
/// the two wire reads (current model + live list, up to 60 s on a silent
/// host) park a detached worker, not the console thread. `drain_jobs` fills
/// the list, swaps to the free-text form when the host has none, or toasts
/// and closes when the host never answered.
///
/// The whole `Detected` rides along (not just kind+home): its XDG roots are
/// the difference between reading the companion's config and the owner's
/// (wave 847).
pub(crate) fn model_picker_for(ui: &mut Ui, agent: &drover_core::AgentInfo, det: models::Detected) {
    // Send-only guard first (local roster check, no wire): never spawn a job
    // for a peer that runs nothing.
    if let Err(e) = ui.send_only_check(&agent.id) {
        toast(ui, format!("models: {e}"), true);
        return;
    }
    let kind = det.kind;
    // The WHERE word (the 1031 contract, model half): the frame names the
    // file the write touches — the detected roots are the difference
    // between the companion's isolated config and a home's.
    let path = models::config_target(&det).unwrap_or_default();
    let job = next_job_id();
    let tx = ui.job_tx.clone();
    let req = ui.req.clone();
    let aid = agent.id.clone();
    std::thread::spawn(move || {
        let cmd = models::ReqCmd(&req);
        // The probe: a host that can't answer this has no business offering
        // a model list — `fill_models` treats its failure as "host silent".
        let cur = models::inspect(&cmd, &aid, &det);
        let list = models::list_models(&cmd, &aid, &det).unwrap_or_default();
        let (current, err) = match cur {
            // The chain, not the bare top context: the parse word ("…:
            // parse TOML: …") must reach the toast, not die in the worker
            // thread (the 1299 subclass the worker-strings hid).
            Ok(st) => (st.model, None),
            Err(e) => (None, Some(format!("{e:#}"))),
        };
        let _ = tx.send(JobDone::Models {
            job,
            current,
            list,
            err,
        });
    });
    ui.modal = Some(Modal::ModelPicker(crate::model_picker::ModelPickerState {
        agent: agent.id.clone(),
        kind,
        models: Vec::new(),
        current: None,
        cursor: 0,
        job: Some(job),
        path,
        query: crate::text_editor::TextEditor::new("", false),
        typing: false,
        win: 0, // fresh open: the const applies until the first paint
    }));
}

// === modal handling ======================================================

/// Route a key inside a form: Tab/↓/↑ move, Esc cancels, ⏎ submits,
/// everything else edits the focused field.
pub(crate) fn form3(
    field: &mut usize,
    fields: &mut [&mut TextEditor],
    key: &KeyEvent,
) -> Option<()> {
    match key.code {
        KeyCode::Down | KeyCode::Tab => *field = (*field + 1) % fields.len().max(1),
        KeyCode::Up | KeyCode::BackTab => *field = field.saturating_sub(1),
        KeyCode::Esc => return None,       // cancel
        KeyCode::Enter => return Some(()), // submit
        _ => {
            if let Some(b) = fields.get_mut(*field) {
                b.handle_key(key);
            }
        }
    }
    Some(()) // continue
}

/// The F1 help, F3 journal, F4 settings and ctrl+k palette OPENERS — one
/// source for the global arms and the surface-verb intercept below (the
/// content was duplicated until the 1311 wave; two openers meant one
/// could drift while the other stayed honest).
fn open_help(ui: &mut Ui) {
    ui.modal = Some(Modal::Info {
        title: " help ".into(),
        body: crate::help::HELP.into(),
        scroll: 0,
        filter: None,
        applied: String::new(),
    });
}

fn open_journal(ui: &mut Ui, board: &Board) {
    let (can_stop, can_read) = {
        let rows = crate::journal::visible(&board.journal, "");
        crate::journal::row_verbs(&ui.store, rows.first().copied())
    };
    ui.modal = Some(Modal::Journal {
        entries: board.journal.clone(),
        query: crate::text_editor::TextEditor::default(),
        cursor: 0,
        can_stop,
        can_read,
        hx: 0,
    });
}

fn open_settings(ui: &mut Ui) {
    // No snapshot: the settings renderer reads ui.cfg every frame,
    // so a config.toml reload under the OPEN modal shows up (the
    // 1021 live find — the open-time clone kept selling osc9/1000 ms
    // against the modal's own "what you are actually running").
    ui.modal = Some(Modal::Settings);
}

fn open_palette(ui: &mut Ui) {
    let is_workflows = ui.view == View::Workflows;
    ui.modal = Some(Modal::Palette {
        items: palette::cmds_for(is_workflows),
        query: crate::text_editor::TextEditor::default(),
        cursor: 0,
    });
}

/// Bare esc on the management views (\[2\]/\[3\]): home is the agent's screen
/// (the 832 affordance — the footers sell `esc screen`), and the jump SAYS
/// where it landed. The silent landing bit the live work four waves running
/// (1310/1313/1315/1316): an esc meant for an already-closed modal re-aimed
/// the console at \[1\] invisibly, and the next n/y typed into the pane
/// instead of the board — three E2E walks died to the recovery (Tab, header
/// check, verb). Feedback is never invisible (the 134 law): the word names
/// the landing and the aimed agent rides it — the same grammar as the
/// ctrl+n/ctrl+o jump words. ONE helper for both views (two writers of the
/// same jump = one drifts); the digit jumps stay wordless on purpose —
/// `1` has no second role, it IS the jump.
pub(crate) fn esc_home(ui: &mut Ui) {
    ui.view = View::Screen;
    ui.landing_refresh();
    let name = ui.agent_name();
    if name.is_empty() {
        toast(ui, "→ screen".into(), false);
    } else {
        toast(ui, format!("→ screen ({name})"), false);
    }
}

/// A surface verb always speaks its surface — the 759 family made total
/// (the live 1311 find). F1 help, F3 journal, F4 settings and ctrl+k
/// palette are global verbs: the header hints them on every view and the
/// help promises "from anywhere". Over one of the console's READ-ONLY
/// overlays — help, settings, journal, host diag, the workflow contract
/// — the verb opens, and the same verb over its own surface toggles it
/// closed (the 891 family rule). The old per-modal catch-alls ATE the
/// verb instead — three surfaces, three ways to lose one press: F3 over
/// help closed the help and the journal never came (info_key's
/// foreign-key close), settings closed on ANY key, the journal's editor
/// swallowed F1/F4 in silence. Modals that hold typed text or a pending
/// decision (forms, palette, confirm, transcript, inbox, pickers) keep
/// the swallow — a verb never destroys authored input; esc is the way
/// out of those (guard: key_close_tests). Returns false when nothing
/// was handled: with no modal open the global arms own these keys, and
/// over an authored modal the swallow stands.
fn surface_verb_over_reading(ui: &mut Ui, board: &Board, key: &KeyEvent) -> bool {
    // The read-only family: nothing authored is ever lost to a verb. A
    // confirm riding a contract detail is STILL a pending decision —
    // the question wins, not the detail beneath it.
    let reading = match &ui.modal {
        Some(m) => matches!(
            m,
            Modal::Info { .. } | Modal::Settings | Modal::Journal { .. } | Modal::HostDiag { .. }
        ),
        None => ui.detail.is_some(),
    };
    if !reading {
        return false;
    }
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let same = match key.code {
        KeyCode::F(1) => Some(matches!(ui.modal, Some(Modal::Info { .. }))),
        KeyCode::F(3) => Some(matches!(ui.modal, Some(Modal::Journal { .. }))),
        KeyCode::F(4) => Some(matches!(ui.modal, Some(Modal::Settings))),
        // The palette keeps its own view gate (Screen view: ctrl+k stays
        // "kill pane") and its own toggle — the palette is not in the
        // reading family, so its ctrl+k still lands in palette_key.
        KeyCode::Char('k') if ctrl && ui.view != View::Screen && !ui.direct => Some(false),
        _ => None,
    };
    match same {
        None => false,
        // The opener toggles: the close arm RETURNS, no re-creation
        // (the invisible-modal class, key_close_tests).
        Some(true) => {
            ui.modal = None;
            true
        }
        Some(false) => {
            match key.code {
                KeyCode::F(1) => open_help(ui),
                KeyCode::F(3) => open_journal(ui, board),
                KeyCode::F(4) => open_settings(ui),
                _ => open_palette(ui),
            }
            true
        }
    }
}

pub(crate) fn modal_key(ui: &mut Ui, board: &Board, modal: Modal, key: &KeyEvent) -> Result<()> {
    match modal {
        Modal::EnvelopeDetail {
            env,
            scroll,
            hx,
            row,
            query,
        } => crate::inbox::detail_key(ui, board, env, scroll, hx, row, query, key),
        Modal::Inbox {
            mail,
            cursor,
            query,
            typing,
        } => crate::inbox::modal_key(ui, board, mail, cursor, query, typing, key),
        Modal::Palette {
            items,
            query,
            cursor,
        } => crate::palette::palette_key(ui, board, items, query, cursor, key),
        Modal::Navigator { query, cursor } => crate::navigator::nav_key(ui, query, cursor, key),

        Modal::Journal {
            entries,
            query,
            cursor,
            can_stop: _,
            can_read: _,
            hx,
        } => crate::journal::journal_key(ui, entries, query, cursor, hx, key),

        Modal::Confirm {
            then_do, restore, ..
        } => crate::confirm::confirm_key(ui, *then_do, restore, key),
        Modal::DialogPicker {
            agent,
            agent_id,
            sessions,
            active,
            cursor,
            query,
            typing,
            win,
        } => crate::dialogs::picker_key(
            ui, agent, agent_id, sessions, active, cursor, query, typing, win, key,
        ),
        Modal::ResumeForm {
            agent,
            agent_id,
            provider,
            id,
            title,
            prompt,
        } => crate::forms::resume_form_key(ui, agent, agent_id, provider, id, title, prompt, key),
        Modal::SearchForm { agent, query } => crate::forms::search_form_key(ui, agent, query, key),
        Modal::FleetSearchForm { query } => crate::forms::fleet_search_form_key(ui, query, key),
        Modal::FleetHits {
            rows,
            cursor,
            notes,
            win,
        } => {
            let n = rows.len();
            let mut c = cursor;
            // Esc closed / Enter opened a transcript → don't re-create hits.
            let mut left = false;
            match key.code {
                KeyCode::Esc => {
                    // Closing the view cancels the WAIT (the 1313 law): a
                    // re-open asks fresh, not a stale inherit (wave 1315).
                    ui.cited_pending = None;
                    ui.modal = None;
                    ui.fleet_search = None;
                    left = true;
                }
                KeyCode::Down | KeyCode::Char('j') => c = (c + 1).min(n - 1),
                KeyCode::Up | KeyCode::Char('k') => c = c.saturating_sub(1),
                // The same paging as the per-host list (the wave-10 board
                // pattern; the window in `fleet_hits_rows` is
                // FLEET_HITS_VISIBLE rows).
                KeyCode::PageDown | KeyCode::PageUp => {
                    // The page rides what the renderer LAST painted (wave
                    // 870, the 868/869 contract): unpainted (0) → const.
                    let page = if win > 0 {
                        usize::from(win)
                    } else {
                        crate::fleet_search::FLEET_HITS_VISIBLE
                    };
                    c = crate::wf_filter::page_cursor(c, n, page, key.code == KeyCode::PageDown);
                }
                KeyCode::Char('g') => c = 0,
                KeyCode::Char('G') => c = n.saturating_sub(1),
                // The ends join the walk (the 1176/1177 dictionary):
                // Home/End reach the first/last hit like every list.
                KeyCode::Home => c = 0,
                KeyCode::End => c = n.saturating_sub(1),
                KeyCode::Char('o') => {
                    // The row's bench door (the 1030 dictionary, fleet
                    // edition): the row CARRIES its host (the label
                    // column) — `o` opens THAT agent's screen. ⏎ reads the
                    // context from the row's host; this one goes to watch
                    // and steer it. Refusal speaks, the merged hits and
                    // the cursor stay (841/800).
                    if let Some(r) = rows.get(c) {
                        if let Err(e) = crate::workflows::aim_screen_at(ui, board, &r.agent) {
                            toast(ui, e, true);
                        } else {
                            ui.modal = None;
                            left = true;
                        }
                    }
                }
                KeyCode::Enter => {
                    left = true;
                    // Jump to the cited context: the hit's OWN host answers
                    // (the context lives on that machine), same detached
                    // ask as the per-host jump; the transcript lands in the
                    // drain — and only while the cursor still sits on THIS
                    // hit.
                    let Some(r) = rows.get(c) else {
                        ui.modal = None;
                        ui.fleet_search = None;
                        return Ok(());
                    };
                    // The repeat guard (wave 1315, the family law): the
                    // fleet door of the same cited jump.
                    if ui.cited_pending.as_ref()
                        == Some(&(r.agent.clone(), r.hit.session_id.clone(), r.hit.seq))
                    {
                        toast(
                            ui,
                            "already fetching the transcript — the view lands here".into(),
                            true,
                        );
                        ui.modal = Some(Modal::FleetHits {
                            rows,
                            cursor: c,
                            notes,
                            win,
                        });
                        return Ok(());
                    }
                    if let Err(e) = ui.send_only_check(&r.agent) {
                        toast(ui, format!("transcript: {e:#}"), true);
                        return Ok(());
                    }
                    let (session_id, seq) = (r.hit.session_id.clone(), r.hit.seq);
                    ui.cited_pending = Some((r.agent.clone(), session_id.clone(), seq));
                    let (agent, provider, id, around) = (
                        r.agent.clone(),
                        r.hit.provider.clone(),
                        r.hit.session_id.clone(),
                        Some(r.hit.seq),
                    );
                    let cmd = drover_core::remote_agents_shared::Command::SessionGet {
                        provider,
                        id,
                        around_seq: around,
                        window: Some(6),
                    };
                    spawn_wire_job(ui, &agent, cmd, move |outcome| {
                        let outcome = outcome.map(|res| {
                            match res {
                            drover_core::remote_agents_shared::CommandResult::SessionTranscript {
                                messages,
                            } => Some(messages),
                            _ => None,
                        }
                        });
                        JobDone::FleetCited {
                            session_id,
                            seq,
                            outcome,
                        }
                    });
                }
                _ => {}
            }
            if !left {
                ui.modal = Some(Modal::FleetHits {
                    rows: rows.clone(),
                    cursor: c,
                    notes: notes.clone(),
                    win,
                });
            }
            Ok(())
        }
        Modal::FleetTranscript {
            rows,
            cursor,
            notes,
            ..
        } => {
            // Esc/⏎ back to the fleet hits (the window stays a quick peek).
            if matches!(key.code, KeyCode::Esc | KeyCode::Enter) {
                ui.modal = Some(Modal::FleetHits {
                    rows,
                    cursor,
                    notes,
                    win: 0, // re-open: the paint republishes within a frame
                });
            }
            Ok(())
        }
        Modal::SearchHits {
            agent,
            hits,
            cursor,
            win,
        } => {
            let n = hits.len();
            let mut c = cursor;
            // Esc closed / Enter opened a transcript → don't re-create hits.
            let mut left = false;
            match key.code {
                KeyCode::Esc => {
                    // Closing the view cancels the WAIT (the 1313 law): a
                    // re-open asks fresh, not a stale inherit (wave 1315).
                    ui.cited_pending = None;
                    ui.modal = None;
                    left = true;
                }
                KeyCode::Down | KeyCode::Char('j') => c = (c + 1).min(n - 1),
                KeyCode::Up | KeyCode::Char('k') => c = c.saturating_sub(1),
                // A broad query returns dozens of hits over 100+ dialogs —
                // page them like every other list (the wave-10 board
                // pattern; the window in `hits_rows` is HITS_VISIBLE rows).
                // Letters stay free: no letter-jump here.
                KeyCode::PageDown | KeyCode::PageUp => {
                    // The page rides what the renderer LAST painted (wave
                    // 870, the 868/869 contract): unpainted (0) → const.
                    let page = if win > 0 {
                        usize::from(win)
                    } else {
                        crate::transcript::HITS_VISIBLE
                    };
                    c = crate::wf_filter::page_cursor(c, n, page, key.code == KeyCode::PageDown);
                }
                KeyCode::Char('g') => c = 0,
                KeyCode::Char('G') => c = n.saturating_sub(1),
                // The ends join the walk (the 1176/1177 dictionary):
                // Home/End reach the first/last hit like every list.
                KeyCode::Home => c = 0,
                KeyCode::End => c = n.saturating_sub(1),
                KeyCode::Char('o') => {
                    // The row's bench door (the 1030 dictionary, hits
                    // edition): the hit NAMES its host — `o` opens THAT
                    // agent's screen, the product's main surface. ⏎ reads
                    // six messages around the hit; this one goes to watch
                    // and steer. Refusal speaks and the hits STAY (the
                    // 841 rule — an advertised verb never swallows, the
                    // 800 rule — a reading surface never closes itself).
                    if let Err(e) = crate::workflows::aim_screen_at(ui, board, &agent) {
                        toast(ui, e, true);
                    } else {
                        ui.modal = None;
                        left = true;
                    }
                }
                KeyCode::Enter => {
                    left = true;
                    // Jump to the cited context: a window around the hit.
                    // Detached (wave 747): the ask spawns, the hits view
                    // stays; the transcript lands in the drain — and only
                    // while the cursor still sits on THIS hit.
                    let Some(h) = hits.get(c) else {
                        ui.modal = None;
                        return Ok(());
                    };
                    // The repeat guard (wave 1315, the family law): a
                    // second ⏎ on the same outstanding ask re-fired the
                    // host's SessionGet — the view's silence read as a
                    // lost key. The repeat speaks; another row is another
                    // question and fires.
                    if ui.cited_pending.as_ref()
                        == Some(&(agent.clone(), h.session_id.clone(), h.seq))
                    {
                        toast(
                            ui,
                            "already fetching the transcript — the view lands here".into(),
                            true,
                        );
                        ui.modal = Some(Modal::SearchHits {
                            agent,
                            hits,
                            cursor: c,
                            win,
                        });
                        return Ok(());
                    }
                    if let Err(e) = ui.send_only_check(&agent) {
                        toast(ui, format!("transcript: {e:#}"), true);
                        return Ok(());
                    }
                    let (session_id, seq) = (h.session_id.clone(), h.seq);
                    ui.cited_pending = Some((agent.clone(), session_id.clone(), seq));
                    let (agent2, provider, id, around) = (
                        agent.clone(),
                        h.provider.clone(),
                        h.session_id.clone(),
                        Some(h.seq),
                    );
                    let cmd = drover_core::remote_agents_shared::Command::SessionGet {
                        provider,
                        id,
                        around_seq: around,
                        window: Some(6),
                    };
                    let hits_ref = agent.as_str();
                    spawn_wire_job(ui, hits_ref, cmd, move |outcome| {
                        // The old arms, folded: a transcript opens the view; ANY
                        // other answer keeps the hits silently (`Ok(_) => {}`).
                        let outcome = outcome.map(|res| {
                            match res {
                            drover_core::remote_agents_shared::CommandResult::SessionTranscript {
                                messages,
                            } => Some(messages),
                            _ => None,
                        }
                        });
                        JobDone::Cited {
                            agent: agent2,
                            session_id,
                            seq,
                            outcome,
                        }
                    });
                }
                _ => {}
            }
            if !left {
                let (a, hs) = (agent.clone(), hits.clone());
                ui.modal = Some(Modal::SearchHits {
                    agent: a,
                    hits: hs,
                    cursor: c,
                    win,
                });
            }
            Ok(())
        }
        Modal::TranscriptView {
            agent,
            hits,
            cursor,
            ..
        } => {
            // Esc/⏎ back to the hits (the window stays a quick peek).
            if matches!(key.code, KeyCode::Esc | KeyCode::Enter) {
                let (a, hs) = (agent, hits);
                ui.modal = Some(Modal::SearchHits {
                    agent: a,
                    hits: hs,
                    cursor,
                    win: 0, // re-open: the paint republishes within a frame
                });
            }
            Ok(())
        }
        // P1.4 transcript: scroll inside; esc always closes; never re-created
        // after close (the invisible-modal bug class). Left/Right scroll long
        // lines horizontally (P1.4 dobór). BACKLOG #15: `task: None` = still
        // loading — the scroll keys are harmless (render clamps to the
        // loading body), and the fill only happens via `drain_jobs` while
        // THIS modal (same job id) is open.
        Modal::TaskTranscript {
            wf_name,
            agent,
            task,
            scroll,
            hx,
            at_tail,
            verify,
            wf_id,
            verify_ts,
            receipt,
            job,
            restore,
            filter,
            applied,
            history,
            hcur,
        } => crate::transcript::transcript_key(
            ui, wf_name, agent, task, scroll, hx, at_tail, verify, wf_id, verify_ts, receipt, job,
            restore, filter, applied, history, hcur, key,
        ),

        Modal::Info {
            title,
            body,
            scroll,
            filter,
            applied,
        } => crate::help::info_key(
            &mut ui.modal,
            title,
            body,
            scroll,
            filter,
            applied,
            key,
            // The body budget: the painted inner height minus the footer
            // row (the footer is chrome, never a body row — the window
            // math must agree with the painter, the 868 contract).
            crate::help::body_budget(usize::from(ui.modal_h)),
        ),
        Modal::Settings => crate::settings::settings_key(ui),
        Modal::HostDiag { .. } => crate::diag::diag_key(ui),
        Modal::PaneForm {
            field,
            agent,
            name,
            cwd,
            cli_idx,
            clis,
            job,
        } => crate::forms::pane_form_key(ui, field, agent, name, cwd, cli_idx, clis, job, key),
        Modal::ArmForm(mut f) => crate::forms::arm_form_key(ui, &mut f, key),
        Modal::SrcPicker(p) => crate::src_picker::picker_key(ui, p, key),
        Modal::HostPicker(p) => crate::host_picker::picker_key(ui, p, key),
        Modal::SendForm {
            field,
            to,
            topic,
            payload,
            inbox_return,
        } => crate::forms::send_form_key(ui, field, to, topic, payload, inbox_return, key),
        Modal::ModelPicker(p) => crate::model_picker::picker_key(ui, p, key),
        Modal::ModelForm {
            agent,
            kind,
            value,
            path,
        } => crate::forms::model_form_key(ui, agent, kind, value, path, key),
        Modal::KeyForm {
            agent,
            kind,
            provider,
            value,
            path,
        } => crate::forms::key_form_key(ui, agent, kind, provider, value, path, key),
    }
}

// === toasts ==============================================================

/// P1.3: write an out-of-band terminal notification (OSC 9 / BEL) to stdout,
/// bypassing ratatui. Best-effort; a dumb terminal must not break the console.
fn emit_terminal_notification(
    mode: crate::notify::NotifyMode,
    caps: crate::notify::TermCaps,
    message: &str,
) {
    let bytes = crate::notify::notification_bytes(mode, caps, message);
    if bytes.is_empty() {
        return;
    }
    tracing::info!("drover console: terminal notification {message}");
    #[cfg(test)]
    {
        // The fd-1 class, sibling of the OSC52 emitter (see `emit_osc52`):
        // under test the "terminal" is the harness's log — an OSC 9 there
        // is a desktop notification for whoever reads the log, a BEL
        // rings their bell. The bytes land in a sink tests assert on;
        // the production path below stays byte-identical.
        notify_sink()
            .lock()
            .expect("notify sink")
            .extend_from_slice(&bytes);
    }
    #[cfg(not(test))]
    {
        use std::io::Write as _;
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(&bytes);
        let _ = out.flush();
    }
}

/// Test-only receiver for terminal-notification bytes (see
/// [`emit_terminal_notification`]): under `cfg(test)` the emitter feeds
/// this instead of the harness's stdout. Process-wide — pins assert on
/// their own payload, never on the sink's whole content.
#[cfg(test)]
pub(crate) fn notify_sink() -> &'static std::sync::Mutex<Vec<u8>> {
    static SINK: std::sync::Mutex<Vec<u8>> = std::sync::Mutex::new(Vec::new());
    &SINK
}

// Serves the subtree, not this file: render children call `centered` bare
// (Rust privacy is a subtree — an ancestor's bindings are in their scope).
use crate::geometry::{centered, centered_abs};

// The shared widget library (widgets.rs) rides the same subtree law:
// re-exported so the crate's `crate::ui::toast`-style imports stay put.
pub(crate) use widgets::{
    cli_label, cursor_mark, dialog_picker_rows, form_line, shorten, simple_block, state_color,
    styled_copy_line, toast, verbs_line, wrapped_rows,
};

// The hosts-tree model (tree.rs) rides the same law: re-exported, so
// the view/mouse/palette modules keep their paths. build_tree/TreeRow/
// TREE_PANE_CAP live only in tree_tests.rs — they import the tree
// module's own path (crate::ui::tree::…), not this binding.
pub(crate) use tree::{hosts_tree, retarget_tree_idx, tree_key, TreeKind};
// The pins live beside the code they watch (0.12 slice 1): one file per family.
// pub(crate): other families (and screen.rs / src_picker.rs tests) borrow the
// fixtures — bare_ui / ui_with_engine / seed_letter / agent.
#[cfg(test)]
mod board_peek_tests;
#[cfg(test)]
mod chrome_tests;
#[cfg(test)]
mod compose_line_tests;
#[cfg(test)]
mod copy_cursor_paint_tests;
#[cfg(test)]
mod detached_read_tests;
#[cfg(test)]
mod detached_verb_tests;
#[cfg(test)]
mod dialogs_picker_live_tests;
#[cfg(test)]
pub(crate) mod direct_mode_tests;
#[cfg(test)]
mod display_budget_tests;
#[cfg(test)]
mod fleet_announce_tests;
#[cfg(test)]
mod fleet_search_tests;
#[cfg(test)]
mod follow_tests;
#[cfg(test)]
mod freeze_tests;
#[cfg(test)]
mod hits_screen_tests;
#[cfg(test)]
mod hosts_card_tests;
#[cfg(test)]
mod hosts_tree_reaim_tests;
#[cfg(test)]
mod hosts_verb_tests;
#[cfg(test)]
mod id_address_tests;
#[cfg(test)]
pub(crate) mod job_tests;
#[cfg(test)]
mod journal_tests;
#[cfg(test)]
mod jump_back_tests;
#[cfg(test)]
pub(crate) mod key_close_tests;
#[cfg(test)]
mod mail_screen_tests;
#[cfg(test)]
mod modal_window_fact_tests;
#[cfg(test)]
mod navigator_tests;
#[cfg(test)]
mod notify_tests;
#[cfg(test)]
mod pane_announce_tests;
#[cfg(test)]
mod pane_reaim_tests;
#[cfg(test)]
mod paste_tests;
#[cfg(test)]
mod place_tests;
#[cfg(test)]
mod roster_reaim_tests;
#[cfg(test)]
mod row_to_screen_tests;
#[cfg(test)]
mod send_only_resolver_tests;
#[cfg(test)]
mod shorten_column_tests;
#[cfg(test)]
mod src_picker_tests;
#[cfg(test)]
mod stdin_death_tests;
#[cfg(test)]
mod transcript_tests;
#[cfg(test)]
mod tree_cursor_tests;
#[cfg(test)]
mod verb_waits_tests;
#[cfg(test)]
mod watchdog_tests;
#[cfg(test)]
mod wf_detail_tests;
#[cfg(test)]
mod wf_multi_tests;
#[cfg(test)]
mod wf_reaim_tests;
#[cfg(test)]
mod wf_wire_word_tests;
#[cfg(test)]
mod workflow_filter_tests;
