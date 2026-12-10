//! The console — drover as a **wrapper around agents** (the herdr-app lesson):
//! the main area IS the agent's terminal (live pane screen via `pane_read`,
//! typing goes straight into it via `pane_send`), a quiet sidebar for the
//! fleet, and a board for workflows (the compozy lesson: NEEDS YOU is the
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
//!   WAITING / ENDED): y approve, x cancel, a arm, s message, ⏎ details.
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
use ratatui::{
    layout::{Constraint, Layout, Rect},
    style::{Color, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph, Wrap},
};
use std::sync::Arc;
use tokio::sync::mpsc;

use crate::agent_state::{self, AgentState};
use crate::copy_mode::{self, CopyState, Pos};
use crate::keys;
use crate::palette::{self, Cmd};
use crate::text_editor::TextEditor;

// The product spine lives beside the console by domain (0.12 slice 2):
// `impl Ui` continues in the children — Rust privacy is a subtree, so a
// child sees the console's private fields and its methods stay callable
// unchanged from every call site.
mod fleet;
mod jobs;
mod screen_view;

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
            let mut terminal = ratatui::init();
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
            let result = app(&mut terminal, board, store, wake, req, cfg, boot);
            let _ = crossterm::execute!(std::io::stdout(), crossterm::event::DisableBracketedPaste);
            let _ = crossterm::execute!(std::io::stdout(), crossterm::event::DisableMouseCapture);
            ratatui::restore();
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
fn stdin_dead(revents: i16) -> bool {
    revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0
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

// === palette: one meaning per color (herdr/compozy lesson) ==============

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
/// P1.2 agent-state colors (one meaning per color): working green,
/// waiting yellow (loud but not the red NEEDS YOU), idle dim, dead peach.
pub(crate) fn state_color(s: AgentState) -> Color {
    match s {
        AgentState::Working => PAL.green,
        AgentState::Waiting => PAL.yellow,
        AgentState::Idle => PAL.subtext,
        AgentState::Dead => PAL.peach,
    }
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
    fn title(self) -> &'static str {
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
    /// Set the API key of (agent, kind), for a picked provider.
    KeyForm {
        agent: String,
        kind: AgentKind,
        provider: String,
        value: TextEditor,
    },
    /// Set the model as free text (no live list available).
    ModelForm {
        agent: String,
        kind: AgentKind,
        value: TextEditor,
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
    ResumeForm {
        agent: String,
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
    /// Info text (help, errors) — any key closes.
    Info {
        title: String,
        body: String,
        /// First visible body line (j/k/PgUp/PgDn scroll; esc closes).
        scroll: usize,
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
    /// override them. Read-only; any key (including esc) closes.
    Settings {
        /// The effective value + how it was decided (for the modal's right
        /// column) + the file path.
        cfg: drover_core::config::UiConfig,
    },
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
    /// THAT host, or opens it over the form the press came from (carried —
    /// the modal's own editors were emptied by the press).
    HostTasks {
        agent: String,
        form: Option<ArmFormData>,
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
    Scanned { words: String, err: bool },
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

pub(crate) struct Ui {
    pub(crate) board: SharedBoard,
    pub(crate) store: Arc<Store>,
    /// The console's OWN tmux session, when it runs inside one. Panes of
    /// this session are the console's own pty — offering them turns a
    /// compose ⏎ into a mirror loop (text lands back in the console,
    /// wave 31). `None` = not in tmux (or detection failed): filter no-op.
    pub(crate) own_session: Option<String>,
    pub(crate) wake: mpsc::Sender<()>,
    /// Envelope ids the operator JUST withdrew (`x` in the inbox): the row's
    /// ✗ is local truth until the engine's next publish confirms it. The
    /// board is a 5-s-cadence snapshot and the live refresh used to clobber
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
    /// Panes of the selected agent (from `pane_list`).
    pub(crate) panes: Vec<drover_core::remote_agents_shared::PaneInfo>,
    pub(crate) pane_idx: usize,
    /// The pane the cursor points at (its target) — the strip's list is
    /// refreshed by the tick poll, and a pane dying above or a new one
    /// starting above must not slide the cursor onto a neighbor: the
    /// screen and the typing stay with the pane the operator aimed at
    /// (the wave-746 roster lesson, pane edition).
    pub(crate) pane_sel: Option<String>,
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
    /// Tick counter for the screen poll (every ~1 s).
    pub(crate) ticks: u32,

    pub(crate) wf_idx: usize,
    /// The workflow the cursor points at (its id) — rows re-sort on every
    /// publish (state sections move), so the tick re-aims by id, not by
    /// place (the agents' sel_name lesson, board edition).
    pub(crate) wf_sel_id: String,
    /// P2 #6 live filter on the workflows board (`/` to type, Esc to clear).
    pub(crate) wf_filter: crate::wf_filter::WfFilter,
    /// Last seen workflow states — the console turns transitions into
    /// toasts (a workflow that needs you or ends must not go unnoticed).
    pub(crate) seen_wf: std::collections::HashMap<String, String>,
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
    pub(crate) modal: Option<Modal>,
    pub(crate) detail: Option<Detail>,
    /// The full-screen contract's reading window (the transcript family):
    /// vertical scroll, horizontal slice offset, and the renderer's inner
    /// height (the screen_h/tree_h pattern — the keys page by what you SEE).
    /// Reset whenever the contract opens; clamped by the render each frame.
    pub(crate) detail_scroll: usize,
    pub(crate) detail_hx: usize,
    pub(crate) detail_h: u16,
    /// The hosts view' card reading window (the reading family, card
    /// edition): vertical scroll, the renderer's inner height (the
    /// screen_h/tree_h pattern) and the host id the window belongs to —
    /// a cursor move to another host starts the fresh card at the head
    /// (the 862 fresh-open contract). `usize::MAX` = "as far as it goes"
    /// (G); the render clamps it every frame.
    pub(crate) card_scroll: usize,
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
    fn ready(&self) -> bool {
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
    /// Wave 197: apply a freshly loaded `[ui]` config live — notify mode,
    /// scrollback, poll cadence. The file edits apply without a restart.
    pub(crate) fn apply_ui_config(&mut self, cfg: &drover_core::config::UiConfig) {
        self.cfg = cfg.clone();
        self.scrollback = cfg.scrollback;
        self.poll_ticks = (cfg.poll_ms.max(250) / 250).max(1) as u32;
        self.notify_mode = crate::notify::NotifyMode::parse(&cfg.notify).unwrap_or_default();
    }

    /// Fill the open model picker from its job. The picker that started the
    /// job upgrades; anything else (esc'd, swapped, a NEWER picker) drops the
    /// result.
    /// The pane form's CLI probe landed (wave 822): patch the OPEN form's
    /// carried list — identity-guarded on the job id and the agent word, a
    /// closed or re-aimed form is never resurrected (the invisible-modal
    /// class, by construction). A failed probe keeps the shell-only
    /// snapshot and says so once — the form works, shell is always offered.
    fn fill_pane_form_clis(
        &mut self,
        job: u64,
        agent: String,
        clis: Vec<usize>,
        err: Option<String>,
    ) {
        let verdict = {
            let Some(Modal::PaneForm {
                job: j,
                agent: form_agent,
                clis: form_clis,
                ..
            }) = &mut self.modal
            else {
                return;
            };
            if *j != Some(job) || form_agent.as_str() != agent {
                return;
            }
            *j = None; // the probe answered — done, whatever it said
            match err {
                Some(e) => Err(e), // keep the [0] snapshot — the probe said "no news"
                None => {
                    *form_clis = clis;
                    Ok(())
                }
            }
        };
        if let Err(e) = verdict {
            toast(self, format!("clis: {e} — shell offered"), true);
        }
    }

    fn fill_models(
        &mut self,
        job: u64,
        current: Option<String>,
        list: Vec<String>,
        err: Option<String>,
    ) {
        let Some(Modal::ModelPicker(crate::model_picker::ModelPickerState {
            job: j,
            agent,
            kind,
            query,
            typing,
            ..
        })) = self.modal.clone()
        else {
            return;
        };
        if j != Some(job) {
            return;
        }
        if let Some(e) = err {
            // The probe never answered: a silent host. Say it and close —
            // don't fall back to the free-text form for a host that isn't
            // there (it would look like the key "worked").
            self.modal = None;
            toast(self, format!("models: {e}"), true);
            return;
        }
        if list.is_empty() {
            // A host that answered but has no model list (CLI without one):
            // the free-text form, prefilled with the current model.
            self.modal = Some(Modal::ModelForm {
                agent,
                kind,
                value: TextEditor::new(current.as_deref().unwrap_or(""), true),
            });
        } else {
            let cursor = current
                .as_ref()
                .and_then(|c| list.iter().position(|m| m == c))
                .unwrap_or(0);
            // A query pre-typed while the list loaded applies now; the
            // cursor reseats onto a shown model (an applied filter that
            // hides the current model never strands the cursor).
            let shown = crate::model_picker::shown_models(&list, query.as_str());
            let cursor = crate::wf_filter::shown_reseat(&shown, cursor);
            self.modal = Some(Modal::ModelPicker(crate::model_picker::ModelPickerState {
                agent,
                kind,
                job: None,
                models: list,
                current,
                cursor,
                query,
                typing,
                win: 0, // fresh open: the const applies until the first paint
            }));
        }
    }

    /// Fill the open task transcript from its job: the task, a "task not
    /// found" toast, or the wire error — only for the modal that started
    /// it. Wave 798: the job may also be the live refresher's re-fetch on
    /// a HELD snapshot — then "not found"/error must not close the
    /// reading surface: the snapshot stays as the honest last-known state
    /// and the polling stops (the 639/797 rule — a reading surface never
    /// closes itself). Only the initial fill answers hard.
    fn fill_task(
        &mut self,
        job: u64,
        task: std::result::Result<
            Option<drover_core::remote_agents_shared::AutonomousTask>,
            String,
        >,
    ) {
        let Some(Modal::TaskTranscript {
            job: j,
            wf_name,
            agent,
            scroll,
            hx,
            verify,
            wf_id,
            verify_ts,
            receipt,
            task: held,
            restore,
            ..
        }) = self.modal.clone()
        else {
            return;
        };
        if j != Some(job) {
            return;
        }
        match task {
            Ok(Some(t)) => {
                self.modal = Some(Modal::TaskTranscript {
                    wf_name,
                    agent,
                    task: Some(t),
                    scroll,
                    hx,
                    verify,
                    wf_id,
                    verify_ts,
                    receipt,
                    job: None,
                    restore,
                });
            }
            Ok(None) => {
                // A resume modal carries the store's receipt (wave 771):
                // the host forgetting the task is not a dead end — the
                // receipt IS the honest answer, the modal stays. A board
                // transcript closes with the toast, as before — but a
                // REFRESH on a held snapshot keeps the snapshot (wave 798).
                if receipt.is_some() || held.is_some() {
                    self.modal = Some(Modal::TaskTranscript {
                        wf_name,
                        agent,
                        task: held,
                        scroll,
                        hx,
                        verify,
                        wf_id,
                        verify_ts,
                        receipt,
                        job: None,
                        restore,
                    });
                } else {
                    self.modal = None;
                    toast(
                        self,
                        format!("task not found on {agent} (host restarted?)"),
                        true,
                    );
                }
            }
            Err(e) => {
                // The initial fill failing is the honest dead end; a
                // refresh failing (host blinked mid-read) just stops the
                // polling — the held snapshot is what the reader has.
                if held.is_none() {
                    self.modal = None;
                    toast(self, format!("transcript: {e}"), true);
                } else {
                    self.modal = Some(Modal::TaskTranscript {
                        wf_name,
                        agent,
                        task: held,
                        scroll,
                        hx,
                        verify,
                        wf_id,
                        verify_ts,
                        receipt,
                        job: None,
                        restore,
                    });
                }
            }
        }
    }

    /// Wave 798: the open transcript's quiet re-fetch. Called every idle
    /// tick; [`crate::transcript::refresh_due`] gates it to ~2 s and to a
    /// held queued/running snapshot with nothing in flight. Spawns the
    /// same detached bounded `TaskGet` worker as the open (BACKLOG #15) —
    /// the console never waits on the wire.
    fn refresh_transcript(&mut self, ticks: u32) {
        use drover_core::remote_agents_shared::Command;
        let (agent, task_id) = match &self.modal {
            Some(Modal::TaskTranscript {
                task: Some(t),
                agent,
                job,
                receipt,
                ..
            }) => {
                if !crate::transcript::refresh_due(ticks, Some(t), job.is_some(), receipt.is_some())
                {
                    return;
                }
                (agent.clone(), t.id.clone())
            }
            _ => return,
        };
        let job = next_job_id();
        let tx = self.job_tx.clone();
        let req = self.req.clone();
        std::thread::spawn(move || {
            let res = models::task_get_outcome(
                models::run_bounded(
                    &req,
                    &agent,
                    Command::TaskGet {
                        id: task_id.clone(),
                    },
                    drover_core::models::CMD_REPLY_TIMEOUT,
                ),
                &task_id,
            );
            let _ = tx.send(JobDone::Task { job, task: res });
        });
        if let Some(Modal::TaskTranscript { job: j, .. }) = &mut self.modal {
            *j = Some(job);
        }
    }
    /// Select an agent by index: rebinds panes/screen, always back to live.
    pub(crate) fn select_agent(&mut self, idx: usize) {
        // Direct mode is bound to the pane you aimed at: flush what was typed
        // into it, then leave the mode before the target changes.
        self.flush_direct();
        self.direct = false;
        self.agent_idx = idx;
        self.record_sel(idx);
        self.copy = None; // copy mode pins a snapshot; a new pane isn't it
        self.mouse_sel = None; // a drag belongs to the pane it was drawn on
        self.mouse_gest = Default::default();
        self.scroll = 0;
        self.history = 0;
        self.pane_idx = 0;
        self.pane_sel = None; // the pin belonged to the previous host's list
                              // A pending start belongs to the agent it was asked on.
        self.pending_pane = None;
        // A cross-agent jump belongs to the move it announced: a manual
        // switch outranks it (wave 876).
        self.fleet.pending_jump = None;
        self.switch_refresh();
    }

    /// The authoritative switch's refresh, OFF the console thread (wave
    /// 748, the wave-747 tail): the press CLEARS at once — another agent's
    /// panes or screen must never sit under the new header even for the
    /// reply bound (the "alien screen under a new header" class) — and the
    /// fresh pane list lands from the read worker. A send-only host (or an
    /// empty name): the clear IS the whole answer, no job. A host that
    /// stopped answering: the strip/screen stay honestly empty until the
    /// next tick poll — the old code parked the keypress 2×2 s to learn
    /// the same thing.
    pub(crate) fn switch_refresh(&mut self) {
        let id = self.agent_id();
        self.panes.clear();
        self.screen.clear();
        self.strip_host = Some(id.clone());
        if id.is_empty() || self.send_only_check(&id).is_err() {
            return;
        }
        self.read_detached(
            &id,
            drover_core::remote_agents_shared::Command::PaneList,
            ReadKind::List,
        );
    }

    /// Aim the BOARD cursor at a row, recording WHICH workflow it points
    /// at: rows re-sort on every publish (state sections move), so a bare
    /// index slides onto a different workflow while the operator is aiming
    /// — `y` would approve a stranger. Every wf_idx writer goes through
    /// here; the tick re-aims by the recorded id ([Self::retarget_workflow]).
    pub(crate) fn record_wf_sel(&mut self, board: &Board, idx: usize) {
        self.wf_idx = idx;
        self.wf_sel_id = crate::workflows::wf_rows(board, self)
            .get(idx)
            .map(|(w, _)| w.id.clone())
            .unwrap_or_default();
    }

    /// The board re-aim (the tick, right after [`Self::retarget_agent`]):
    /// the cursor follows ITS workflow through a re-sort. The mapping runs
    /// through the SAME rows the cursors speak (wf_rows — the wave-780
    /// currency); a filter that hides the watched row leaves the narrowed
    /// list alone (the identity stays recorded for when the filter
    /// clears); a workflow gone from the board leaves the cursor clamped
    /// in range and unpins. Silent by design — rows shifting is ambient,
    /// not an event.
    pub(crate) fn retarget_workflow(&mut self, board: &Board) {
        if self.wf_sel_id.is_empty() {
            return;
        }
        let rows = crate::workflows::wf_rows(board, self);
        if let Some(i) = rows.iter().position(|(w, _)| w.id == self.wf_sel_id) {
            self.wf_idx = i;
            return;
        }
        if self.wf_filter.is_off() {
            self.wf_sel_id.clear();
            let n = rows.len();
            self.wf_idx = self.wf_idx.min(n.saturating_sub(1));
        }
    }

    /// The VIEW landing's refresh (\[1] re-entered from the lists, same
    /// cursor): if the strip still describes the selected agent, nothing
    /// is stale enough to clear — the frame on display is this agent's
    /// own, real data — so no flash; a fresh list and a fresh screen ride
    /// the read worker and replace it in place. If the strip belongs to
    /// ANOTHER agent (the hosts-view wheel moved the cursor without a
    /// refresh), this IS a switch: clear at press — another agent's panes
    /// must never sit under the new header even for the reply bound.
    pub(crate) fn landing_refresh(&mut self) {
        let id = self.agent_id();
        if id.is_empty() {
            return;
        }
        if self.strip_host.as_deref() != Some(id.as_str()) {
            // Alien strip: the wheel moved the selection under it. Clear,
            // take ownership, and let the list land from the worker.
            self.panes.clear();
            self.screen.clear();
            self.pane_idx = 0;
            self.pane_sel = None; // the pin belonged to the other host's list
            self.strip_host = Some(id.clone());
        }
        if self.send_only_check(&id).is_err() {
            return;
        }
        self.read_detached(
            &id,
            drover_core::remote_agents_shared::Command::PaneList,
            ReadKind::List,
        );
        if let Some(p) = self.pane() {
            let want = if self.scroll > 0 { self.scrollback } else { 0 };
            self.read_detached(
                &id,
                drover_core::remote_agents_shared::Command::PaneRead {
                    target: p.target.clone(),
                    history: want,
                },
                ReadKind::Screen {
                    target: p.target.clone(),
                    history: want,
                },
            );
        }
    }

    /// Aim at an agent WITHOUT the event-driven refresh: the send-only
    /// branch clears the strip itself (no panes will ever come), and the
    /// hosts-view wheel just moves the cursor. The name rides along — the
    /// roster re-aim ([Self::retarget_agent]) is keyed on it, so a roster
    /// change under a cursor-moved selection still lands on the same host.
    pub(crate) fn point_agent(&mut self, idx: usize) {
        self.agent_idx = idx;
        self.record_sel(idx);
    }

    /// Record WHAT the selection points at: the id (the re-aim's address,
    /// [Self::retarget_agent]) and the name (words only — the gone-toast
    /// needs it after the roster lost the host). Every selection writer
    /// goes through here.
    fn record_sel(&mut self, idx: usize) {
        match self.agents().get(idx) {
            Some(a) => {
                self.sel_id = a.id.clone();
                self.sel_name = a.name.clone();
            }
            None => {
                self.sel_id.clear();
                self.sel_name.clear();
            }
        }
    }

    /// Re-aim the tree cursor by ITS row (wave 784, the pane-merge and
    /// tick reshape): the tree's rows rebuild from the roster, the pane
    /// list and the folds — the index follows the identity or keeps its
    /// clamped place ([retarget_tree_idx]).
    pub(crate) fn retarget_tree(&mut self, board: &Board) {
        let rows = hosts_tree(board, self);
        let key = self.tree_sel.clone();
        let (idx, sel) = retarget_tree_idx(&rows, board, self.tree_idx, key.as_deref());
        self.tree_idx = idx;
        self.tree_sel = sel;
    }

    /// Re-aim the agent selection by ITS ID after the roster moved under
    /// it (wave 745 live find; the id is the wave-912 address truth). The
    /// roster is the engine's — sorted in publish, managed hosts first —
    /// so a peer leaving or a host joining shifts rows while `agent_idx`
    /// keeps pointing at the PLACE: the local strip and its screen hung
    /// under the drover header, and ctrl+k built "kill on drover" out of
    /// local's panes (the "alien screen under a new header" class, 729's
    /// sibling). Same agent at a new index: move the index only — the
    /// panes and the screen stay truthful. The match is by ID, not by
    /// name: two hosts may share a name (two consoles grow two companions
    /// named `local`), and a name-match would silently re-aim onto the
    /// FIRST twin — the exact non-address the wire's resolver refuses
    /// (wave 909). The agent gone from the roster: the explicit-switch
    /// semantics ([Self::select_agent] resets panes/screen/copy), plus a
    /// toast naming the departed (the name rides in [Self::sel_name] —
    /// the roster can no longer resolve it) — feedback is never invisible
    /// (wave 134). And even when the agent is where it was, the TREE rows
    /// may have reshaped under the cursor (its panes polled, a sibling
    /// host's subtree recounted) — the tree re-aim runs either way (wave
    /// 784: the early return used to skip it).
    pub(crate) fn retarget_agent(&mut self, board: &Board) {
        let id_at = board.agents.get(self.agent_idx).map(|a| a.id.as_str());
        if id_at == Some(self.sel_id.as_str()) {
            self.retarget_tree(board);
            return;
        }
        if let Some(i) = board.agents.iter().position(|a| a.id == self.sel_id) {
            self.agent_idx = i;
            // The tree cursor is a ROW index and the rows moved with the
            // roster — re-seat it on the same host (the hosts.rs reseat
            // rule: the card and the verbs must name what the cursor is on).
            self.retarget_tree(board);
            return;
        }
        // The watched host is no longer in the roster.
        let gone = std::mem::take(&mut self.sel_name);
        self.sel_id.clear();
        self.select_agent(0);
        if !gone.is_empty() {
            toast(
                self,
                format!("{gone} left the roster — screen reset"),
                false,
            );
        }
    }

    /// Select a pane of the current agent: new screen, back to live.
    pub(crate) fn select_pane(&mut self, idx: usize) {
        self.flush_direct();
        self.direct = false;
        self.pane_idx = idx;
        self.pane_sel = self.panes.get(idx).map(|p| p.target.clone());
        self.copy = None; // copy mode pins a snapshot; a new pane isn't it
        self.mouse_sel = None; // a drag belongs to the pane it was drawn on
        self.mouse_gest = Default::default();
        self.scroll = 0;
        self.history = 0;
        // Another pane's text must not sit under this pane's header even
        // for the reply bound: clear at press, the fresh screen lands from
        // the read worker (wave 748; the old inline read parked the key
        // 2 s on a silent host).
        self.screen.clear();
        let name = self.agent_name();
        if let Some(p) = self.pane() {
            self.read_detached(
                &name,
                drover_core::remote_agents_shared::Command::PaneRead {
                    target: p.target.clone(),
                    history: 0,
                },
                ReadKind::Screen {
                    target: p.target.clone(),
                    history: 0,
                },
            );
        }
    }

    /// Turn workflow state transitions into toasts — a run that needs you or
    /// ends must not go unnoticed because you were in another view.
    fn note_changes(&mut self, b: &Board) {
        let now: std::collections::HashMap<String, String> = b
            .workflows
            .iter()
            .map(|w| (w.id.clone(), w.state.clone()))
            .collect();

        // P1.3: terminal notification (OSC 9 / BEL) on the transition INTO
        // needs_human — once per transition; the pure edge detection lives
        // in core now (one detector, two fronts — the app notifies too).
        let cur_views: Vec<drover_core::needs_you::WfSnapshot> = b
            .workflows
            .iter()
            .map(|w| drover_core::needs_you::WfSnapshot {
                id: &w.id,
                name: &w.name,
                state: &w.state,
            })
            .collect();
        let edges =
            drover_core::needs_you::needs_you_transitions(self.notif_prev.as_ref(), &cur_views);
        for n in &edges {
            // The pulse speaks the toast's sentence (the 978 share: one
            // builder, every mouth — the pointer rides the longest-lived
            // channel too; the 975 law the needs-you bell now keeps).
            emit_terminal_notification(
                self.notify_mode,
                self.term_caps,
                &format!(
                    "drover: {}",
                    drover_core::needs_you::needs_you_words(&n.name)
                ),
            );
        }
        self.notif_prev = Some(now.clone());

        if self.seen_wf.is_empty() {
            // First snapshot: seed. History is not news.
            self.seen_wf = now;
            return;
        }
        let mut events: Vec<(String, bool)> = Vec::new();
        for w in &b.workflows {
            let Some(prev) = self.seen_wf.get(&w.id) else {
                // New to us. Usually that is just an arm (no news), but a
                // workflow that is ALREADY parked on a human between two
                // snapshots is news — say it.
                if w.is_needs_human() {
                    events.push((drover_core::needs_you::needs_you_words(&w.name), true));
                }
                continue;
            };
            if *prev == w.state {
                continue;
            }
            // The operator's OWN cancel catching up (the 962 quiet set, the
            // envelope's 961 rule): the verdict spoke at the press
            // (`cancelled {name}`), the board's `ended:cancelled` is that
            // verdict arriving, not news — no RED re-announcement. The map
            // follows below regardless, so later frames are quiet by
            // equality; a cancel the console only watched (a CLI twin's
            // store write) is not in the set and stays loud.
            if w.state == "ended:cancelled" && self.locally_cancelled_wf.contains(&w.id) {
                continue;
            }
            if w.is_needs_human() {
                events.push((drover_core::needs_you::needs_you_words(&w.name), true));
            } else if let Some(state) = w.state_of() {
                match state {
                    WfState::Ended { ending } => {
                        // The toast's colour follows the core's own
                        // verdict: `no-op` is a calm end (`is_success`),
                        // not a failure wearing red (the 153/154 display
                        // honesty).
                        let ok = ending.is_success();
                        // The signpost rides the words ONLY where a hand
                        // exists (the needs-you toast's grammar): a break
                        // says "[2] then R to re-arm" — the bell and the
                        // desktop notification carry the verb too, so the
                        // words survive the toast's 5 s life. Done/no-op/
                        // cancelled have no hand → no arrow (one meaning
                        // per signal: the signpost names a hand).
                        let words = if ending.is_break() {
                            format!(
                                "{} ended: {} — [2] then R to re-arm",
                                w.name,
                                ending.as_str()
                            )
                        } else {
                            format!("{} ended: {}", w.name, ending.as_str())
                        };
                        events.push((words.clone(), !ok));
                        // The break rings the bell (the 973 family's
                        // fourth carrier): failed/exhausted/blocked/
                        // stalled mean the loop broke while the operator
                        // was elsewhere — the toast fades, the pulse
                        // reaches them in the other window, and the hand
                        // (R re-arm) exists. Forward progress (done) and
                        // verdicts a human already spoke (cancelled)
                        // stay in-band — one meaning per signal: the
                        // pulse says "the hand is required". The seed
                        // above never reaches this arm (history is not
                        // news), so this is once per transition.
                        if ending.is_break() {
                            emit_terminal_notification(
                                self.notify_mode,
                                self.term_caps,
                                &format!("drover: {words}"),
                            );
                        }
                    }
                    WfState::Verifying => {
                        events.push((format!("{} fired → verifying", w.name), false));
                    }
                    _ => {}
                }
            }
        }
        // Spend the quieted ids the board has CONFIRMED (or whose row is
        // gone) — after the loop consumed the transition, so the caught-up
        // frame is quieted BY THE SET first. A stale frame (the row still
        // `fired`/`running` between the press and the tick) must NOT spend:
        // the set, not the map, is what survives the staleness window (the
        // 961 lesson). After the spend, a re-ending (the engine's own
        // newest-wins race: `ended:cancelled` → `ended:done`) speaks again
        // — the audit lives past the set.
        self.locally_cancelled_wf.retain(|id| {
            b.workflows
                .iter()
                .any(|w| &w.id == id && w.state != "ended:cancelled")
        });
        for (text, err) in events {
            toast(self, text, err);
        }
        self.seen_wf = now;
    }

    /// The mail lifecycle (queued → delivered → replied | failed) toasts
    /// once per transition — the FAILED one is loud (audit: envelope
    /// failures were silent; the operator's message could vanish unheard)
    /// — EXCEPT the transitions the operator caused themselves: a
    /// withdrawn letter's `failed` is the withdraw catching up, its
    /// verdict already spoke at the press (the 961 ghost).
    fn note_envelopes(&mut self, b: &Board) {
        let first_snapshot = !self.mail_boot_seeded;
        let (events, seen) = crate::notify::envelope_transitions(
            &self.seen_env,
            &b.envelopes,
            // The quiet set: transitions the operator's own withdraw
            // caused (the 961 wiring pin guards this pass-through —
            // dropping it resurrects the ghost FAILED toast).
            &self.locally_failed_mail,
            first_snapshot,
        );
        self.mail_boot_seeded = true;
        self.seen_env = seen;
        for (text, err) in events {
            // The mail's LOUD transition is out-of-band news too: a FAILED
            // letter means the loop broke while the operator was elsewhere
            // (the answer they waited for is dead) and needs the hand —
            // R resend (wave 972) is its verb. Same family as NEEDS YOU
            // and the pane's death pulse; delivered/replied stay in-band
            // toasts (forward progress — one meaning per signal: the
            // out-of-band pulse says "the hand is required"). The quiet
            // set filters BEFORE this arm: the operator's own withdraw
            // never rings the bell (the 961 ghost rides the same event
            // list, so no event = no toast AND no pulse).
            if err {
                emit_terminal_notification(
                    self.notify_mode,
                    self.term_caps,
                    &format!("drover: {text}"),
                );
            }
            toast(self, text, err);
        }
    }

    /// Refresh the pane list for the selected agent. EVENT-driven (boot):
    /// a failed probe CLEARS the list — the caller just did something
    /// authoritative, stale panes must not survive it. The ONLY inline
    /// caller left is the boot's first paint (pre-loop, no keypress);
    /// every switch/landing/poll since wave 748 rides the read worker
    /// ([`Self::switch_refresh`] / [`Self::landing_refresh`] /
    /// [`Self::poll_panes`]).
    pub(crate) fn refresh_panes(&mut self) {
        let id = self.agent_id();
        if id.is_empty() {
            self.panes.clear();
            self.pane_idx = 0;
            self.pane_sel = None;
            self.screen.clear();
            return;
        }
        match self.cmd_bg(&id, drover_core::remote_agents_shared::Command::PaneList) {
            Ok(drover_core::remote_agents_shared::CommandResult::PaneList { panes }) => {
                self.apply_pane_list(panes);
                self.strip_host = Some(id.clone());
            }
            _ => {
                self.panes.clear();
            }
        }
        self.prune_pane_activity(&id);
    }

    /// The TICK's pane-list poll (BACKLOG #20, found live in 724): the
    /// strip's LIST must age with reality, not only on events — a pane
    /// killed outside (`tmux kill-window`, a dead host) used to hang with
    /// `✓` until an agent switch, and a pane started by someone else never
    /// appeared. Since wave 748 the probe ENQUEUES (the read worker parks
    /// on the reply bound off the console thread). The difference from the
    /// switch's authoritative fill: a failed probe KEEPS the list — one
    /// silent poll is no news, not "no panes" (the strip must not flash
    /// empty on a flaky host).
    pub(crate) fn poll_panes(&mut self) {
        let id = self.agent_id();
        if id.is_empty() {
            return;
        }
        self.read_detached(
            &id,
            drover_core::remote_agents_shared::Command::PaneList,
            ReadKind::List,
        );
    }

    /// Merge a fresh PaneList: the selection follows ITS pane (the
    /// wave-746 roster lesson, pane edition — a pane dying above or a new
    /// one starting above must not slide the cursor onto a neighbor: the
    /// screen and the typing stay with the aimed pane); a pane gone from
    /// the host unpins and the cursor clamps in range. Then a pending
    /// start gets its verdict (wave 783: the list is the judge — a fresh
    /// name aims, a name that was already there corrects the success
    /// toast, a name that never shows up speaks after two silent checks),
    /// and the console's own pty is filtered (the wave-31 mirror loop).
    fn apply_pane_list(&mut self, panes: Vec<drover_core::remote_agents_shared::PaneInfo>) {
        self.panes = filter_own_panes(panes, self.own_session.as_deref());
        match self.pane_sel.clone() {
            Some(t) => match self.panes.iter().position(|p| p.target == t) {
                Some(i) => self.pane_idx = i,
                None => {
                    self.pane_sel = None;
                    self.pane_idx = self.pane_idx.min(self.panes.len().saturating_sub(1));
                }
            },
            None => self.pane_idx = self.pane_idx.min(self.panes.len().saturating_sub(1)),
        }
        // The verdict consumes the ask only on the pane's OWN host's list
        // (strip_host names the list self.panes holds). A pending for
        // another host rides until THAT host's list arrives (the 895 rule:
        // the aimed host's lists must not say "never" about a pane that
        // lives elsewhere).
        let pending_here = self
            .pending_pane
            .as_ref()
            .is_some_and(|p| Some(p.agent.as_str()) == self.strip_host.as_deref());
        if pending_here {
            let panes = self.panes.clone();
            self.resolve_pending_start(&panes, true);
        }
        // The merge reshaped the tree's pane rows (the focused host's
        // subtree) — the tree cursor follows ITS row, not its place
        // (wave 784; the tick alone left a whole poll-cadence window where
        // the card named a neighbor).
        let board = self.board.blocking_read().clone();
        self.retarget_tree(&board);
    }

    /// The pending-start verdict against a pane list. `aim` = the strip
    /// holds THIS host's list and the cursor may drop on the appeared
    /// pane; from a foreign list (the pane's own host answered while the
    /// operator aims elsewhere) appearing consumes the ask silently —
    /// the acceptance toast already spoke, the strip shows the aimed
    /// agent's panes by design.
    fn resolve_pending_start(
        &mut self,
        panes: &[drover_core::remote_agents_shared::PaneInfo],
        aim: bool,
    ) {
        let Some(pending) = self.pending_pane.take() else {
            return;
        };
        match pending_verdict(pending, panes) {
            PendingVerdict::AimedNew(i) => {
                if aim {
                    self.aim_pending_pane(i);
                }
            }
            PendingVerdict::AimedExisting(i) => {
                // The host answered Ok but listed nothing new: the
                // acceptance toast spoke too early — correct it.
                let window = panes.get(i).map(|p| p.window.clone()).unwrap_or_default();
                let word = if aim {
                    format!("pane '{window}' was already listed — no new window; aimed at it")
                } else {
                    format!("pane '{window}' was already listed — no new window")
                };
                toast(self, word, true);
                if aim {
                    self.aim_pending_pane(i);
                }
            }
            PendingVerdict::Still(p) => self.pending_pane = Some(p),
            PendingVerdict::Never(name) => {
                toast(
                    self,
                    format!(
                        "pane '{name}' never appeared ({PENDING_PANE_POLLS} pane lists) — the host may have refused the name"
                    ),
                    true,
                );
            }
        }
    }

    /// The verdict's aim: the resolved pane takes the cursor and the pin
    /// (ordinary merges keep the re-aim's verdict above, including the
    /// honest unpin).
    fn aim_pending_pane(&mut self, i: usize) {
        self.pane_idx = i;
        self.pane_sel = self.panes.get(i).map(|p| p.target.clone());
    }

    /// Forget activity for panes that vanished; dead panes say so (P1.2).
    /// The argument is the host's ID (the activity map's key, wave 912).
    fn prune_pane_activity(&mut self, name: &str) {
        let prefix = format!("{name}\u{0}");
        let live: std::collections::HashSet<&str> =
            self.panes.iter().map(|p| p.target.as_str()).collect();
        // A target that LEFT the list while we still held its state is a
        // VANISHED pane — the common real death (`kill-window`/`exit`
        // destroy the window outright, so tmux never reports dead=true;
        // found live: the kill announced nothing). The vanish speaks
        // through the same announcer as every other death; a pane whose
        // state was already Dead speaks once, here or in the peek — never
        // twice.
        let vanished: Vec<(String, AgentState)> = self
            .pane_activity
            .iter()
            .filter(|(k, _)| k.starts_with(&prefix) && !live.contains(&k[prefix.len()..]))
            .map(|(k, v)| (k[prefix.len()..].to_string(), v.state))
            .collect();
        self.pane_activity
            .retain(|k, _| !k.starts_with(&prefix) || live.contains(&k[prefix.len()..]));
        for (target, prev) in vanished {
            self.announce_pane_state(name, &target, Some(prev), AgentState::Dead);
        }
        let dead_targets: Vec<String> = self
            .panes
            .iter()
            .filter(|p| p.dead)
            .map(|p| p.target.clone())
            .collect();
        for target in dead_targets {
            let key = pane_key(name, &target);
            let prev = self.pane_activity.get(&key).map(|a| a.state);
            self.pane_activity.insert(
                key,
                PaneActivity {
                    state: AgentState::Dead,
                    last_text: String::new(),
                },
            );
            // The list can be the first to know the pane is gone —
            // the death announces through the SAME announcer as the
            // peek's (wave 789); a repeat pin (prev already Dead) is
            // silence by policy.
            self.announce_pane_state(name, &target, prev, AgentState::Dead);
        }
        // An agent with no panes must not keep showing the previous agent's
        // screen (found live: the title said `local` over `kkk`'s output).
        if self.panes.is_empty() {
            self.screen.clear();
            self.scroll = 0;
            self.history = 0;
            self.direct = false;
            self.direct_buf.clear();
        }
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

fn app(
    terminal: &mut ratatui::DefaultTerminal,
    board: SharedBoard,
    store: Arc<Store>,
    wake: mpsc::Sender<()>,
    req: mpsc::Sender<UiRequest>,
    cfg: drover_core::config::UiConfig,
    boot: ConsoleBoot,
) -> Result<()> {
    let notify_mode = crate::notify::NotifyMode::parse(&cfg.notify).unwrap_or_default();
    // Wave 197: the last seen mtime of config.toml — a change reloads the
    // [ui] values live (the file stays the source; the flags still win).
    let mut last_cfg_mtime: Option<std::time::SystemTime> = None;
    // Wave 199: the broken declared files already toasted (the live
    // re-scan's dedup — a known broken file must not re-toast every scan).
    let mut reported_broken: std::collections::HashSet<String> = std::collections::HashSet::new();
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
        strip_host: None,
        view: View::Screen,
        agent_idx: 0,
        sel_id: String::new(),
        sel_name: String::new(),
        panes: Vec::new(),
        pane_idx: 0,
        pane_sel: None,
        pending_pane: None,
        fleet_search: None,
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
        ticks: 0,
        wf_idx: 0,
        wf_sel_id: String::new(),
        wf_filter: crate::wf_filter::WfFilter::default(),
        seen_wf: std::collections::HashMap::new(),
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
        copy: None,
        copy_search: None,
        copy_last: None,
        copy_hit: None,
        mouse_sel: None,
        mouse_gest: Default::default(),
        modal: None,
        detail: None,
        detail_scroll: 0,
        detail_hx: 0,
        detail_h: 0,
        card_scroll: 0,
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
    // First paint: prime the pane list for the top agent — and record its
    // name, so the first tick's roster re-aim sees the selection already
    // in sync (no double refresh).
    ui.record_sel(0);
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
                tracing::info!(
                    "drover: config.toml reloaded live — notify {}, scrollback {}, poll {} ms",
                    fresh.notify,
                    fresh.scrollback,
                    fresh.poll_ms
                );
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
                            format!("workflows.d: {armed} declared workflow(s) armed"),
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
        // are in — the compozy lesson: NEEDS YOU is the one loud thing.
        ui.note_changes(&snapshot);
        // The mail lifecycle toasts too — a FAILED delivery is loud
        // (audit: the operator's message could vanish unheard).
        ui.note_envelopes(&snapshot);
        terminal.draw(|f| render(f, &snapshot, &mut ui))?;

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
                        handle_key(&mut ui, &snapshot, key)?;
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
    let code = key.code;
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);

    // The keyboard takes the screen back: a mouse drag is transient
    // feedback, not a mode — typing must never find a stale highlight
    // pretending otherwise (the palette's re-routes pass through here too:
    // a deliberate action clears the gesture either way).
    ui.mouse_sel = None;
    ui.mouse_gest = Default::default();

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
    // A modal swallows the rest.
    if let Some(modal) = ui.modal.clone() {
        tracing::trace!(target: "keys", "swallow: modal");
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
        KeyCode::F(1) => {
            ui.modal = Some(Modal::Info {
                title: " help ".into(),
                body: crate::help::HELP.into(),
                scroll: 0,
            });
            return Ok(());
        }
        // P2 #9: F3 — the orchestrator event journal: the peer/engine tail
        // the board collected but nothing showed until now. Works from any
        // view; read-only, type to filter, esc closes.
        KeyCode::F(3) => {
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
            return Ok(());
        }
        // P3 #11: F4 — the UI settings modal: the resolved `[ui]` values
        // (config.toml + CLI overrides). Read-only; esc closes, and the
        // Esc handler never recreates it (guard: key_close_tests).
        KeyCode::F(4) => {
            ui.modal = Some(Modal::Settings {
                cfg: ui.cfg.clone(),
            });
            return Ok(());
        }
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
            return Ok(());
        }
        KeyCode::Char('r') if ui.view != View::Screen && !ui.wf_filter.typing => {
            let _ = ui.wake.try_send(());
            return Ok(());
        }
        // P2 #5 command palette (ctrl+k) — management views only. In the
        // Screen view ctrl+k stays "kill pane", and the palette is for the
        // list views. Type to filter, ⏎ runs the highlighted command.
        KeyCode::Char('k') if ctrl && ui.view != View::Screen && !ui.direct => {
            let is_workflows = ui.view == View::Workflows;
            ui.modal = Some(Modal::Palette {
                items: palette::cmds_for(is_workflows),
                query: crate::text_editor::TextEditor::default(),
                cursor: 0,
            });
            return Ok(());
        }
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
        KeyCode::Char('1' | '2' | '3') if ui.view != View::Screen && !ui.wf_filter.typing => {
            ui.view = match code {
                KeyCode::Char('1') => View::Screen,
                KeyCode::Char('2') => View::Workflows,
                _ => View::Hosts,
            };
            if ui.view == View::Screen {
                ui.landing_refresh();
            }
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
        // copy mode and ctrl+t/p/k verbs stay theirs in BOTH regimes.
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
                cli_idx: 0,
                clis: vec![0],
                job: Some(job),
            });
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
        toast(ui, format!("transcript: {e}"), true);
        return;
    }
    // The verify journal rides at open time (store read, no wire): the
    // WHY behind the verdict, below the task's own output. The core door
    // is the one detector both fronts share.
    let verify = drover_core::tasks::verify_journal(&ui.store, &wf.id);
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
        verify,
        wf_id: Some(wf.id.clone()),
        verify_ts: wf.state_changed_at,
        receipt: None,
        job: Some(job),
        restore,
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
        toast(ui, format!("transcript: {e}"), true);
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
        verify: Vec::new(),
        wf_id: None,
        verify_ts: 0,
        receipt,
        job: Some(job),
        restore,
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
    let hosts = crate::src_picker::src_hosts(&ui.agents());
    if hosts.is_empty() {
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
    }
    // hosts is non-empty here (the empty roster refused above) and
    // host_idx is in bounds (found, or 0) — the old `unwrap_or_else`
    // with a dst fallback was unreachable dead code (it read as if a
    // typed unknown dst could become the start host; it never could —
    // the 864 live drive chased it and came back empty-handed).
    let host_idx = hosts.iter().position(|h| h == dst).unwrap_or(0);
    let start = hosts[host_idx].clone();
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
    let host = start.clone();
    spawn_wire_job(ui, start.as_str(), Command::TaskList, move |outcome| {
        JobDone::HostTasks {
            agent: host,
            form: Some(form),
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
// The compozy session-list lesson: things that belong to a host nest UNDER it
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

/// Cap of pane children shown under one open CLI before a synthetic "… N more"
/// row; ⏎ on it reveals the rest (P2 #8).
const TREE_PANE_CAP: usize = 8;

/// One row of the hosts tree.
#[derive(Debug, Clone)]
pub(crate) struct TreeRow {
    pub(crate) kind: TreeKind,
    pub(crate) agent_idx: usize,
    /// Host name / CLI label / pane title.
    pub(crate) label: String,
    /// The CLI this row is (or, for a pane, the CLI it runs under).
    pub(crate) cli: Option<AgentKind>,
    pub(crate) pane_idx: Option<usize>,
    /// "▾ " (open), "▸ " (has children, closed) or "  " (leaf).
    pub(crate) caret: &'static str,
    /// Indent + rail prefix, already sized for the depth ("  ├─ ").
    pub(crate) prefix: String,
    /// Counts shown dim on the right of the label (panes · dialogs).
    pub(crate) detail: String,
    /// Set on the synthetic "… N more" row: the expanded-key that, when added
    /// to `Ui::expanded`, reveals all of the CLI's panes at once (P2 #8).
    pub(crate) more_key: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TreeKind {
    Host,
    Cli,
    Pane,
    /// Row that marks hidden pane children of an open CLI ("… N more").
    More,
}

/// Expand/collapse key for a row (hosts by id, CLIs by host+label).
pub(crate) fn tree_key(row: &TreeRow, board: &Board) -> String {
    let id = board
        .agents
        .get(row.agent_idx)
        .map(|a| a.id.clone())
        .unwrap_or_default();
    match row.kind {
        TreeKind::Host => format!("host:{id}"),
        TreeKind::Cli => format!("cli:{id}:{}", row.label),
        TreeKind::Pane => format!("pane:{id}:{}", row.label),
        TreeKind::More => row.more_key.clone().unwrap_or_default(),
    }
}

/// The tree cursor follows ITS row (the 745/781/782 lesson, tree edition,
/// wave 784): the rows rebuild on every publish and every pane poll, and a
/// bare `tree_idx` points at a PLACE — a pane dying above or a host joining
/// slides the cursor onto a neighbor, and the card and the verbs speak a
/// row nobody aimed at. The re-aim finds the aimed row's key. A row that is
/// GONE (killed outside, pruned, its host left) keeps the cursor's PLACE,
/// clamped — the eye keeps its row — and the place's key becomes the new
/// aim (the last word is the operator's). No aim yet (boot): the cursor
/// stays clamped where it is.
pub(crate) fn retarget_tree_idx(
    rows: &[TreeRow],
    board: &Board,
    idx: usize,
    key: Option<&str>,
) -> (usize, Option<String>) {
    let clamp = |i: usize| i.min(rows.len().saturating_sub(1));
    let Some(key) = key else {
        return (clamp(idx), None);
    };
    if let Some(i) = rows.iter().position(|r| tree_key(r, board) == key) {
        return (i, Some(key.to_string()));
    }
    let i = clamp(idx);
    (i, rows.get(i).map(|r| tree_key(r, board)))
}

/// The `expanded` key that reveals the full pane list of an open CLI
/// (P2 #8). Distinct from the CLI's own open/close key.
fn show_all_key(agent_id: &str, cli_label: &str) -> String {
    format!("more:{agent_id}:{cli_label}")
}

/// The hosts tree for the console (thin wrapper: the UI's selection state).
pub(crate) fn hosts_tree(board: &Board, ui: &Ui) -> Vec<TreeRow> {
    build_tree(board, ui.agent_idx, &ui.panes, &ui.expanded)
}

/// Build the visible tree rows (only what is expanded). Pure — the console
/// passes its selection state in, tests pass their own.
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

pub(crate) fn build_tree(
    board: &Board,
    agent_idx: usize,
    panes_all: &[drover_core::remote_agents_shared::PaneInfo],
    expanded: &std::collections::HashSet<String>,
) -> Vec<TreeRow> {
    let mut out: Vec<TreeRow> = Vec::new();
    for (ai, a) in board.agents.iter().enumerate() {
        let kinds: Vec<AgentKind> = board
            .detected
            .get(&a.id)
            .map(|d| d.iter().map(|x| x.kind).collect())
            .unwrap_or_default();
        let dialogs = board.sessions.get(&a.id).map_or(0, |h| h.list.len());
        // Panes are fetched for the SELECTED host only (one wire call, not one
        // per host) — that is the host you clicked.
        let mine: Vec<(usize, &drover_core::remote_agents_shared::PaneInfo)> = if ai == agent_idx {
            panes_all.iter().enumerate().collect()
        } else {
            Vec::new()
        };

        // The CLI nodes: every detected CLI, plus a "shell" node when bash-ish
        // panes exist that no CLI owns.
        struct CliNode {
            label: String,
            kind: Option<AgentKind>,
            panes: Vec<usize>,
        }
        let mut nodes: Vec<CliNode> = kinds
            .iter()
            .map(|k| CliNode {
                label: k.as_str().to_string(),
                kind: Some(*k),
                panes: mine
                    .iter()
                    .filter(|(_, p)| p.command == k.as_str())
                    .map(|(i, _)| *i)
                    .collect(),
            })
            .collect();
        let shell_panes: Vec<usize> = mine
            .iter()
            .filter(|(_, p)| {
                let c = p.command.as_str();
                !kinds.iter().any(|k| k.as_str() == c)
                    && (c.contains("bash") || c.contains("sh") || c.is_empty())
            })
            .map(|(i, _)| *i)
            .collect();
        if !shell_panes.is_empty() {
            nodes.push(CliNode {
                label: "shell".into(),
                kind: None,
                panes: shell_panes,
            });
        }
        let has_children = !nodes.is_empty();
        let host_key = format!("host:{}", a.id);
        let host_open = expanded.contains(&host_key);
        out.push(TreeRow {
            kind: TreeKind::Host,
            agent_idx: ai,
            // The row's word carries the id8 when the name is ambiguous
            // (wave 914): twins are tellable apart on the tree, a unique
            // name stays clean.
            label: crate::screen::row_name(&a.name, &a.id, &board.agents),
            cli: None,
            pane_idx: None,
            caret: if has_children {
                if host_open {
                    "▾ "
                } else {
                    "▸ "
                }
            } else {
                "  "
            },
            prefix: String::new(),
            detail: if !a.accepts_commands {
                "send-only".to_string()
            } else if kinds.is_empty() {
                String::new()
            } else {
                format!("{} cli · {dialogs} dialogs", kinds.len())
            },
            more_key: None,
        });
        if !host_open {
            continue;
        }
        let n_nodes = nodes.len();
        for (ni, node) in nodes.iter().enumerate() {
            let node_last = ni + 1 == n_nodes;
            let cli_key = format!("cli:{}:{}", a.id, node.label);
            let cli_open = expanded.contains(&cli_key);
            let (caret, detail) = if node.panes.is_empty() {
                ("  ", format!("{dialogs} dialogs"))
            } else if cli_open {
                ("▾ ", format!("{} panes", node.panes.len()))
            } else {
                ("▸ ", format!("{} panes", node.panes.len()))
            };
            out.push(TreeRow {
                kind: TreeKind::Cli,
                agent_idx: ai,
                label: node.label.clone(),
                cli: node.kind,
                pane_idx: None,
                caret,
                prefix: (if node_last { "  └─ " } else { "  ├─ " }).to_string(),
                detail,
                more_key: None,
            });
            if cli_open {
                let n_panes = node.panes.len();
                // P2 #8: cap the panes under one CLI; the overhang becomes a
                // synthetic "… N more" row that ⏎ expands into the rest.
                let show_all = expanded.contains(&show_all_key(&a.id, &node.label));
                let cap = if show_all || n_panes <= TREE_PANE_CAP {
                    n_panes
                } else {
                    TREE_PANE_CAP
                };
                let trunc = cap < n_panes;
                for (pi, idx) in node.panes.iter().take(cap).enumerate() {
                    let pane = &panes_all[*idx];
                    let pane_last = !trunc && pi + 1 == cap;
                    let rail = if node_last { "     " } else { "  │  " };
                    out.push(TreeRow {
                        kind: TreeKind::Pane,
                        agent_idx: ai,
                        label: format!(
                            "{}:{}",
                            pane.window,
                            if pane.dead { "dead" } else { &pane.command }
                        ),
                        cli: node.kind,
                        pane_idx: Some(*idx),
                        caret: " ",
                        prefix: format!("{rail}{} ", if pane_last { "└─ " } else { "├─ " }),
                        detail: String::new(),
                        more_key: None,
                    });
                }
                if trunc {
                    let rail = if node_last { "     " } else { "  │  " };
                    out.push(TreeRow {
                        kind: TreeKind::More,
                        agent_idx: ai,
                        label: format!("… {} more", n_panes - cap),
                        cli: node.kind,
                        pane_idx: None,
                        caret: " ",
                        prefix: format!("{rail}└─ "),
                        detail: "⏎ show all".into(),
                        more_key: Some(show_all_key(&a.id, &node.label)),
                    });
                }
            }
        }
    }
    out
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
                        Ok(Ok(())) => (format!("re-scanned {name}"), false),
                        Ok(Err(e)) => (e, true),
                        Err(_) => (
                            format!("scan of {name} still running — board updates when it lands"),
                            false,
                        ),
                    };
                    let _ = job_tx.send(JobDone::Scanned { words, err });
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
            Ok(st) => (st.model, None),
            Err(e) => (None, Some(e.to_string())),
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

fn modal_key(ui: &mut Ui, board: &Board, modal: Modal, key: &KeyEvent) -> Result<()> {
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
        } => crate::inbox::modal_key(ui, mail, cursor, query, typing, key),
        Modal::Palette {
            items,
            query,
            cursor,
        } => crate::palette::palette_key(ui, board, items, query, cursor, key),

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
            provider,
            id,
            title,
            prompt,
        } => crate::forms::resume_form_key(ui, agent, provider, id, title, prompt, key),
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
                    if let Err(e) = ui.send_only_check(&r.agent) {
                        toast(ui, format!("transcript: {e}"), true);
                        return Ok(());
                    }
                    let (session_id, seq) = (r.hit.session_id.clone(), r.hit.seq);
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
                    if let Err(e) = ui.send_only_check(&agent) {
                        toast(ui, format!("transcript: {e}"), true);
                        return Ok(());
                    }
                    let (session_id, seq) = (h.session_id.clone(), h.seq);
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
            verify,
            wf_id,
            verify_ts,
            receipt,
            job,
            restore,
        } => crate::transcript::transcript_key(
            ui, wf_name, agent, task, scroll, hx, verify, wf_id, verify_ts, receipt, job, restore,
            key,
        ),

        Modal::Info {
            title,
            body,
            scroll,
        } => crate::help::info_key(
            &mut ui.modal,
            title,
            body,
            scroll,
            key,
            usize::from(ui.modal_h),
        ),
        Modal::Settings { .. } => crate::settings::settings_key(ui),
        Modal::PaneForm {
            field,
            agent,
            name,
            cli_idx,
            clis,
            job,
        } => crate::forms::pane_form_key(ui, field, agent, name, cli_idx, clis, job, key),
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
        Modal::ModelForm { agent, kind, value } => {
            crate::forms::model_form_key(ui, agent, kind, value, key)
        }
        Modal::KeyForm {
            agent,
            kind,
            provider,
            value,
        } => crate::forms::key_form_key(ui, agent, kind, provider, value, key),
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

pub(crate) fn toast(ui: &mut Ui, text: String, err: bool) {
    tracing::info!("drover console: {text}");
    ui.toasts.push(Toast {
        text,
        added: std::time::Instant::now(),
        err,
    });
    ui.toasts.truncate(4);
}

// === workflows board rows =================================================

/// (workflow, group label) in board order: NEEDS YOU first, then running/
/// waiting, then ended (compozy's board as a flat grouped list).
pub(crate) fn board_rows(board: &Board) -> Vec<(Workflow, &'static str)> {
    let label = |s: &str| match WfState::parse(s) {
        Some(WfState::NeedsHuman { .. }) => "NEEDS YOU",
        Some(WfState::Fired) => "running",
        Some(WfState::Verifying) => "verifying",
        Some(WfState::Armed | WfState::Approved) => "waiting",
        Some(WfState::Ended { .. }) => "ended",
        None => "?",
    };
    let mut out: Vec<(Workflow, &'static str)> = board
        .workflows
        .iter()
        .map(|w| (w.clone(), label(&w.state)))
        .collect();
    let rank = |l: &str| match l {
        "NEEDS YOU" => 0,
        "verifying" | "running" => 1,
        "waiting" => 2,
        _ => 3,
    };
    out.sort_by_key(|(_, l)| rank(l));
    out
}

// === rendering ===========================================================

/// The bottom footer's (keys, exit), sized to the width it paints on —
/// the wave-647 tier lesson (the copy footer) reaching the bottom footers.
/// Wave 648 (live find at the stand's real ~92×42): the FULL lists clipped
/// their tails and the exit contracts (`ctrl+q quit` on the screen,
/// `esc screen` on the board and fleet) were invisible. Every tier ends
/// with its view's way out; tiers drop verbs (the middle filler glosses
/// go first), never the exit. The full keys live in HELP (F1).
///
/// `detail` = the full-screen contract holds the keyboard (wave 946, live
/// find at 60×16): the footer paints under the detail at EVERY width, and
/// while the contract swallows esc the view's `esc screen` was the only
/// exit word on screen — a lie (esc returns to the board), and the
/// contract's own `esc back` rode the title tail, which the 741 priority
/// lets clip. The 941 lesson (a surface's exit words must survive its own
/// fold) spoken where the detail has none: the footer becomes the
/// contract's footer for the moment — its real verbs, exit `esc back`.
fn footer_keys(
    view: View,
    direct: bool,
    budget: usize,
    detail: bool,
    typing: bool,
) -> (&'static str, &'static str) {
    const SEP: usize = 3; // the "   " between keys and exit
                          // The board's filter OWNS the keyboard while it is being typed (the
                          // 794 freeze): every board verb the idle footer promises — j/k (they
                          // TYPE), n/y/x/a/R/s/⏎/t/J — is frozen until ⏎ (keep) or Esc (clear).
                          // The footer becomes the FILTER's footer for the moment (the 946
                          // precedent: a surface's words speak its momentary owner), with its
                          // own exit — Esc here clears, it does not leave the view.
    if typing && view == View::Workflows {
        const TYPED: &str = "letters type · ↑↓ move · PgUp/PgDn page · ⏎ keep";
        const TYPED_MIN: &str = "letters type · ⏎ keep";
        let exit = "esc clear";
        let fits = |s: &str| s.chars().count() + SEP + exit.chars().count() <= budget;
        if fits(TYPED) {
            (TYPED, exit)
        } else {
            (TYPED_MIN, exit)
        }
    } else {
        let (full, compact, min, exit): (&str, &str, &str, &str) = match (view, direct) {
            (View::Screen, true) => (
                "DIRECT · ctrl+t compose   type + ⏎ → send into the pane   PgUp/PgDn scroll · ctrl+p start · ctrl+k kill",
                "DIRECT · ctrl+t compose · ⏎ send · PgUp/PgDn · ctrl+p · ctrl+k",
                "DIRECT · ctrl+t compose",
                "ctrl+q quit",
            ),
            (View::Screen, false) => (
                "↑↓ agent · ←→ pane · ctrl+t direct   type + ⏎ → send into the pane   PgUp/PgDn scroll · ctrl+p start · ctrl+k kill",
                "↑↓ agent · ←→ pane · ctrl+t direct · ⏎ send · PgUp/PgDn · ctrl+p · ctrl+k",
                "⏎ send · ctrl+t direct",
                "ctrl+q quit",
            ),
            (View::Workflows, _) if detail => (
                "j/k · PgUp/PgDn · g/G ends · ←/→ slice   y approve · x cancel · t transcript · J journal · R re-arm",
                "j/k · PgUp/PgDn · y approve · x cancel · t transcript · J journal",
                "y approve · x cancel",
                "esc back",
            ),
            (View::Workflows, _) => (
                "j/k · PgUp/PgDn · n needs-you · y approve · x cancel · / filter   a arm · R re-arm · s msg · ⏎ details · t transcript · J journal",
                "j/k · PgUp/PgDn · n needs-you · y approve · x cancel · a arm · s msg · ⏎ details",
                "y approve · a arm",
                "esc screen",
            ),
            (View::Hosts, _) => (
                "j/k move · PgUp/PgDn page · ←/→ fold · d re-scan   ⏎ open · / search · S fleet · m model · K key · g/G card",
                "j/k · ←/→ fold · ⏎ open · m model · K key · d re-scan",
                "j/k · ⏎ open",
                "esc screen",
            ),
        };
        let fits = |s: &str| s.chars().count() + SEP + exit.chars().count() <= budget;
        if fits(full) {
            (full, exit)
        } else if fits(compact) {
            (compact, exit)
        } else {
            (min, exit)
        }
    }
}

/// The header's words, tiered by width. Priority — what survives when the
/// terminal narrows (BACKLOG #23: the flat header clipped from the RIGHT,
/// so at 60 columns the static session identity survived while `[view]`
/// and the `!! N needs you` alarm — the loudest words in the product —
/// died first):
///   1. identity (brand · room/session · link · counts) yields FIRST, in
///      whole segments — title, then counts, then the link;
///   2. `[view]` — the operator's place;
///   3. `!! N needs you` — outlives the view marker itself at sliver
///      widths (the alarm outranks the place name);
///   4. hints — the elastic tail (the wave-648 tiers), never a fragment.
///
/// The alarm keeps the FIXED phrase (`!! {n} needs you`) — the same words
/// the toasts, the OSC9 notification and the screen-view box use (a
/// pluralization once broke every "needs you" match).
pub(crate) fn header_spans(board: &Board, view: View, width: usize) -> Vec<Span<'static>> {
    let needs = board
        .workflows
        .iter()
        .filter(|w| w.is_needs_human())
        .count();
    let running = board
        .workflows
        .iter()
        .filter(|w| w.is_active() && !w.is_needs_human())
        .count();

    // The critical tail: the place and the alarm.
    let alarm = |needs: usize| -> Span<'static> {
        Span::styled(
            format!(" !! {needs} needs you "),
            Style::new().bg(PAL.red).fg(PAL.on_accent).bold(),
        )
    };
    let mut tail: Vec<Span<'static>> = vec![
        Span::raw("   "),
        Span::styled(
            format!("[{}] ", view.title()),
            Style::new().fg(PAL.accent).bold(),
        ),
    ];
    if needs > 0 {
        tail.push(alarm(needs));
        tail.push(Span::raw(" "));
    }
    let tail_w: usize = tail.iter().map(Span::width).sum();

    // The identity cluster yields whole segments, tail first.
    let brand = || Span::styled("drover", Style::new().bold().fg(PAL.accent));
    let link = || {
        if board.connected {
            Span::styled("●", Style::new().fg(PAL.green))
        } else {
            Span::styled("○ offline", Style::new().fg(PAL.red))
        }
    };
    let counts = || {
        Span::styled(
            format!("  {} hosts · {} active", board.agents.len(), running),
            Style::new().fg(PAL.subtext),
        )
    };
    let tier_width = |tier: &[Span]| tier.iter().map(Span::width).sum::<usize>();
    let tiers: [Vec<Span<'static>>; 4] = [
        vec![
            brand(),
            Span::raw("  "),
            Span::styled(board.title(), Style::new().fg(PAL.subtext)),
            Span::raw("  "),
            link(),
            counts(),
        ],
        vec![brand(), Span::raw("  "), link(), counts()],
        vec![brand(), Span::raw("  "), link()],
        vec![brand()],
    ];
    for tier in &tiers {
        let w = tier_width(tier);
        if w + tail_w <= width {
            let mut spans = tier.clone();
            spans.extend(tail);
            // The hints are the ELASTIC tail: tier by what still fits, and
            // never paint a fragment (a half-cut hint lies twice — the key
            // is named, the action is not there; wave 648).
            let used = w + tail_w;
            let hint = header_hints(view, used, width);
            if !hint.is_empty() {
                spans.push(Span::styled(hint, Style::new().fg(PAL.subtext)));
            }
            return spans;
        }
    }
    // Sliver widths: the alarm outranks the view marker's name (with no
    // alarm, the place name is the loudest state there is).
    let mut spans = vec![brand(), Span::raw("  ")];
    if needs > 0 {
        spans.push(alarm(needs));
    } else {
        spans.push(Span::styled(
            format!("[{}] ", view.title()),
            Style::new().fg(PAL.accent).bold(),
        ));
    }
    spans
}

/// The header's hint tail, tiered to what still fits after the state
/// (wave 648: at ~92 cols the fixed 32–49-col hint clipped mid-word —
/// `…F1 help ·` — a fragment that names a key whose action is not there).
/// Tiers drop hints, never paint a fragment; an empty string paints
/// nothing.
fn header_hints(view: View, used: usize, budget: usize) -> &'static str {
    let tiers: &[&str] = if view == View::Screen {
        &[
            "tab views · F1 help · F3 journal",
            "F1 help · F3 journal",
            "F1 help",
        ]
    } else {
        &[
            "ctrl+k palette · tab views · F1 help · F3 journal",
            "tab views · F1 help · F3 journal",
            "F1 help · F3 journal",
            "F1 help",
        ]
    };
    tiers
        .iter()
        .find(|s| used + 1 + s.chars().count() <= budget)
        .copied()
        .unwrap_or("")
}

fn render(f: &mut ratatui::Frame, board: &Board, ui: &mut Ui) {
    let [header, body, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(4),
        Constraint::Length(1),
    ])
    .areas(f.area());

    // Header: brand · room · link · counts · view · NEEDS YOU (the one loud
    // thing on screen, compozy's rule) — tiered by width so the loud words
    // survive first (BACKLOG #23: at 60 columns the static session identity
    // survived while the view marker and the alarm clipped).
    {
        let spans = header_spans(board, ui.view, header.width as usize);
        f.render_widget(Line::from(spans), header);
    }

    match ui.view {
        View::Screen => crate::screen::render_screen(f, board, ui, body),
        View::Workflows => crate::workflows::render_workflows(f, board, ui, body),
        View::Hosts => crate::hosts::render_hosts(f, board, ui, body),
    }

    // Footer: keys of the moment.
    {
        // The key list sizes to the width it paints on (wave 648, the
        // wave-647 tier lesson reaching the bottom footers): at the stand's
        // real ~92×42 the FULL lists clipped their tails — the exit
        // contracts (`ctrl+q quit`, `esc screen`) were invisible. The exit
        // rides last and is styled to stand out; a tier drops verbs, never
        // the way out (the full list lives in HELP, F1).
        let (keys, exit) = footer_keys(
            ui.view,
            ui.direct,
            footer.width as usize,
            ui.detail.is_some(),
            ui.view == View::Workflows && ui.wf_filter.typing,
        );
        let spans = vec![
            Span::styled(keys, Style::new().fg(PAL.subtext)),
            Span::raw("   "),
            Span::styled(exit, Style::new().fg(PAL.peach)),
        ];
        f.render_widget(Line::from(spans), footer);
    }

    // The DETAIL paints BEFORE modals: a modal must never live under the
    // detail overlay. Wave 646 (live find): `t` on the full-screen contract
    // opened the task transcript with the detail still up — the detail
    // repainted the whole body OVER the modal, so the transcript was
    // invisible while its key handler ate every key (t/R/Esc all dead: the
    // historic "invisible modal eats keys" class, by paint order). The
    // layering is views → detail → modal → toasts: whatever holds the
    // keyboard is what you see (toasts stay last, wave 134).
    if let Some(detail) = ui.detail.clone() {
        crate::detail::render_detail(
            f,
            board,
            body,
            &detail,
            &mut ui.detail_scroll,
            &mut ui.detail_hx,
            &mut ui.detail_h,
        );
    }
    if ui.modal.is_some() {
        // render needs &mut to write back a clamped scroll offset.
        let mut modal = ui.modal.take().expect("checked");
        // P2 #9 dobór: the journal modal rereads the live board every frame —
        // it follows the engine/peer as events arrive instead of a frozen
        // open-time snapshot (a cursor pinned at the newest end auto-follows).
        if let Modal::Journal {
            entries,
            query,
            cursor,
            can_stop,
            can_read,
            ..
        } = &mut modal
        {
            crate::journal::refresh(entries, &board.journal, cursor);
            // Wave 773: the row under the cursor may have changed (new
            // events push rows) — the footer's X/T hints re-ask the store.
            let sel = crate::journal::visible(entries, query.as_str())
                .get(*cursor)
                .copied();
            let (s, r) = crate::journal::row_verbs(&ui.store, sel);
            *can_stop = s;
            *can_read = r;
        }
        // The inbox lives the same way (wave 639): an open inbox re-reads
        // the truth each frame — replies land and marks flip while you
        // watch, no Esc+M reopen. The truth is the STORE (the 963 rule on
        // the read side, the wave-979 live race): the board's mirror is a
        // tick old, the store read is not. Cursor rides the selected
        // envelope's id.
        if let Modal::Inbox {
            mail,
            cursor,
            query,
            ..
        } = &mut modal
        {
            let live = crate::inbox::store_mail(ui.store.envelopes(), &board.envelopes);
            crate::inbox::refresh(
                mail,
                cursor,
                query.as_str(),
                &live,
                &mut ui.locally_failed_mail,
            );
        }
        // The envelope DETAIL lives too (wave 797 — the list's sibling):
        // the reply you opened it for shows up when it lands, and `y`
        // yanks what exists now. Gone from the store → the last known
        // snapshot stays (a reading surface never closes itself).
        if let Modal::EnvelopeDetail { env, .. } = &mut modal {
            let live = crate::inbox::store_mail(ui.store.envelopes(), &board.envelopes);
            crate::inbox::refresh_detail(env, &live);
        }
        // The dialogs PICKER lives too (wave 802 — the class's last
        // snapshot surface): the board's dialog cache is scan-refreshed
        // behind the open modal, so a dialog created while you browse
        // shows up without an esc+reopen — and the cursor rides its
        // session id, not its row (a fresh dialog lands at index 0 on a
        // newest-first list; a row cursor would move onto the stranger).
        // A board-local read, zero wire; an unknown agent keeps the
        // snapshot (no news, reading surface never closes itself).
        if let Modal::DialogPicker {
            agent_id,
            sessions,
            active,
            cursor,
            query,
            ..
        } = &mut modal
        {
            crate::dialogs::refresh(board.sessions.get(agent_id), sessions, active, cursor);
            // The 802 cursor rides its session over the FULL list; under an
            // active filter the session it named may no longer be shown —
            // reseat onto a shown row (a cursor on an invisible row is a
            // lie). A local read, zero wire.
            let shown = crate::dialogs::shown(sessions, query.as_str());
            *cursor = crate::wf_filter::shown_reseat(&shown, *cursor);
        }
        // The dst HOST picker lives too (wave 810 — the 802 class's last
        // member, born a snapshot in 807): the roster churns under an open
        // arm form (a peer reconnects, the companion dies) and the picker
        // follows the board each frame — a joined host shows up, a left
        // host stops lying on the list, the cursor rides its host's NAME.
        // A board-local read, zero wire; the query survives the churn.
        if let Modal::HostPicker(p) = &mut modal {
            crate::host_picker::refresh(&board.agents, &mut p.hosts, &mut p.cursor);
            // The churn may have moved (or hidden) the row the cursor
            // rode to — reseat onto a SHOWN host (a cursor on an
            // invisible row is a lie; the 802 rule, the 809 shape).
            let shown = crate::host_picker::shown(&p.hosts, p.query.as_str());
            p.cursor = crate::wf_filter::shown_reseat(&shown, p.cursor);
        }
        // The transcript's verify journal rides the workflow's board
        // heartbeat (wave 799 — the task body went live in 798, the WHY
        // behind the verdict follows): the engine records the verify pass
        // BEFORE the board sees the workflow ended, so a row newer than
        // our timestamp guarantees fresh evidence. A local store read,
        // no wire; the resume path (wf_id: None) never re-reads.
        if let Modal::TaskTranscript {
            wf_id: Some(id),
            verify_ts,
            verify,
            ..
        } = &mut modal
        {
            let wf = board.workflows.iter().find(|w| &w.id == id);
            if crate::transcript::verify_stale(wf, *verify_ts) {
                if let Some(w) = wf {
                    *verify = drover_core::tasks::verify_journal(&ui.store, &w.id);
                    *verify_ts = w.state_changed_at;
                }
            }
        }
        render_modal(f, body, ui, &mut modal);
        ui.modal = Some(modal);
    }

    // Toasts: bottom-right of the body, stacked. Height counts WRAPPED
    // lines — an error toast used to be clipped after its first row (the
    // actual error text lived on the invisible second line).
    {
        let w = 60u16.min(body.width.saturating_sub(4));
        let shown: Vec<&Toast> = ui.toasts.iter().rev().take(3).collect();
        let rows: Vec<Line> = shown
            .iter()
            .map(|t| {
                let style = Style::new().fg(if t.err { PAL.peach } else { PAL.subtext });
                Line::from(Span::styled(t.text.clone(), style))
            })
            .collect();
        // The wrapped height — EXACT, by the same math the paint uses:
        // `wrapped_rows` ports ratatui's WordWrapper in widths only, so the
        // box fits what will actually be painted (the wave-873 live find:
        // the div-ceil estimate said 3 rows for `!! <111-col name> …`,
        // greedy wrap painted 4, and the fourth row — the operator's next
        // action — clipped below the box).
        let est: usize = shown
            .iter()
            .map(|t| wrapped_rows(&t.text, w as usize))
            .sum();
        let h = (est as u16).min(body.height.saturating_sub(1));
        if h > 0 {
            // The Screen view's LAST body row is the operator's own line —
            // the compose text, the direct keys, the copy `/` prompt. The
            // box RESERVES it (the 941 family: a surface's own row yields to
            // no overlay) and lands one row higher: live at 60×16 (wave 955)
            // a needs-you toast painted over `input ▏ …ast▍` and the
            // operator typed blind for the toast's whole 5 s. Other views
            // have no input row — feedback keeps the bottom corner there.
            let reserve: u16 = if ui.view == View::Screen { 1 } else { 0 };
            let area = Rect {
                x: body.x + body.width.saturating_sub(w + 1),
                y: body.y + body.height.saturating_sub(h + reserve),
                width: w,
                height: h,
            };
            // The stack CLEARS its rect before painting — every other
            // overlay does (modal popup, detail, settings), and the toast is
            // the LAST layer: without the clear its words painted glyph-by-
            // glyph over whatever sat underneath, and a second toast alive
            // reached a live board ROW — the frame read `▸ not parked at a
            // gate/1  → cancelled` (wave 954, live find: x refused an ended
            // row, y refused too, both toasts alive for 5 s). Feedback must
            // be readable, not spliced into the row it covers.
            f.render_widget(Clear, area);
            f.render_widget(Paragraph::new(rows).wrap(Wrap { trim: true }), area);
        }
    }
}

// --- screen view ---------------------------------------------------------

// --- modal rendering ======================================================

/// The pickers' popup: the width fits the popup's OWN rows — the elastic
/// percent (60%) is only the floor. Wave 645 (live find at 100×26): on a
/// narrow terminal the percent width cut the pickers' header hints
/// mid-phrase — the dialogs hint wrapped (`…g/G ends ·` / `⏎ resume · esc
/// cancel`), the palette's lost its `close` — the wave-642 lesson on the
/// WIDTH axis. The height comes from the rows' own wrap math
/// (`form_height`), the wave-86 content-sized lesson applied to the
/// percent bucket.
fn picker_popup(area: Rect, rows: &[Line<'_>]) -> Rect {
    let elastic = (u32::from(area.width) * 60 / 100).max(6) as u16;
    let content = (rows.iter().map(|r| r.width()).max().unwrap_or(0) as u16)
        .saturating_add(2) // + the border
        .min(area.width);
    let w = elastic.max(content);
    let inner_w = usize::from(w.saturating_sub(2));
    centered_abs(
        area,
        w,
        crate::forms::form_height(rows, inner_w, area.height),
    )
}

/// P3 #11 settings modal (`F4`): the resolved `[ui]` values — the config
/// file they came from (or that there is none) and the effective notify /
/// scrollback / poll rate. Read-only: shows what you are actually running,
fn render_modal(f: &mut ratatui::Frame, area: Rect, ui: &mut Ui, modal: &mut Modal) {
    let popup = match modal {
        Modal::TaskTranscript { .. } => centered(area, 92, 88),
        Modal::Inbox { .. } => centered(area, 92, 70),
        Modal::EnvelopeDetail { .. } => centered(area, 92, 88),
        // The palette: CONTENT-SIZED height (wave 644 — the 642 lesson
        // reaches its last straggler): percent left ~8 dead rows under the
        // hint at the standard size and could cursor onto folded items on a
        // short terminal. The height is what its rows need (`popup_height`
        // — one source with the render); the width keeps the elastic
        // percent as its floor but fits the hint (wave 645, `popup_width`).
        Modal::Palette { items, query, .. } => centered_abs(
            area,
            crate::palette::popup_width(area.width),
            crate::palette::popup_height(
                crate::palette::cmd_filter(items, query).len(),
                area.height,
            ),
        ),
        Modal::Journal { .. } => centered(area, 92, 70),
        // FIXED-CONTENT modals take ABSOLUTE geometry: their rows don't
        // scale, and percents silently overflow (wave-86 live find: the
        // settings at 18% of a 44-row pane = 8 rows for 11 content rows —
        // notify/scrollback/poll drew OUTSIDE the border; wave 13 shipped
        // it, wave 72 grew the content, nobody saw the spill until now).
        // The settings size from their OWN rows now (863: the height was
        // the help window's `INFO_VISIBLE + 5` — 23 rows for 11 content
        // rows — and the 62-column box clipped three row tails).
        Modal::Settings { cfg } => crate::settings::settings_rect(area, cfg),
        // The help: wide enough for its hand-wrapped 72-char lines (no
        // re-wrap — the scroll window counts LOGICAL lines, so display
        // wrapping would push the tail below the fold again).
        Modal::Info { .. } => centered_abs(
            area,
            78.min(area.width.saturating_sub(2)),
            ((crate::help::INFO_VISIBLE + 2) as u16).min(area.height.saturating_sub(2)),
        ),
        // The forms: CONTENT-SIZED geometry (the wave-86 lesson, completed
        // for the forms): the popup height comes from the rows' own wrap
        // math (`form_height`), so a form never starves its tail — a static
        // 14-row arm form hid the gate row of a gated re-arm at the
        // STANDARD 150×44 (live find, wave 640). The fold window (BACKLOG
        // #18) then only scrolls what a short terminal genuinely cannot fit.
        Modal::ArmForm(f) => {
            let (_, rows, _) = crate::forms::arm_form_rows(f);
            let inner_w = 62usize.min(area.width as usize).saturating_sub(2);
            centered_abs(
                area,
                62,
                crate::forms::form_height(&rows, inner_w, area.height),
            )
        }
        Modal::KeyForm {
            agent,
            kind,
            provider,
            value,
        } => {
            let (_, rows, _) = crate::forms::key_form_rows(agent, kind, provider, value);
            let inner_w = 62usize.min(area.width as usize).saturating_sub(2);
            centered_abs(
                area,
                62,
                crate::forms::form_height(&rows, inner_w, area.height),
            )
        }
        Modal::ResumeForm {
            agent,
            title,
            prompt,
            ..
        } => {
            let (_, rows, _) = crate::forms::resume_form_rows(agent, title, prompt);
            let inner_w = 62usize.min(area.width as usize).saturating_sub(2);
            centered_abs(
                area,
                62,
                crate::forms::form_height(&rows, inner_w, area.height),
            )
        }
        Modal::PaneForm {
            field,
            agent,
            name,
            cli_idx,
            ..
        } => {
            let (_, rows, _) = crate::forms::pane_form_rows(*field, agent, name, *cli_idx);
            let inner_w = 62usize.min(area.width as usize).saturating_sub(2);
            centered_abs(
                area,
                62,
                crate::forms::form_height(&rows, inner_w, area.height),
            )
        }
        Modal::SendForm {
            field,
            to,
            topic,
            payload,
            ..
        } => {
            let (_, rows, _) = crate::forms::send_form_rows(*field, to, topic, payload);
            let inner_w = 62usize.min(area.width as usize).saturating_sub(2);
            centered_abs(
                area,
                62,
                crate::forms::form_height(&rows, inner_w, area.height),
            )
        }
        Modal::ModelForm { kind, value, .. } => {
            let (_, rows, _) = crate::forms::model_form_rows(kind, value);
            let inner_w = 62usize.min(area.width as usize).saturating_sub(2);
            centered_abs(
                area,
                62,
                crate::forms::form_height(&rows, inner_w, area.height),
            )
        }
        Modal::SearchForm { agent, query } => {
            let (_, rows, _) = crate::forms::search_form_rows(agent, query);
            let inner_w = 62usize.min(area.width as usize).saturating_sub(2);
            centered_abs(
                area,
                62,
                crate::forms::form_height(&rows, inner_w, area.height),
            )
        }
        Modal::FleetSearchForm { query } => {
            let (_, rows, _) = crate::forms::fleet_search_form_rows(query);
            let inner_w = 62usize.min(area.width as usize).saturating_sub(2);
            centered_abs(
                area,
                62,
                crate::forms::form_height(&rows, inner_w, area.height),
            )
        }
        // The fixed-content PICKERS + confirm: content-sized heights (the
        // wave-86 lesson, third application). A percent height works by
        // coincidence at one terminal size and clips the modal's OWN rows
        // at another — the src picker's keys line sat below the fold at
        // the STANDARD 150×44 (live find, wave 641). Width stays the
        // elastic percent (picker rows are short); the height is the
        // rows' wrap math, clamped to the area. The elastic SCROLLERS
        // (SearchHits, TranscriptView) keep the percent bucket — their
        // height IS the scroll viewport.
        Modal::Confirm { question, .. } => {
            let (_, rows) = crate::confirm::confirm_rows(question);
            picker_popup(area, &rows)
        }
        Modal::DialogPicker {
            agent,
            sessions,
            active,
            cursor,
            query,
            typing,
            win,
            ..
        } => {
            // The renderer publishes the painted window (the screen_h
            // pattern, the 868/869 contract): the page rides what was
            // drawn.
            let budget = crate::dialogs::rows_budget(area.height, area.width, agent);
            let n = crate::dialogs::shown(sessions, query.as_str()).len();
            *win = (budget.min(n)) as u16;
            let (_, rows) = crate::dialogs::picker_rows(
                sessions, active, *cursor, query, *typing, budget, agent,
            );
            picker_popup(area, &rows)
        }
        Modal::SrcPicker(p) => {
            let (_, rows) = crate::src_picker::picker_rows_in(
                p,
                crate::src_picker::rows_budget(area.height, area.width),
            );
            picker_popup(area, &rows)
        }
        Modal::HostPicker(p) => {
            let (_, rows) = crate::host_picker::picker_rows(
                p,
                crate::host_picker::rows_budget(area.height, area.width),
            );
            picker_popup(area, &rows)
        }
        Modal::ModelPicker(p) => {
            let (_, rows) = crate::model_picker::picker_rows(
                p,
                crate::model_picker::rows_budget(area.height, area.width),
            );
            picker_popup(area, &rows)
        }
        // The hits: content-sized popups (the wave-86 lesson reaching the
        // hits — wave 870): the height fits the painted window and clamps
        // on a short terminal; the budget is the 868/869 contract and the
        // renderer publishes the painted window (the screen_h pattern).
        Modal::SearchHits {
            hits, cursor, win, ..
        } => {
            let budget = crate::transcript::hits_rows_budget(
                area.height,
                area.width,
                hits.len(),
                crate::transcript::HITS_VISIBLE,
            );
            *win = (budget.min(hits.len())) as u16;
            let (_, rows) = crate::transcript::hits_rows(hits, *cursor, budget);
            picker_popup(area, &rows)
        }
        Modal::FleetHits {
            rows,
            cursor,
            notes,
            win,
        } => {
            // Same publication; the failed hosts' notes ride as extra
            // chrome below the list — the budget reserves their wrapped
            // rows.
            let budget = crate::fleet_search::fleet_hits_budget(
                area.height,
                area.width,
                rows.len(),
                notes,
                crate::fleet_search::FLEET_HITS_VISIBLE,
            );
            *win = (budget.min(rows.len())) as u16;
            let (_, l) = crate::fleet_search::fleet_hits_rows(rows, *cursor, notes, budget);
            picker_popup(area, &l)
        }
        _ => centered(area, 60, 50),
    };
    f.render_widget(Clear, popup);
    // The screen_h pattern for modals (wave 868): the keys page by what
    // is actually VISIBLE — a popup shrunk by a short terminal must not
    // leave the paging math living at a constant.
    ui.modal_h = popup.height.saturating_sub(2);
    // P1.4 transcript: its own scrollable renderer (manual windowing,
    // no re-wrap — scroll math needs exact line counts). BACKLOG #15:
    // `task: None` = the loading job is still in flight — a loading row,
    // not a frozen empty frame.
    if let Modal::TaskTranscript {
        verify,
        wf_name,
        agent,
        task,
        scroll,
        hx,
        receipt,
        ..
    } = modal
    {
        crate::transcript::render_task_transcript(
            f,
            popup,
            wf_name,
            agent,
            task.as_ref(),
            scroll,
            hx,
            verify,
            receipt.as_deref(),
        );
        return;
    }
    // P2 #5 palette: its own renderer (query line + highlighted rows).
    if let Modal::Palette {
        items,
        query,
        cursor,
    } = modal
    {
        crate::palette::render_palette(f, popup, items, query, cursor);
        return;
    }
    // P2 #9 journal: its own renderer (query line + windowed rows).
    if let Modal::Journal {
        entries,
        query,
        cursor,
        hx,
        can_stop,
        can_read,
    } = modal
    {
        let sel_row = crate::journal::visible(entries, query.as_str())
            .get(*cursor)
            .copied();
        let can_open = crate::journal::row_can_open(&ui.store, sel_row);
        crate::journal::render_journal(
            f, popup, entries, query, cursor, hx, *can_stop, *can_read, can_open,
        );
        return;
    }
    // P3 #11 settings: its own renderer (a key → value → origin table).
    if let Modal::Settings { cfg } = modal {
        crate::settings::render_settings(f, popup, cfg);
        return;
    }
    // The envelope detail: its own full-screen scrollable renderer.
    if let Modal::EnvelopeDetail {
        env, scroll, hx, ..
    } = modal
    {
        crate::inbox::render_envelope_detail(f, popup, env, scroll, hx);
        return;
    }
    // The inbox: its own renderer (rows + the selected envelope's detail).
    if let Modal::Inbox {
        mail,
        cursor,
        query,
        typing,
    } = modal
    {
        crate::inbox::render_inbox(f, popup, mail, *cursor, query, *typing);
        return;
    }
    // The third element: the FOCUSED LINE index (forms only) — the
    // renderer windows the rows around it on a short terminal (BACKLOG #18).
    // The info crop word (wave 944 — the screen's x-word reaching the info
    // reader): the hand-wrapped lines SLICE at narrow widths (no re-wrap),
    // and an unstated cut hides the tails forever — the help has no
    // horizontal reader. When any info row exceeds the slice width, the
    // title names the cut (` x{N}+`), the screen's badge word.
    let info_crop: String = if let Modal::Info { body, .. } = modal {
        let iw = (78usize.min(area.width as usize).saturating_sub(2)).saturating_sub(3);
        if body
            .lines()
            .any(|l| unicode_width::UnicodeWidthStr::width(l) > iw)
        {
            format!(" x{iw}+")
        } else {
            String::new()
        }
    } else {
        String::new()
    };
    let (title, lines, scroll_to): (&str, Vec<Line>, Option<usize>) = match modal {
        Modal::Settings { .. } => unreachable!("broken out above — settings has its own renderer"),
        Modal::Confirm { question, .. } => {
            let (t, l) = crate::confirm::confirm_rows(question);
            (t, l, None)
        }
        Modal::Info {
            title,
            body,
            scroll,
        } => {
            let (t, l) = crate::help::info_rows(title, body, *scroll, usize::from(ui.modal_h));
            // The hand-wrapped lines are wider than a narrow popup: CROP,
            // never re-wrap — a wrapped line eats display rows and pushes
            // the window's own tail below the fold (the reading family:
            // exact rows demand no wrap). The width is the POPUP's inner
            // (borders off) with a margin below ratatui's wrap boundary —
            // a crop exactly AT the boundary still wraps the tail word.
            let iw = (78usize.min(area.width as usize).saturating_sub(2)).saturating_sub(3);
            let l = l
                .into_iter()
                .map(|ln| crate::detail::hslice_line(&ln, 0, iw))
                .collect();
            (t, l, None)
        }
        Modal::PaneForm {
            field,
            agent,
            name,
            cli_idx,
            ..
        } => {
            let (t, l, f) = crate::forms::pane_form_rows(*field, agent, name, *cli_idx);
            (t, l, Some(f))
        }
        Modal::ArmForm(f) => {
            let (t, l, focus) = crate::forms::arm_form_rows(f);
            (t, l, Some(focus))
        }
        Modal::SrcPicker(p) => {
            // The renderer publishes the painted window (the screen_h
            // pattern, modal edition): the page rides what was drawn.
            let budget = crate::src_picker::rows_budget(area.height, area.width);
            let n = crate::src_picker::shown(&p.tasks, p.query.as_str()).len();
            p.win = (budget.min(n)) as u16;
            let (t, l) = crate::src_picker::picker_rows_in(p, budget);
            (t, l, None)
        }
        Modal::HostPicker(p) => {
            // The renderer publishes the painted window (the screen_h
            // pattern, the 868 contract): the page rides what was drawn.
            let budget = crate::host_picker::rows_budget(area.height, area.width);
            let n = crate::host_picker::shown(&p.hosts, p.query.as_str()).len();
            p.win = (budget.min(n)) as u16;
            let (t, l) = crate::host_picker::picker_rows(p, budget);
            (t, l, None)
        }
        Modal::SendForm {
            field,
            to,
            topic,
            payload,
            ..
        } => {
            let (t, l, f) = crate::forms::send_form_rows(*field, to, topic, payload);
            (t, l, Some(f))
        }
        Modal::ModelForm { kind, value, .. } => {
            let (t, l, f) = crate::forms::model_form_rows(kind, value);
            (t, l, Some(f))
        }
        Modal::ModelPicker(p) => {
            // The renderer publishes the painted window (the screen_h
            // pattern, the 868 contract): the page rides what was drawn.
            let budget = crate::model_picker::rows_budget(area.height, area.width);
            let n = crate::model_picker::shown_models(&p.models, p.query.as_str()).len();
            p.win = (budget.min(n)) as u16;
            let (t, l) = crate::model_picker::picker_rows(p, budget);
            (t, l, None)
        }
        Modal::KeyForm {
            agent,
            kind,
            provider,
            value,
        } => {
            let (t, l, f) = crate::forms::key_form_rows(agent, kind, provider, value);
            (t, l, Some(f))
        }
        Modal::DialogPicker {
            agent,
            sessions,
            active,
            cursor,
            query,
            typing,
            ..
        } => {
            // The geometry arm already published `win` — the budget is
            // the same fact (same area, same frame).
            let budget = crate::dialogs::rows_budget(area.height, area.width, agent);
            let (t, l) = crate::dialogs::picker_rows(
                sessions, active, *cursor, query, *typing, budget, agent,
            );
            (t, l, None)
        }
        Modal::ResumeForm {
            agent,
            title,
            prompt,
            ..
        } => {
            let (t, l, f) = crate::forms::resume_form_rows(agent, title, prompt);
            (t, l, Some(f))
        }
        Modal::SearchForm { agent, query } => {
            let (t, l, f) = crate::forms::search_form_rows(agent, query);
            (t, l, Some(f))
        }
        Modal::FleetSearchForm { query } => {
            let (t, l, f) = crate::forms::fleet_search_form_rows(query);
            (t, l, Some(f))
        }
        // The hits: content-sized popups now (the wave-86 lesson reaching
        // the hits — wave 870): the height fits the painted window and
        // clamps on a short terminal; the budget is the 868/869 contract
        // (the geometry arm already published `win` — same area, same
        // frame).
        Modal::SearchHits { hits, cursor, .. } => {
            let budget = crate::transcript::hits_rows_budget(
                area.height,
                area.width,
                hits.len(),
                crate::transcript::HITS_VISIBLE,
            );
            let (t, l) = crate::transcript::hits_rows(hits, *cursor, budget);
            (t, l, None)
        }
        Modal::FleetHits {
            rows,
            cursor,
            notes,
            ..
        } => {
            // Same budget; the failed hosts' notes ride as extra chrome
            // below the list — the budget reserves their wrapped rows.
            let budget = crate::fleet_search::fleet_hits_budget(
                area.height,
                area.width,
                rows.len(),
                notes,
                crate::fleet_search::FLEET_HITS_VISIBLE,
            );
            let (t, l) = crate::fleet_search::fleet_hits_rows(rows, *cursor, notes, budget);
            (t, l, None)
        }
        Modal::FleetTranscript {
            rows,
            cursor,
            notes: _,
            messages,
        } => {
            // The context of the fleet hit: the hit's own host speaks in the
            // header (`fleet_view_rows`); the notes ride along (esc returns
            // them to the hits) but stay out of the peek itself. No hit
            // under the cursor = nothing to draw (the per-host None shape).
            let Some(r) = rows.get(*cursor) else { return };
            let l = crate::fleet_search::fleet_view_rows(r, messages);
            (" cited context ", l, None)
        }
        Modal::TranscriptView {
            hits,
            cursor,
            messages,
            ..
        } => match crate::transcript::view_rows(hits, *cursor, messages) {
            Some((t, l)) => (t, l, None),
            None => return,
        },
        // handled above (own renderer, early return)
        Modal::TaskTranscript { .. } => unreachable!(),
        // handled above (own renderer, early return)
        Modal::EnvelopeDetail { .. } => unreachable!(),
        // handled above (own renderer, early return)
        Modal::Inbox { .. } => unreachable!(),
        // handled above (own renderer, early return)
        Modal::Palette { .. } => unreachable!(),
        // handled above (own renderer, early return)
        Modal::Journal { .. } => unreachable!(),
    };
    // BACKLOG #18: the forms window their rows around the FOCUSED line —
    // on a short terminal the focus stays visible instead of sinking
    // below the fold (the arm form's ctrl+n → gate was blind there).
    // The window counts LOGICAL lines; a hint wrapping at narrow widths
    // may eat a display row, the label column still rides the focus.
    let avail_rows = popup.height.saturating_sub(2) as usize;
    let inner_w = popup.width.saturating_sub(2) as usize;
    let lines = crate::forms::windowed_with_verbs(lines, scroll_to, avail_rows, inner_w);
    let p = Paragraph::new(lines).wrap(Wrap { trim: false }).block(
        Block::new()
            .borders(Borders::ALL)
            .border_style(Style::new().fg(PAL.accent))
            .title(format!("{title}{info_crop}")),
    );
    f.render_widget(p, popup);
}

/// The form's ONE focus language: the accent cursor bar rides the focused
/// row — placeholder or not. Label styling alone lost the driver twice
/// (wave 73: `wake in no timer …` looked identical focused and not, and
/// the typing went into the wrong field).
pub(crate) fn cursor_mark(focused: bool) -> Span<'static> {
    if focused {
        Span::styled("▏", Style::new().fg(PAL.accent))
    } else {
        Span::raw("")
    }
}

pub(crate) fn form_line(label: &str, value: &TextEditor, focused: bool) -> Line<'static> {
    let style = if focused {
        Style::new().fg(PAL.accent).bold()
    } else {
        Style::new().fg(PAL.subtext)
    };
    let (vis, _) = value.viewport(34);
    Line::from(vec![
        Span::styled(format!("{label:<10}"), style),
        Span::styled(vis, Style::new().fg(PAL.text)),
        cursor_mark(focused),
    ])
}

/// The template's label (shell / opencode / claude / codex).
pub(crate) fn cli_label(i: usize) -> &'static str {
    CLI_TEMPLATES.get(i).map_or("shell", |(n, _)| *n)
}

/// Truncate on a char boundary (never panics on multibyte titles).
/// The EXACT number of display rows a `Paragraph` with `Wrap { trim: true }`
/// paints for one logical line in `max_cols` columns — a widths-only port of
/// ratatui 0.29's `WordWrapper::process_input` (reflow.rs), so the toast box
/// sizes itself by the truth, not an estimate. The wave-873 live find: the
/// width-div-ceil estimate said 3 rows for `!! <111-col name> needs you — …`,
/// but greedy word-wrap painted 4 (`!!` holds row 1 alone — the wide word
/// hard-breaks after it), and the box clipped the fourth row — the operator's
/// next action (`then y`) invisible. Under-counting is the forbidden
/// direction; the port counts what ratatui paints.
pub(crate) fn wrapped_rows(line: &str, max_cols: usize) -> usize {
    use unicode_width::UnicodeWidthChar;
    let max = max_cols.max(1) as u16;
    let mut wrapped = 0usize;
    let mut pending_line_empty = true; // `pending_line.is_empty()`
    let mut line_width: u16 = 0;
    let mut word_width: u16 = 0;
    let mut whitespace_width: u16 = 0;
    let mut pending_ws: std::collections::VecDeque<u16> = Default::default();
    let mut non_ws_prev = false;
    for ch in line.chars() {
        let is_ws = ch.is_whitespace();
        let sw = UnicodeWidthChar::width(ch).unwrap_or(0) as u16;
        // Symbols wider than the limit are dropped, never painted.
        if sw > max {
            continue;
        }
        let word_found = non_ws_prev && is_ws;
        let trimmed_overflow = pending_line_empty && word_width + sw > max;
        let whitespace_overflow = pending_line_empty && whitespace_width + sw > max;
        if word_found || trimmed_overflow || whitespace_overflow {
            if !pending_line_empty {
                line_width += whitespace_width;
                pending_ws.clear();
                whitespace_width = 0;
            }
            pending_line_empty = false;
            line_width += word_width;
            word_width = 0;
        }
        let line_full = line_width >= max;
        let pending_word_overflow = sw > 0 && line_width + whitespace_width + word_width >= max;
        if line_full || pending_word_overflow {
            let mut remaining = max.saturating_sub(line_width);
            wrapped += 1;
            pending_line_empty = true;
            line_width = 0;
            // Whitespace up to the end of the line does not ride the next row.
            while let Some(w) = pending_ws.front() {
                if *w > remaining {
                    break;
                }
                whitespace_width -= *w;
                remaining -= *w;
                pending_ws.pop_front();
            }
            // The first whitespace of the break is not the next word's head.
            if is_ws && pending_ws.is_empty() {
                continue;
            }
        }
        if is_ws {
            whitespace_width += sw;
            pending_ws.push_back(sw);
        } else {
            word_width += sw;
        }
        non_ws_prev = !is_ws;
    }
    if pending_line_empty && word_width == 0 && whitespace_width > 0 {
        // A whitespace-only remainder paints one (empty) row.
        return wrapped + 1;
    }
    // trim: trailing whitespace drops; the rest paints one more row.
    if !pending_line_empty || word_width > 0 {
        wrapped += 1;
    }
    wrapped.max(1)
}

pub(crate) fn shorten(s: &str, n: usize) -> String {
    use unicode_width::UnicodeWidthChar;
    // The budget is DISPLAY COLUMNS (the wave-872 discipline, the 868
    // family): a wide-glyph cell painted up to twice its char budget and
    // overran the row widths the wrap budgets count (the hits' const 87/74,
    // the board's note slices). A glyph straddling the cut is dropped —
    // пол-глифа не красимая правда; the ellipsis is one budgeted column.
    if unicode_width::UnicodeWidthStr::width(s) <= n {
        s.to_string()
    } else {
        let mut out = String::new();
        let mut w = 0usize;
        for ch in s.chars() {
            let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
            if w + cw > n.saturating_sub(1) {
                break;
            }
            out.push(ch);
            w += cw;
        }
        out.push('…');
        out
    }
}

/// A hint line of ` · `-joined verb segments that YIELDS WHOLE SEGMENTS
/// when the width can't hold them (the 741 header rule, for hint lines —
/// a clipped hint is a lie about the keys). Segments are ordered
/// most-important first; the last `keep` segments never yield (`esc
/// close` and friends stay on the narrowest frame). Pure (unit-tested).
pub(crate) fn verbs_line<S: AsRef<str> + Clone>(
    width: usize,
    segments: &[S],
    keep: usize,
) -> String {
    let joined = |segs: &[S]| {
        segs.iter()
            .map(|s| s.as_ref())
            .collect::<Vec<_>>()
            .join(" · ")
    };
    if joined(segments).chars().count() <= width {
        return joined(segments);
    }
    let yieldable = segments.len().saturating_sub(keep);
    for d in 0..=yieldable {
        let mut segs: Vec<S> = segments.to_vec();
        segs.drain(yieldable - d..yieldable);
        let line = joined(&segs);
        if line.chars().count() <= width || d == yieldable {
            return line;
        }
    }
    unreachable!("the kept-only join always returns")
}

/// The dialogs picker's rows (pure — guarded by tests): `● live mark ·
/// provider · AGE · title`. The age is the wave-78 live find: 85 untitled
/// sessions rendered as 85 identical "(без названия)" rows — nothing to
/// pick by. The age makes the rows distinguishable and speaks the SAME
/// format as the host card's dialog rows.
#[allow(clippy::too_many_arguments)] // the picker's full state + the host's word
pub(crate) fn dialog_picker_rows(
    sessions: &[drover_core::remote_agents_shared::SessionMeta],
    active: &[String],
    cursor: usize,
    query: &crate::text_editor::TextEditor,
    typing: bool,
    now: u64,
    budget: usize,
    agent: &str,
) -> Vec<Line<'static>> {
    let shown = crate::dialogs::shown(sessions, query.as_str());
    let mut rows: Vec<Line> = vec![Line::from(Span::styled(
        crate::dialogs::header_text(agent, typing),
        Style::new().fg(PAL.subtext),
    ))];
    // The filter line (the 795 family): the caret rides ITS position while
    // typing; an applied-but-idle filter claims no caret (the 794 rule);
    // the counter keeps its columns however long the query grows.
    let suffix = if query.as_str().is_empty() && !typing {
        "( / filters — title/provider/cwd )".to_string()
    } else {
        format!("  ·  {} of {}", shown.len(), sessions.len())
    };
    rows.push(Line::from(crate::filter_line::filter_line_spans(
        "filter ▏ ",
        query,
        &suffix,
        70,
        typing,
    )));
    if shown.is_empty() {
        // The words name the CAUSE (the 153 class — the src picker's
        // `(no tasks match "")` sibling): an empty query matches
        // everything, so empty shown means the host's scan found no
        // dialogs; a typed query that matches nothing keeps the match
        // words.
        let cause = if query.as_str().trim().is_empty() {
            "(no dialogs on this host yet)".to_string()
        } else {
            format!("(no dialogs match {:?})", query.as_str())
        };
        rows.push(Line::from(Span::styled(
            cause,
            Style::new().fg(PAL.subtext),
        )));
        return rows;
    }
    let rank = crate::wf_filter::shown_rank(&shown, cursor).unwrap_or(0);
    let height = budget.min(shown.len());
    let start = rank.saturating_sub(height / 2);
    for &i in shown.iter().skip(start).take(height) {
        let s = &sessions[i];
        let sel = i == cursor;
        let live = active.contains(&s.id);
        let style = if sel {
            Style::new().fg(PAL.accent).bold()
        } else {
            Style::new().fg(PAL.text)
        };
        rows.push(Line::from(vec![
            Span::styled(
                if live { " ● " } else { "   " },
                Style::new().fg(if live { PAL.green } else { PAL.subtext }),
            ),
            Span::styled(format!("{:<9}", s.provider), Style::new().fg(PAL.subtext)),
            Span::styled(
                format!(
                    "{:>7} ",
                    drover_core::engine::fmt_age(now.saturating_sub(s.updated))
                ),
                Style::new().fg(PAL.subtext),
            ),
            Span::styled(shorten(crate::dialogs::display_title(&s.title), 44), style),
        ]));
    }
    if shown.len() > height {
        // The tail counts what the window actually covers — clamped to the
        // list (the wave-153 honesty class: at the end `start + height`
        // overshot and read "… 131 of 125"). Under a filter it counts the
        // SHOWN set; the filter line carries the N-of-M against the full
        // list.
        let seen = (start + height).min(shown.len());
        rows.push(Line::from(Span::styled(
            format!("… {seen} of {}", shown.len()),
            Style::new().fg(PAL.subtext),
        )));
    }
    rows
}

use crate::geometry::{centered, centered_abs};

// --- detail overlay ======================================================

/// One pane line in copy mode: selection background + reversed cursor cell.
/// Columns are char indices (matches `copy_mode::Pos`); UTF-8 safe. `w` is
/// the pane's inner width in display columns: the cursor's cell is
/// `copy_mode::cursor_cell` — its own glyph while it fits, parked on the last
/// paintable glyph when the cursor walked past the cut (wave 932: a dropped
/// cell read as dead keys at the tail of a wide row).
pub(crate) fn styled_copy_line(
    text: &str,
    row: usize,
    cursor: Option<Pos>,
    sel: Option<(Pos, Pos)>,
    hits: &[(usize, usize)],
    w: usize,
) -> Line<'static> {
    use ratatui::style::Modifier;
    let len = text.chars().count();
    // Selection on THIS row, inclusive-end in Pos space → half-open char range.
    let (sel_from, sel_to) = match sel {
        Some((a, b)) if row >= a.row && row <= b.row => {
            let from = if row == a.row { a.col } else { 0 };
            let to = if row == b.row {
                (b.col + 1).min(len)
            } else {
                len
            };
            (from, to)
        }
        _ => (usize::MAX, usize::MAX),
    };
    let cursor_col = cursor
        .filter(|c| c.row == row)
        .map(|c| crate::copy_mode::cursor_cell(text, c.col, w));
    let sel_style = Style::new().bg(PAL.accent).fg(PAL.on_accent);
    // Every match of the live query, not just the one under the cursor:
    // underlined accent — distinct from the selection's solid bg.
    let hit_style = Style::new()
        .fg(PAL.accent)
        .add_modifier(Modifier::UNDERLINED);
    let cur_style = Style::new().add_modifier(Modifier::REVERSED);
    let mut spans: Vec<Span<'static>> = Vec::with_capacity(len + 1);
    let mut col = 0usize;
    for ch in text.chars() {
        let mut style = Style::new();
        if col >= sel_from && col < sel_to {
            style = sel_style;
        } else if hits.iter().any(|(f, t)| col >= *f && col < *t) {
            style = hit_style;
        }
        if cursor_col == Some(col) {
            style = style.add_modifier(Modifier::REVERSED);
        }
        spans.push(Span::styled(ch.to_string(), style));
        col += 1;
    }
    // Cursor sitting past the last char (empty line / col 0 on empty): cell.
    if cursor_col == Some(col) {
        spans.push(Span::styled(" ".to_string(), cur_style));
    }
    Line::from(spans)
}

pub(crate) fn simple_block(title: &str) -> Block<'_> {
    Block::new()
        .borders(Borders::ALL)
        .border_style(Style::new().fg(PAL.border))
        .title(title)
}

// The pins live beside the code they watch (0.12 slice 1): one file per family.
// pub(crate): other families (and screen.rs / src_picker.rs tests) borrow the
// fixtures — bare_ui / ui_with_engine / seed_letter / agent.
#[cfg(test)]
mod board_peek_tests;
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
mod hosts_card_tests;
#[cfg(test)]
mod hosts_tree_reaim_tests;
#[cfg(test)]
mod hosts_verb_tests;
#[cfg(test)]
mod id_address_tests;
#[cfg(test)]
mod job_tests;
#[cfg(test)]
mod journal_tests;
#[cfg(test)]
pub(crate) mod key_close_tests;
#[cfg(test)]
mod modal_window_fact_tests;
#[cfg(test)]
mod pane_reaim_tests;
#[cfg(test)]
mod paste_tests;
#[cfg(test)]
mod roster_reaim_tests;
#[cfg(test)]
mod send_only_resolver_tests;
#[cfg(test)]
mod shorten_column_tests;
#[cfg(test)]
mod src_picker_tests;
#[cfg(test)]
mod stdin_death_tests;
#[cfg(test)]
mod tree_cursor_tests;
#[cfg(test)]
mod watchdog_tests;
#[cfg(test)]
mod wf_detail_tests;
#[cfg(test)]
mod wf_reaim_tests;
#[cfg(test)]
mod workflow_filter_tests;
