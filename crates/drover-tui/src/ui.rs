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

#[cfg(test)]
mod stdin_death_tests {
    use super::stdin_dead;

    /// HUP/ERR/NVAL are the kernel's "this fd is gone" words; POLLIN is
    /// traffic (input waiting) and must NEVER read as death — a busy
    /// terminal is the opposite of a dead one.
    #[test]
    fn hangup_words_are_death_and_input_is_not() {
        assert!(stdin_dead(libc::POLLHUP), "hangup is the death word");
        assert!(stdin_dead(libc::POLLERR), "error condition is death");
        assert!(stdin_dead(libc::POLLNVAL), "invalid fd is death");
        assert!(!stdin_dead(0), "silence is a healthy terminal");
        assert!(!stdin_dead(libc::POLLIN), "input pending is ALIVE");
        assert!(
            stdin_dead(libc::POLLIN | libc::POLLHUP),
            "readable AND hung up: death wins"
        );
    }
}

fn is_quit(e: &anyhow::Error) -> bool {
    e.to_string().contains(QUIT)
}

#[cfg(test)]
mod watchdog_tests {
    //! The watchdog's one decision, pinned: speak on the TRANSITION into a
    //! stall only — not on every 5 s check while stalled, and not on a
    //! healthy loop (the wave-732 instrumentation: the next freeze must
    //! leave a LOG LINE, not /proc archaeology).

    use super::stall_speaks;

    #[test]
    fn a_fresh_stall_speaks_exactly_once() {
        assert!(
            stall_speaks(16_000, false),
            "first observation over the line"
        );
        assert!(
            !stall_speaks(16_000, true),
            "the same stall must not flood: already spoken"
        );
    }

    #[test]
    fn a_healthy_loop_never_speaks() {
        assert!(!stall_speaks(0, false));
        assert!(
            !stall_speaks(5_000, false),
            "one missed breath is not a stall"
        );
        assert!(
            !stall_speaks(15_000, false),
            "AT the line is still breathing"
        );
    }

    #[test]
    fn recovery_re_arms_the_voice() {
        // Spoken, then the loop breathes (age back under the line), then it
        // stalls AGAIN — the second stall must speak too.
        let mut spoken = stall_speaks(20_000, false);
        assert!(spoken);
        spoken = stall_speaks(200, spoken); // recovered — the voice re-arms
        assert!(!spoken);
        assert!(stall_speaks(30_000, spoken), "the next stall speaks");
    }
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

    pub(crate) fn agents(&self) -> Vec<drover_core::AgentInfo> {
        self.board.blocking_read().agents.clone()
    }
    pub(crate) fn agent(&self) -> Option<drover_core::AgentInfo> {
        self.agents().get(self.agent_idx).cloned()
    }
    pub(crate) fn agent_name(&self) -> String {
        self.agent().map(|a| a.name).unwrap_or_default()
    }
    /// The aimed agent's ID — the ADDRESS everything the spine does rides
    /// on (the wave-909 rule, console edition): reads, peeks, typing and
    /// the caches speak ids, so two same-named hosts stay two hosts. The
    /// name ([Self::agent_name]) stays for words.
    pub(crate) fn agent_id(&self) -> String {
        self.agent().map(|a| a.id).unwrap_or_default()
    }
    /// The words' name for an address: the roster's name for that id, or
    /// the raw id when nobody carries it any more (the host left — the
    /// words stay honest even then). Never an address: compare ids, print
    /// this.
    pub(crate) fn display_name(&self, id: &str) -> String {
        self.agents()
            .iter()
            .find(|a| a.id == id)
            .map(|a| a.name.clone())
            .unwrap_or_else(|| id.to_string())
    }
    /// Normalize a job-carried host string to its id (the wave-909
    /// resolver): an id passes through, a UNIQUE name resolves, an unknown
    /// string rides (the relay names the miss). Ambiguous names never
    /// reach the drains — the wire refused the job and Err outcomes skip
    /// every cache — so the Err path falls back to the raw string and the
    /// comparison simply misses. This is what keeps ONE keyspace: jobs
    /// spawned from names (the modal verbs) and jobs spawned from ids (the
    /// spine) land in the same id-keyed caches.
    fn canon(&self, agent: &str) -> String {
        drover_core::peer::resolve_target(&self.agents(), agent).unwrap_or_else(|_| agent.into())
    }
    pub(crate) fn pane(&self) -> Option<drover_core::remote_agents_shared::PaneInfo> {
        self.panes.get(self.pane_idx).cloned()
    }
    /// Detected state of a pane (P1.2), if we have seen its screen. The
    /// agent argument is the host's ID (the wave-912 address truth): two
    /// same-named hosts keep their pane states apart.
    pub(crate) fn pane_state(&self, agent: &str, target: &str) -> Option<AgentState> {
        if target.is_empty() {
            return None;
        }
        self.pane_activity
            .get(&pane_key(agent, target))
            .map(|a| a.state)
    }
    /// Record a freshly read screen for a pane and re-detect its state.
    /// The agent argument is the host's ID (the activity map's key). Waves
    /// 787/789: the transition INTO waiting announces itself quiet, the
    /// transition INTO dead announces LOUD — see `announce_pane_state`.
    fn note_pane_text(&mut self, agent: &str, target: &str, command: &str, text: &str, dead: bool) {
        let key = pane_key(agent, target);
        let prev = self.pane_activity.get(&key).map(|a| a.state);
        let changed = self
            .pane_activity
            .get(&key)
            .is_some_and(|a| a.last_text != text);
        let state = agent_state::detect_active(text, command, dead, changed);
        self.pane_activity.insert(
            key,
            PaneActivity {
                state,
                last_text: text.to_string(),
            },
        );
        self.announce_pane_state(agent, target, prev, state);
    }

    /// The single announcer behind the pane states (waves 787/789): the
    /// transition into waiting speaks QUIET (a question is worth knowing,
    /// not alarming — the loud red stays NEEDS YOU); the transition into
    /// dead speaks LOUD (a workflow waiting on a dead pane would
    /// otherwise stall silently for hours). Both state writers feed it —
    /// the peek's `note_pane_text` AND the pane-list's dead pins in
    /// `prune_pane_activity` — so a death reported by the list first is
    /// never missed: the old silent pin set `prev` to Dead and swallowed
    /// the peek's announce forever. The agent argument is the host's ID;
    /// the words carry the roster's NAME for it ([Self::display_name]).
    fn announce_pane_state(
        &mut self,
        agent: &str,
        target: &str,
        prev: Option<AgentState>,
        state: AgentState,
    ) {
        let watching = self.view == View::Screen
            && self.agent_id() == agent
            && self.pane().is_some_and(|p| p.target == target);
        let Some(spoke) = agent_state::announce_transition(prev, state, watching) else {
            return;
        };
        let (mark, word, loud) = match spoke {
            AgentState::Waiting => ("◐", "waits for you", false),
            _ => ("✝", "died", true),
        };
        let host = self.display_name(agent);
        toast(self, format!("{mark} {target} ({host}) {word}"), loud);
        emit_terminal_notification(
            self.notify_mode,
            self.term_caps,
            &format!("drover: {target} ({host}) {word}"),
        );
    }
    /// 1 Hz peek at every pane of the selected agent (not just the visible
    /// one), so `● working / ◐ waiting / ✓ idle` is honest across the strip
    /// and the tree. Same wired `PaneRead` as the screen view — but since
    /// wave 748 the reads ENQUEUE (one per pane, at most
    /// [`Self::PEEK_PER_TICK`] per pass, round-robin from `ticks`) and the
    /// `drover-reads` worker parks on the reply bounds off the console
    /// thread: even a silent host costs the loop only the enqueue
    /// (it used to sweep every pane serially at the full 30 s bound each:
    /// minutes of frozen UI, wave 21).
    const PEEK_PER_TICK: usize = 2;

    /// The pane-LIST poll cadence in ticks (250 ms each): ~10 s. The strip's
    /// list ages with reality even when nothing happens in the console
    /// (BACKLOG #20: a pane killed outside dropped only on an agent switch).
    const PANE_LIST_TICKS: u32 = 40;

    fn peek_panes(&mut self) {
        let id = self.agent_id();
        if id.is_empty() {
            return;
        }
        // In screen view the visible pane is read separately (with scrollback).
        let skip = if self.view == View::Screen {
            self.pane().map(|p| p.target.clone())
        } else {
            None
        };
        let panes: Vec<_> = self.panes.iter().filter(|p| !p.dead).cloned().collect();
        let n = panes.len();
        if n == 0 {
            return;
        }
        // Round-robin base: every pass peeks the next slice of the strip, so
        // all panes stay fresh (within ceil(n/PEEK_PER_TICK) ticks) without
        // a per-pass sweep — and without extra Ui state to reset.
        let start = (self.ticks as usize) % n;
        let mut peeked = 0;
        for i in 0..n {
            if peeked >= Self::PEEK_PER_TICK {
                break;
            }
            let p = &panes[(start + i) % n];
            if skip.as_deref() == Some(p.target.as_str()) {
                continue;
            }
            self.read_detached(
                &id,
                drover_core::remote_agents_shared::Command::PaneRead {
                    target: p.target.clone(),
                    history: 0,
                },
                ReadKind::Peek {
                    target: p.target.clone(),
                },
            );
            peeked += 1;
        }
    }

    /// The foreign agents worth polling (wave 876): roster order, the
    /// aimed agent excluded (BY ID — the wave-912 address truth: a same-
    /// named twin stays in the walk), send-only peers excluded (they run
    /// nothing — the send-only door would refuse every call). `aimed` is
    /// the aimed agent's ID. Pure — pins feed it.
    pub(crate) fn fleet_roster<'a>(
        roster: &'a [drover_core::remote_agents_shared::AgentInfo],
        aimed: &str,
    ) -> Vec<&'a drover_core::remote_agents_shared::AgentInfo> {
        roster
            .iter()
            .filter(|a| a.id != aimed && a.accepts_commands)
            .collect()
    }

    /// The foreign panes worth peeking (wave 876): roster order, then each
    /// agent's cached list order — dead panes skipped (nothing asks there
    /// any more; death stays the aimed agent's list duty), and the
    /// console's OWN session's panes skipped (the wave-31 rule: the
    /// console's own pty is never a pane to drive — a peer that shares
    /// this tmux socket still lists it, and peeking the console's own
    /// screen feeds the state machine its own TUI). The cache and the
    /// returned pairs speak IDS (the wave-912 keyspace): a twin's cached
    /// list is its own. Pure — pins feed it.
    pub(crate) fn fleet_peek_targets(
        &self,
        roster: &[drover_core::remote_agents_shared::AgentInfo],
        aimed: &str,
    ) -> Vec<(String, String)> {
        let own = self
            .own_session
            .as_ref()
            .map(|s| format!("{s}:"))
            .unwrap_or_default();
        let mut out = Vec::new();
        for a in Ui::fleet_roster(roster, aimed) {
            if let Some(ps) = self.fleet.panes.get(&a.id) {
                out.extend(
                    ps.iter()
                        .filter(|p| !p.dead)
                        .filter(|p| own.is_empty() || !p.target.starts_with(&own))
                        .map(|p| (a.id.clone(), p.target.clone())),
                );
            }
        }
        out
    }

    /// The slow foreign LIST poll (wave 876): one foreign agent's pane
    /// list per [`Ui::PANE_LIST_TICKS`] ticks — the cache the foreign
    /// peek walks. Agents that left the roster drop from the cache in the
    /// same breath (their panes are nobody's business any more). The poll
    /// and the cache speak IDS: the list lands for the host the id names,
    /// never for whichever twin the name hits first.
    pub(crate) fn poll_fleet(&mut self, roster: &[drover_core::remote_agents_shared::AgentInfo]) {
        let aimed = self.agent_id();
        // A BLANK roster (the reconnect blink between publishes) is not a
        // departure: pruning against it would wipe the whole cache and
        // blind the foreign walk until the lists re-land (wave 877).
        if roster.is_empty() {
            return;
        }
        self.fleet
            .panes
            .retain(|id, _| roster.iter().any(|a| &a.id == id));
        let others = Ui::fleet_roster(roster, &aimed);
        if others.is_empty() {
            return;
        }
        self.fleet.poll_cursor %= others.len();
        let id = others[self.fleet.poll_cursor].id.clone();
        self.fleet.poll_cursor = (self.fleet.poll_cursor + 1) % others.len();
        self.read_detached(
            &id,
            drover_core::remote_agents_shared::Command::PaneList,
            ReadKind::FleetList,
        );
    }

    /// The foreign peek (wave 876): ONE state read per tick, round-robin
    /// over every cached foreign pane — a question on any agent is heard,
    /// not only on the aimed one. The aimed agent's own peeks keep their
    /// cadence; a big fleet costs one cheap read per idle tick, not a
    /// sweep. Targets carry IDS (the wave-912 keyspace): the read goes to
    /// the host the cache named.
    pub(crate) fn peek_fleet(&mut self, roster: &[drover_core::remote_agents_shared::AgentInfo]) {
        let aimed = self.agent_id();
        let targets = self.fleet_peek_targets(roster, &aimed);
        if targets.is_empty() {
            return;
        }
        self.fleet.peek_cursor %= targets.len();
        let (id, target) = targets[self.fleet.peek_cursor].clone();
        self.fleet.peek_cursor = (self.fleet.peek_cursor + 1) % targets.len();
        self.read_detached(
            &id,
            drover_core::remote_agents_shared::Command::PaneRead {
                target: target.clone(),
                history: 0,
            },
            ReadKind::FleetPeek { target },
        );
    }

    /// The first question held OUTSIDE the aimed agent (wave 876): roster
    /// order, then each agent's cached list order — the same walk the
    /// foreign peek rides. `None` = nobody waits anywhere the console can
    /// see. The pair carries the waiting host's ID (the wave-912 keyspace)
    /// — the jump lands on THAT host, not on the first name-twin.
    pub(crate) fn first_fleet_waiting(
        &self,
        roster: &[drover_core::remote_agents_shared::AgentInfo],
        aimed: &str,
    ) -> Option<(String, String)> {
        for (id, target) in self.fleet_peek_targets(roster, aimed) {
            if self.pane_state(&id, &target) == Some(AgentState::Waiting) {
                return Some((id, target));
            }
        }
        None
    }

    /// A host that accepts no commands never answers a wire call, so waiting
    /// would freeze the console for the reply bound. Fail fast instead:
    /// selecting such a host is a no-op, not a hang. Found live: clicking
    /// drover in the sidebar deadlocked the UI for a minute.
    /// The address is the resolver's truth (`peer::resolve_target`, the
    /// wave-909 rule): a UNIQUE send-only name (or an exact id) refuses
    /// before the wire; an AMBIGUOUS name is not a proven send-only (one
    /// of the twins may run) — the wire judges and its words come back;
    /// an unknown name rides — the relay names the miss.
    pub(crate) fn send_only_check(&self, agent: &str) -> Result<()> {
        let agents = self.agents();
        if let Ok(target) = drover_core::peer::resolve_target(&agents, agent) {
            if let Some(a) = agents.iter().find(|a| a.id == target) {
                if !a.accepts_commands {
                    return Err(anyhow!("{} is send-only (it runs nothing)", a.name));
                }
            }
        }
        Ok(())
    }
    /// Background wire read (1 Hz pane/screen peeks, pane lists): same
    /// send-only guard, but a SHORT reply bound. Background data is worth
    /// one small bounded wait per call — a host that went silent keeps the
    /// console responsive (stale screen/state until it answers), instead of
    /// parking the UI thread for the full 30 s per pane (the wave-21
    /// intermittent console freeze: `drover-console` in `futex_do_wait`).
    /// BACKLOG #15: pane SENDS (direct-mode typing, compose ⏎) take the same
    /// short bound — a send is fire-and-ack, and its failure toast is the
    /// honest "host not answering".
    pub(crate) fn cmd_bg(
        &self,
        agent: &str,
        cmd: drover_core::remote_agents_shared::Command,
    ) -> Result<drover_core::remote_agents_shared::CommandResult> {
        self.send_only_check(agent)?;
        models::run_bounded(&self.req, agent, cmd, BG_CMD_TIMEOUT)
    }

    /// Enqueue one user-initiated pane verb OFF the console thread (wave
    /// 745): the keypress returns at once; the ack speaks in the drain with
    /// the verb's own words. Send-only hosts still fail at the door (roster
    /// check, no thread — the same instant toast as before); a host that
    /// stopped answering fills the bounded queue and further sends drop
    /// with an honest toast instead of piling up — and a queue whose
    /// worker died (shutdown, or a crashed sender) refuses just as loudly:
    /// feedback never hides a fault.
    pub(crate) fn send_detached(
        &mut self,
        agent: &str,
        kind: SendKind,
        cmd: drover_core::remote_agents_shared::Command,
    ) {
        if let Err(e) = self.send_only_check(agent) {
            self.send_failed(&kind, &e.to_string(), agent);
            return;
        }
        match self.send_tx.try_send(SendJob {
            agent: agent.to_string(),
            cmd,
            kind,
        }) {
            Ok(()) => {}
            Err(std::sync::mpsc::TrySendError::Full(job)) => self.send_failed(
                &job.kind,
                "the host stopped answering — the send queue is full, this one was dropped",
                agent,
            ),
            Err(std::sync::mpsc::TrySendError::Disconnected(job)) => {
                self.send_failed(&job.kind, "the send worker is gone — dropped", agent)
            }
        }
    }

    /// Enqueue one detached pane READ (wave 748): the switch fill, the
    /// kill follow-up and the tick's peek/poll all leave the console
    /// thread here. Send-only hosts refuse at the door (roster check, no
    /// thread — the §5 instant-fail invariant). A full read queue is "no
    /// news" (the poll's rule): the surface keeps its last honest frame
    /// and the tick re-asks — reads are freshness, never commands, so a
    /// silent host must not toast the operator every second.
    fn read_detached(
        &mut self,
        agent: &str,
        cmd: drover_core::remote_agents_shared::Command,
        kind: ReadKind,
    ) {
        if self.send_only_check(agent).is_err() {
            return;
        }
        let _ = self.read_tx.try_send(ReadJob {
            agent: agent.to_string(),
            cmd,
            kind,
        });
    }

    /// The tick's screen poll, detached (wave 745): the loop asks the
    /// worker for a fresh text of the visible pane and NEVER waits for it —
    /// on a silenced host the old inline read cost one 2-s bound per tick
    /// (4 Hz in direct mode: the console parking continuously, exactly the
    /// live repro this wave fixes). Background honesty rules (the
    /// poll_panes precedent): a poll that fails to enqueue, or fails on
    /// the wire, is NO NEWS — the screen keeps its last honest frame,
    /// nothing toasts.
    pub(crate) fn poll_screen_detached(&mut self) {
        let Some(p) = self.pane() else { return };
        let id = self.agent_id();
        if id.is_empty() || self.send_only_check(&id).is_err() {
            return;
        }
        let history = if self.scroll > 0 || self.copy.is_some() {
            self.scrollback
        } else {
            0
        };
        let target = p.target.clone();
        let _ = self.send_tx.try_send(SendJob {
            agent: id,
            cmd: drover_core::remote_agents_shared::Command::PaneRead {
                target: target.clone(),
                history,
            },
            kind: SendKind::ScreenRead { target, history },
        });
    }

    /// The Err side of every send verb, in one place — the handler's own
    /// words and side effects, unchanged (only the thread moved). The
    /// withdraw is its own dialect: the wave-744 outcome words, the journal
    /// line, the row flip.
    fn send_failed(&mut self, kind: &SendKind, e: &str, _agent: &str) {
        match kind {
            SendKind::Withdraw {
                task,
                host,
                envelope,
            } => self.finish_withdraw(
                Err(anyhow!("{e}")),
                task.clone(),
                host.clone(),
                envelope.clone(),
            ),
            other => {
                let (prefix, leaves_direct) = match other {
                    SendKind::Direct | SendKind::DirectKey => ("direct", true),
                    SendKind::DirectPaste => ("paste", true),
                    SendKind::Compose { .. } => ("send", false),
                    SendKind::KillPane { .. } => ("kill pane", false),
                    // A background screen poll never reaches the words:
                    // the drain keeps it silent (no news), and
                    // poll_screen_detached never routes failures here.
                    SendKind::ScreenRead { .. } => ("screen", false),
                    SendKind::ResumeStop { .. } => ("stop", false),
                    SendKind::Withdraw { .. } => unreachable!("handled above"),
                };
                if leaves_direct {
                    self.direct = false;
                }
                toast(self, format!("{prefix}: {e}"), true);
            }
        }
    }

    /// The withdraw's second half (the wave-744 contract, drain-driven
    /// now): the cancel's REAL outcome decides the words, the journal
    /// carries the evidence, and the open inbox row flips. A closed inbox
    /// keeps the store-side flip only — the modal is never resurrected
    /// (the invisible-modal bug class).
    fn finish_withdraw(
        &mut self,
        cancel: Result<drover_core::remote_agents_shared::CommandResult>,
        task: String,
        host: String,
        envelope: String,
    ) {
        let (words, is_err, journal) = crate::inbox::withdraw_outcome(&cancel, &task, &host);
        toast(self, words, is_err);
        let _ = self.store.record("message", &envelope, &journal);
        if let Some(Modal::Inbox { mail, .. }) = &mut self.modal {
            if let Some(row) = mail.iter_mut().find(|m| m.id == envelope) {
                row.state = "failed".into();
            }
        }
        // The quiet-set membership was taken at the PRESS (the board's
        // delivered → failed transition rides the wake, faster than this
        // cancel's round trip — the 961 ghost window); this drain only
        // speaks the cancel's verdict and flips the open row.
    }

    /// Deliver finished async user-verb jobs (BACKLOG #15) to the modal that
    /// started them. Job ids must match: a result for a closed or replaced
    /// modal is dropped — a closed modal is never resurrected (the
    /// invisible-modal bug class, by construction).
    fn drain_jobs(&mut self) {
        while let Ok(done) = self.jobs.try_recv() {
            match done {
                JobDone::Models {
                    job,
                    current,
                    list,
                    err,
                } => self.fill_models(job, current, list, err),
                JobDone::Clis {
                    job,
                    agent,
                    clis,
                    err,
                } => self.fill_pane_form_clis(job, agent, clis, err),
                JobDone::ModelSet {
                    kind,
                    model,
                    outcome,
                } => match outcome {
                    Ok(()) => toast(self, format!("{} model → {model}", kind.as_str()), false),
                    Err(e) => toast(self, format!("set model: {e}"), true),
                },
                JobDone::KeySet {
                    kind,
                    provider,
                    masked,
                    outcome,
                } => match outcome {
                    Ok(()) => toast(
                        self,
                        format!("{} {provider} key → {masked}", kind.as_str()),
                        false,
                    ),
                    Err(e) => toast(self, format!("set key: {e}"), true),
                },
                JobDone::Task { job, task } => self.fill_task(job, task),
                JobDone::Sent {
                    kind,
                    agent,
                    result,
                    screen,
                } => self.drain_sent(kind, agent, result, screen),
                JobDone::Resumed {
                    agent,
                    title,
                    outcome,
                } => self.drain_resumed(agent, title, outcome),
                JobDone::Searched {
                    agent,
                    query,
                    outcome,
                } => self.drain_searched(agent, query, outcome),
                JobDone::FleetPiece {
                    agent,
                    query,
                    outcome,
                } => self.drain_fleet_piece(agent, query, outcome),
                JobDone::HostTasks {
                    agent,
                    form,
                    outcome,
                } => self.drain_host_tasks(agent, form, outcome),
                JobDone::Cited {
                    agent,
                    session_id,
                    seq,
                    outcome,
                } => self.drain_cited(agent, session_id, seq, outcome),
                JobDone::FleetCited {
                    session_id,
                    seq,
                    outcome,
                } => self.drain_fleet_cited(session_id, seq, outcome),
                JobDone::PaneStarted {
                    agent,
                    name,
                    cli,
                    outcome,
                } => self.drain_pane_started(agent, name, cli, outcome),
                JobDone::Read {
                    kind,
                    agent,
                    outcome,
                } => self.drain_read(kind, agent, outcome),
                JobDone::Scanned { words, err } => toast(self, words, err),
            }
        }
    }

    /// The detached send speaks (wave 745): the verb's own words and side
    /// effects — what the key handler did inline before, minus the park.
    /// The compose echo applies only while the operator is STILL on that
    /// agent's pane: a switch during the reply bound must not hang another
    /// agent's screen under their header (the stale-screen bug class).
    fn drain_sent(
        &mut self,
        kind: SendKind,
        agent: String,
        result: std::result::Result<drover_core::remote_agents_shared::CommandResult, String>,
        screen: Option<(String, u32, String)>,
    ) {
        // The withdraw speaks through its own dialect (the wave-744 words)
        // for BOTH outcomes — success ("cancelled on <host>") as much as
        // failure ("the cancel did not land").
        if let SendKind::Withdraw {
            task,
            host,
            envelope,
        } = kind
        {
            let cancel = result.map_err(anyhow::Error::msg);
            self.finish_withdraw(cancel, task, host, envelope);
            return;
        }
        // The resume stop speaks the wave-744 contract's words (both
        // outcomes): "stop sent" only on a CONFIRMED TaskCancel — a down
        // host must not be told dead. The task's END is a separate honest
        // event: the engine's resume poll flips the journal row to
        // `ended <status>` when the host reports it.
        if let SendKind::ResumeStop { task, host } = kind {
            let short: String = task.chars().take(8).collect();
            match result {
                Ok(_) => toast(
                    self,
                    format!("stop sent — task {short} on {host}; the journal speaks its end"),
                    false,
                ),
                Err(e) => toast(self, format!("stop did not land ({e})"), true),
            }
            return;
        }
        // A background screen poll speaks only in pixels: a fresh text IS
        // the update, a failed read is no news — never a toast.
        if let SendKind::ScreenRead { .. } = kind {
            let agent = self.canon(&agent);
            self.apply_screen_echo(&agent, screen);
            return;
        }
        match result {
            Err(e) => self.send_failed(&kind, &e, &agent),
            Ok(_) => match kind {
                SendKind::KillPane {
                    agent: kill_agent,
                    target,
                } => {
                    // The job's host string canonizes to its id (the
                    // wave-912 keyspace): a name-spawned kill (the modal
                    // verbs keep names) and an id-spawned one land in the
                    // same comparisons.
                    let kill_agent = self.canon(&kill_agent);
                    let host = self.display_name(&kill_agent);
                    toast(self, format!("killed {target} on {host}"), false);
                    // OUR action's direct effect (wave 857, live find): the
                    // ack is the fact — drop the pane locally NOW and let
                    // the wire's pane-list that follows merely confirm.
                    // The refresh alone raced a real corner: the last
                    // pane's kill exits the host's tmux server, every
                    // later pane-list errs, and the poll's keep-on-error
                    // rule (725) kept the ghost and its aim alive forever
                    // — the strip advertised a pane that was gone.
                    if self.agent_id() == kill_agent {
                        self.panes.retain(|p| p.target != target);
                        self.pane_sel = None;
                        self.pane_idx = self.pane_idx.min(self.panes.len().saturating_sub(1));
                        if self.panes.is_empty() {
                            self.screen.clear();
                        }
                        self.prune_pane_activity(&kill_agent);
                    }
                    // The strip (and the screen that follows it) learn about
                    // the kill from the read worker (wave 748): the old
                    // inline refresh parked the drain — and the whole
                    // console loop — for 2×2 s on a host that stopped
                    // answering.
                    self.read_detached(
                        &kill_agent,
                        drover_core::remote_agents_shared::Command::PaneList,
                        ReadKind::List,
                    );
                }
                SendKind::Compose { .. } => {
                    let agent = self.canon(&agent);
                    self.apply_screen_echo(&agent, screen)
                }
                _ => {} // direct keys and pastes: success IS the pane itself
            },
        }
    }

    /// Apply a fresh pane text that came back from the worker (the compose
    /// echo, the tick's screen poll): the pane's activity note always
    /// lands (per-agent data, honestly attributed); the SCREEN itself only
    /// while the operator is still on that agent's pane — a switch during
    /// the reply bound must not hang another agent's screen under their
    /// header (the stale-screen bug class). The agent argument is the
    /// host's ID (callers canonize job strings).
    fn apply_screen_echo(&mut self, agent: &str, screen: Option<(String, u32, String)>) {
        let Some((target, want, text)) = screen else {
            return;
        };
        let pane = self
            .panes
            .iter()
            .find(|p| p.target == target)
            .map(|p| (p.command.clone(), p.dead));
        if let Some((command, dead)) = pane {
            self.note_pane_text(agent, &target, &command, &text, dead);
        }
        let on_it =
            self.agent_id() == agent && self.pane().map(|p| p.target == target).unwrap_or(false);
        // Copy mode pins its snapshot: a read that was already in flight
        // when the mode was entered must not swap the text under the
        // cursor (wave 748 — in-flight reads are the norm now, the pin
        // needs its own guard, not just the tick's enqueue guards).
        if on_it && self.copy.is_none() {
            // The history window must still match what the surface wants
            // NOW (wave 749): a scrolled read that lands after the
            // operator snapped back to live (End, another crossing) would
            // hang history text under the live cursor. Detaching the
            // scroll read opened this window; the guard closes it for
            // EVERY Screen landing. The marks above still take the fresh
            // text — pane text is pane text whatever the window.
            let want_now = if self.scroll > 0 { self.scrollback } else { 0 };
            if want == want_now {
                self.screen = text;
                self.history = want;
            }
        }
    }

    // === detached user verbs (wave 747) ===================================
    // Each speaks with the verb's own words — the ones its sync call used
    // to say inline — and drops what has nothing to land on (a closed or
    // replaced surface is never resurrected; the invisible-modal bug class,
    // by construction).

    /// Resume: the form closed at submit; wherever the operator is now, the
    /// toast is the true answer about THAT dispatch. The queued task is
    /// also TRACKED (BACKLOG #29): the row lands in the store, the engine
    /// polls it to the end, and the F3 journal speaks the end the toast
    /// used to swallow (a local SQLite write — microseconds, no wire).
    fn drain_resumed(
        &mut self,
        agent: String,
        title: String,
        outcome: std::result::Result<drover_core::remote_agents_shared::CommandResult, String>,
    ) {
        match outcome {
            Ok(drover_core::remote_agents_shared::CommandResult::TaskQueued { id: task }) => {
                drover_core::tasks::track_resume(&self.store, &agent, &title, &task);
                toast(
                    self,
                    format!(
                        "resumed \"{}\" on {agent} → task {}",
                        shorten(&title, 30),
                        task.chars().take(8).collect::<String>()
                    ),
                    false,
                );
            }
            Ok(_) => toast(self, "resume queued".into(), false),
            Err(e) => toast(self, format!("resume: {e}"), true),
        }
    }

    /// History search: the form the answer belongs to must STILL be open,
    /// same host, same query — an edited query means a newer search is due
    /// (its own answer will replace this one's slot honestly).
    fn drain_searched(
        &mut self,
        agent: String,
        query: String,
        outcome: std::result::Result<
            Vec<drover_core::remote_agents_shared::SessionSearchHit>,
            String,
        >,
    ) {
        let same = matches!(
            &self.modal,
            Some(Modal::SearchForm { agent: a, query: q })
                if *a == agent && q.as_str() == query
        );
        if !same {
            return;
        }
        match outcome {
            Ok(hits) if hits.is_empty() => {
                self.modal = Some(Modal::Info {
                    title: " history search ".into(),
                    body: format!("no hits for {query:?} on {agent}"),
                    scroll: 0,
                });
            }
            Ok(hits) => {
                self.modal = Some(Modal::SearchHits {
                    agent,
                    hits,
                    cursor: 0,
                    win: 0, // fresh open: the const applies until the first paint
                });
            }
            Err(e) => toast(self, format!("search: {e}"), true),
        }
    }

    /// One host's answer in the fleet search (wave 786). The same-query
    /// fleet form must still be open — a retyped query means a newer search
    /// is due, a closed form is never resurrected. The last piece merges
    /// every host's answer in roster order (the asked order, not arrival).
    fn drain_fleet_piece(
        &mut self,
        agent: String,
        query: String,
        outcome: std::result::Result<
            Vec<drover_core::remote_agents_shared::SessionSearchHit>,
            String,
        >,
    ) {
        let same = matches!(
            &self.modal,
            Some(Modal::FleetSearchForm { query: q })
                if q.as_str() == query
        ) && self.fleet_search.as_ref().is_some_and(|p| p.query == query);
        if !same {
            return;
        }
        let Some(p) = &mut self.fleet_search else {
            unreachable!("checked above");
        };
        p.answers.push((agent, outcome));
        if !p.ready() {
            return; // still waiting for the rest of the fleet
        }
        let pending = self.fleet_search.take().expect("checked above");
        let pieces: Vec<_> = pending
            .asked
            .iter()
            .map(|a| {
                pending
                    .answers
                    .iter()
                    .find(|(x, _)| x == a)
                    .cloned()
                    .expect("ready means every asked host answered")
            })
            .collect();
        let (rows, notes) = crate::fleet_search::fleet_merge(&pieces);
        if rows.is_empty() {
            // Honest empty answer — and the failed hosts still speak.
            let mut body = format!(
                "no hits for {:?} across {} hosts",
                pending.query,
                pending.asked.len()
            );
            for n in &notes {
                body.push_str(&format!("\n{n}"));
            }
            self.modal = Some(Modal::Info {
                title: " fleet history search ".into(),
                body,
                scroll: 0,
            });
        } else {
            self.modal = Some(Modal::FleetHits {
                rows,
                cursor: 0,
                notes,
                win: 0, // fresh open: the const applies until the first paint
            });
        }
    }

    /// The fleet cited-context jump (wave 786): the fleet hits must still
    /// be open with the cursor on the cited hit — a moved cursor means the
    /// operator is reading another row. An answer without a transcript
    /// keeps the hits (the per-host drain's shape).
    fn drain_fleet_cited(
        &mut self,
        session_id: String,
        seq: u32,
        outcome: std::result::Result<
            Option<Vec<drover_core::remote_agents_shared::SessionMessage>>,
            String,
        >,
    ) {
        let still = matches!(
            &self.modal,
            Some(Modal::FleetHits { rows, cursor, .. })
                if rows
                    .get(*cursor)
                    .is_some_and(|r| r.hit.session_id == session_id && r.hit.seq == seq)
        );
        if !still {
            return;
        }
        let Some(Modal::FleetHits {
            rows,
            cursor,
            notes,
            win,
        }) = self.modal.take()
        else {
            unreachable!("matched above");
        };
        match outcome {
            Ok(Some(messages)) => {
                self.modal = Some(Modal::FleetTranscript {
                    rows,
                    cursor,
                    notes,
                    messages,
                });
            }
            Ok(None) => {
                // The host answered without a transcript: the view stays.
                self.modal = Some(Modal::FleetHits {
                    rows,
                    cursor,
                    notes,
                    win,
                });
            }
            Err(e) => {
                toast(self, format!("transcript: {e}"), true);
                self.modal = Some(Modal::FleetHits {
                    rows,
                    cursor,
                    notes,
                    win,
                });
            }
        }
    }

    /// The src picker's task list. Two landing spots: the OPEN picker for
    /// that host (the Tab case) refills; the arm form still on screen (the
    /// open path) gains the picker over its CURRENT fields — unless the
    /// operator re-aimed dst meanwhile (the answer names another host).
    fn drain_host_tasks(
        &mut self,
        agent: String,
        form: Option<ArmFormData>,
        outcome: std::result::Result<drover_core::remote_agents_shared::CommandResult, String>,
    ) {
        let tasks = match outcome {
            Ok(drover_core::remote_agents_shared::CommandResult::TaskList { tasks }) => Some(tasks),
            Ok(_) => None, // the host answered without a list: "old host?" below
            Err(e) => {
                toast(self, format!("{agent}: {e}"), true);
                // The open attempt died on the wire: the carried form
                // comes back while the arm form is still what the
                // operator sees — a closed/replaced surface is never
                // resurrected (the 864 guard).
                if matches!(&self.modal, Some(Modal::ArmForm(_))) {
                    if let Some(f) = form {
                        self.modal = Some(Modal::ArmForm(f));
                    }
                }
                return;
            }
        };
        // Peek first, act after: the modal identity decides the landing
        // spot, and each spot takes/replaces the modal once.
        let in_picker = matches!(
            &self.modal,
            Some(Modal::SrcPicker(p)) if p.agent == agent
        );
        let in_form = matches!(&self.modal, Some(Modal::ArmForm(_)));
        if in_picker {
            let Some(Modal::SrcPicker(p)) = &mut self.modal else {
                unreachable!("matched above");
            };
            if let Some(tasks) = tasks {
                p.tasks = tasks;
                p.cursor = 0;
                // The query survives the refill (the family: the filter is
                // part of the picker's state, a Tab to the next host keeps
                // the intent) — reseat the cursor onto the shown set so the
                // landing names a visible row (the 802 pre-step rule).
                let shown = crate::src_picker::shown(&p.tasks, p.query.as_str());
                p.cursor = crate::wf_filter::shown_reseat(&shown, 0);
            } else {
                // The picker's host stopped listing tasks: say it, keep what
                // the picker had (the Tab words, verbatim).
                toast(self, format!("{agent}: no task list (old host?)"), true);
            }
        } else if in_form {
            // The open path lands only with the form it carried (the
            // press emptied the modal's own editors), and only while an
            // arm form is still what the operator sees.
            let Some(form) = form else {
                return;
            };
            let Some(tasks) = tasks else {
                // The open path's own words for a listless answer.
                toast(
                    self,
                    format!("{agent}: no task list (old host?) — arm via --src a:t"),
                    true,
                );
                // The same landing rule (the 864 guard): the carried form
                // comes back — this branch only runs while the arm form
                // is what the operator sees, and `form` is already
                // unwrapped above.
                self.modal = Some(Modal::ArmForm(form));
                return;
            };
            open_src_picker_with_tasks(self, form, &agent, tasks);
        }
        // else: closed/replaced — never resurrected.
    }

    /// The cited-context jump: the hits view must still be open, and the
    /// cursor still ON the hit that was cited — a moved cursor means the
    /// operator is reading another row; ⏎ again re-asks. An answer without
    /// a transcript keeps the hits silently (the old `Ok(_) => {}`).
    fn drain_cited(
        &mut self,
        agent: String,
        session_id: String,
        seq: u32,
        outcome: std::result::Result<
            Option<Vec<drover_core::remote_agents_shared::SessionMessage>>,
            String,
        >,
    ) {
        let still = matches!(
            &self.modal,
            Some(Modal::SearchHits { agent: a, hits, cursor, .. })
                if *a == agent
                    && hits
                        .get(*cursor)
                        .is_some_and(|h| h.session_id == session_id && h.seq == seq)
        );
        if !still {
            return;
        }
        let Some(Modal::SearchHits {
            agent,
            hits,
            cursor,
            win,
        }) = self.modal.take()
        else {
            unreachable!("matched above");
        };
        match outcome {
            Ok(Some(messages)) => {
                self.modal = Some(Modal::TranscriptView {
                    agent,
                    hits,
                    cursor,
                    messages,
                });
            }
            Ok(None) => {
                // The host answered without a transcript: the view stays.
                self.modal = Some(Modal::SearchHits {
                    agent,
                    hits,
                    cursor,
                    win,
                });
            }
            Err(e) => {
                toast(self, format!("transcript: {e}"), true);
                self.modal = Some(Modal::SearchHits {
                    agent,
                    hits,
                    cursor,
                    win,
                });
            }
        }
    }

    /// Pane start: the toast is the answer (the verb's own words); the
    /// started pane is aimed at (wave 703) the moment a pane list lands it.
    fn drain_pane_started(
        &mut self,
        agent: String,
        name: String,
        cli: usize,
        outcome: std::result::Result<drover_core::remote_agents_shared::CommandResult, String>,
    ) {
        // The job's host string canonizes to its id (the wave-912 keyspace):
        // the pending start, the follow-up list and the strip compare ids.
        let agent = self.canon(&agent);
        match outcome {
            Ok(_) => {
                let host = self.display_name(&agent);
                toast(
                    self,
                    format!("pane '{name}' ({}) on {host}", crate::ui::cli_label(cli)),
                    false,
                );
                // The before-state at the ask: while the strip holds THIS
                // agent's list we can tell a new window from a name that
                // was already there (the duplicate refusal of #31) — from
                // anywhere else presence is the verdict's whole evidence.
                let was_listed = self.strip_host.as_deref() == Some(agent.as_str())
                    && self.panes.iter().any(|p| p.window == name);
                self.pending_pane = Some(PendingStart {
                    agent: agent.clone(),
                    name: name.clone(),
                    was_listed,
                    polls: 0,
                });
                // The pane's OWN host refreshes off-thread — ALWAYS, not
                // only while the operator sits there (the 895 rule: the
                // verdict rides that host's list, wherever the operator
                // aims meanwhile). The console never waits for it (wave
                // 748: it rides the read worker like every other pane
                // read).
                self.read_detached(
                    &agent,
                    drover_core::remote_agents_shared::Command::PaneList,
                    ReadKind::List,
                );
            }
            Err(e) => toast(self, format!("start pane: {e}"), true),
        }
    }

    /// A detached pane list for the host a pane was just started on: same
    /// authority as the event-driven refresh (apply), but a failure is the
    /// poll's "no news" — the tick re-checks in ~10 s, the strip must not
    /// flash empty behind a pane that was just asked for.
    fn drain_panes(
        &mut self,
        agent: String,
        panes: std::result::Result<Vec<drover_core::remote_agents_shared::PaneInfo>, String>,
    ) {
        // The job's host string canonizes to its id (the wave-912 keyspace):
        // every comparison and cache write below speaks ids.
        let agent = self.canon(&agent);
        // A foreign list still flows when a pending start lives on THAT
        // host (the 895 rule: the verdict consumes the pane's own host's
        // lists — the aimed host's lists must not judge a pane that
        // landed elsewhere).
        let pending_host = self.pending_pane.as_ref().is_some_and(|p| p.agent == agent);
        if self.agent_id() != agent && !pending_host {
            return;
        }
        let Ok(list) = panes else {
            return;
        };
        if self.agent_id() == agent {
            // The fleet cache keeps the aimed agent's list too (wave 876):
            // the moment this agent is no longer aimed, its cached targets
            // are already fresh — the foreign peek never starts blind.
            self.fleet.panes.insert(agent.clone(), list.clone());
            self.apply_pane_list(list);
            // A ctrl+n cross-agent jump (wave 876): the console landed on
            // THIS agent for an announced question. When the pane is in
            // the strip, the cursor drops on it; if it is gone already,
            // the words say so. The resolution waits for the strip (the
            // jump set the selection state), never guesses before it.
            if let Some((jump_agent, target)) = self.fleet.pending_jump.clone() {
                if jump_agent == agent {
                    self.fleet.pending_jump = None;
                    let jump_host = self.display_name(&jump_agent);
                    match self.panes.iter().position(|p| p.target == target) {
                        Some(i) => {
                            self.select_pane(i);
                            toast(self, format!("→ {target} ({jump_host})"), false);
                        }
                        None => {
                            toast(self, format!("{target} ({jump_host}) is gone"), true);
                        }
                    }
                }
            }
            self.strip_host = Some(agent.clone());
            self.prune_pane_activity(&agent);
            // The screen follows its list (wave 748): a switch cleared it
            // at press — when the strip came back with a pane, the read
            // worker fetches that pane's text. Only an EMPTY screen asks:
            // a periodic poll landing on a live screen would only pile
            // redundant reads on the worker (the tick's own poll already
            // keeps the screen fresh), and copy mode's pin is not touched.
            if self.view == View::Screen
                && self.copy.is_none()
                && self.screen.is_empty()
                && self.pane().is_some()
            {
                let p = self.pane().unwrap().target.clone();
                self.read_detached(
                    &agent,
                    drover_core::remote_agents_shared::Command::PaneRead {
                        target: p.clone(),
                        history: 0,
                    },
                    ReadKind::Screen {
                        target: p,
                        history: 0,
                    },
                );
            }
        } else {
            // The pending pane's OWN host answered while the operator aims
            // elsewhere: only the verdict consumes this list — the strip
            // keeps showing the aimed agent's panes (by design), the aim
            // arms stay quiet (nothing to aim at from a foreign list).
            self.resolve_pending_start(&list, false);
        }
    }

    /// One detached read landed (wave 748): each kind applies by its own
    /// rules — the list through drain_panes, a peek into the activity
    /// marks, a screen only while the operator is still on that pane (and
    /// never under copy mode's pin). A failed read is "no news": the
    /// surface keeps its last honest frame, the tick re-asks.
    fn drain_read(
        &mut self,
        kind: ReadKind,
        agent: String,
        outcome: std::result::Result<drover_core::remote_agents_shared::CommandResult, String>,
    ) {
        // The job's host string canonizes to its id (the wave-912 keyspace).
        let agent = self.canon(&agent);
        match kind {
            ReadKind::List => {
                let panes = outcome.and_then(|res| match res {
                    drover_core::remote_agents_shared::CommandResult::PaneList { panes } => {
                        Ok(panes)
                    }
                    _ => Err("no pane list".into()),
                });
                self.drain_panes(agent, panes);
            }
            ReadKind::Peek { target } => {
                // Freshness for the activity marks: the pane must still be
                // in THIS agent's strip (its command/dead labels live
                // there); a peek for a host the operator already left is
                // dropped — switching back re-peeks.
                let Ok(drover_core::remote_agents_shared::CommandResult::PaneText { text }) =
                    outcome
                else {
                    return;
                };
                if self.agent_id() != agent {
                    return;
                }
                if let Some(p) = self.panes.iter().find(|p| p.target == target) {
                    let (pane_target, command, dead) =
                        (p.target.clone(), p.command.clone(), p.dead);
                    self.note_pane_text(&agent, &pane_target, &command, &text, dead);
                }
            }
            ReadKind::FleetList => {
                // The fleet cache takes EVERY polled agent's list (wave
                // 876) — the foreign peek walks it. No vanish handling:
                // death stays the aimed agent's list duty (the 789
                // contract), a foreign vanish just stops being peeked.
                if let Ok(drover_core::remote_agents_shared::CommandResult::PaneList { panes }) =
                    outcome
                {
                    // The stale-state sweep (wave 877): a foreign note can
                    // outlive its pane — the state map holds Waiting for a
                    // pane the list no longer has, and a RE-ASK on a
                    // reincarnated target would then ride prev==Waiting
                    // into silence (a missed question). The list landing
                    // is the authoritative moment: entries of THIS agent
                    // whose pane is gone drop silently (no ✝ — the
                    // foreign cut holds; the aimed agent's prune keeps
                    // its own announce).
                    let targets: std::collections::HashSet<&str> =
                        panes.iter().map(|p| p.target.as_str()).collect();
                    let prefix = format!("{agent}\0");
                    self.pane_activity.retain(|key, _| {
                        let Some(t) = key.strip_prefix(&prefix) else {
                            return true; // another agent's entry
                        };
                        targets.contains(t)
                    });
                    self.fleet.panes.insert(agent, panes);
                }
            }
            ReadKind::FleetPeek { target } => {
                // A foreign pane's state note (wave 876): the same detect
                // + announce path — `watching` is false by definition
                // (the pane belongs to another agent than the aimed one).
                // Errors stay silent: a slow host is "no news", not a
                // death (the honest 732/738 words belong where a human
                // waits on them).
                if let Ok(drover_core::remote_agents_shared::CommandResult::PaneText { text }) =
                    outcome
                {
                    let (command, dead) = self
                        .fleet
                        .panes
                        .get(&agent)
                        .and_then(|ps| ps.iter().find(|p| p.target == target))
                        .map(|p| (p.command.clone(), p.dead))
                        .unwrap_or_default();
                    self.note_pane_text(&agent, &target, &command, &text, dead);
                }
            }
            ReadKind::Screen { target, history } => {
                let text = match outcome {
                    Ok(drover_core::remote_agents_shared::CommandResult::PaneText { text }) => {
                        Some(text)
                    }
                    _ => None, // no news: the last honest frame stands
                };
                if let Some(text) = text {
                    self.apply_screen_echo(&agent, Some((target, history, text)));
                }
            }
        }
    }

    /// Test-only: drain jobs until a toast containing `needle` shows up —
    /// the detached sends' acks arrive one frame after the keypress — with
    /// a deadline so a broken worker fails fast instead of hanging.
    #[cfg(test)]
    pub(crate) fn drain_until_toast(&mut self, needle: &str) {
        self.drain_until(&|ui| ui.toasts.iter().any(|t| t.text.contains(needle)));
    }

    /// Drain jobs until `ready` holds (the detached user verbs land one
    /// frame after the keypress) — with a deadline so a broken worker fails
    /// fast instead of hanging the test.
    #[cfg(test)]
    pub(crate) fn drain_until(&mut self, ready: &impl Fn(&Ui) -> bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            self.drain_jobs();
            if ready(self) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!(
            "the ready condition never held within the deadline; modal={:?} toasts={:?}",
            self.modal.is_some(),
            self.toasts
        );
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
            emit_terminal_notification(
                self.notify_mode,
                self.term_caps,
                &format!("drover: {} needs you", n.name),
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
                    events.push((format!("!! {} needs you — [2] then n·y", w.name), true));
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
                events.push((format!("!! {} needs you — [2] then n·y", w.name), true));
            } else if let Some(state) = w.state_of() {
                match state {
                    WfState::Ended { ending } => {
                        let ok = matches!(ending, drover_core::workflow::Ending::Done);
                        events.push((format!("{} ended: {}", w.name, ending.as_str()), !ok));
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
        let (events, seen) = crate::notify::envelope_transitions(
            &self.seen_env,
            &b.envelopes,
            // The quiet set: transitions the operator's own withdraw
            // caused (the 961 wiring pin guards this pass-through —
            // dropping it resurrects the ghost FAILED toast).
            &self.locally_failed_mail,
        );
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
    /// Read the selected pane's screen. Live (scroll 0) reads the visible
    /// screen only; scrolled reads reach back into scrollback so `PageUp` can
    /// actually show what happened before.
    ///
    /// INLINE BY DESIGN (the wave-748 exceptions, shrunk in 749): the
    /// boot's first paint (pre-loop) and copy mode's entry (the operator
    /// asked for a pinned snapshot — motions would otherwise run against
    /// stale text). The scroll's live-boundary crossing detached in 749 —
    /// every switch/landing/tick/scroll read rides the read worker.
    pub(crate) fn refresh_screen(&mut self) {
        let Some(p) = self.pane() else { return };
        let id = self.agent_id();
        // Copy mode reads history too: you copy from scrollback, not just
        // the visible screen. (Nothing re-reads while copying; pinned.)
        let want = if self.scroll > 0 || self.copy.is_some() {
            self.scrollback
        } else {
            0
        };
        if let Ok(drover_core::remote_agents_shared::CommandResult::PaneText { text }) = self
            .cmd_bg(
                &id,
                drover_core::remote_agents_shared::Command::PaneRead {
                    target: p.target.clone(),
                    history: want,
                },
            )
        {
            self.note_pane_text(&id, &p.target, &p.command, &text, p.dead);
            self.screen = text;
            self.history = want;
        }
    }

    /// How far up the captured text we may scroll (never past its top).
    fn max_scroll(&self) -> u16 {
        (self.screen.lines().count() as u16).saturating_sub(self.screen_h.max(1))
    }

    /// Scroll by `delta` lines (positive = up, back in time). Leaving the
    /// live bottom re-reads with scrollback; coming back snaps to live.
    pub(crate) fn scroll_by(&mut self, delta: i32) {
        let was = self.scroll;
        let max = i32::from(self.max_scroll());
        self.scroll = (i32::from(self.scroll) + delta).clamp(0, max) as u16;
        if self.scroll != was {
            // Crossing the live boundary changes what we must ask for —
            // and since wave 749 the ask rides the read worker: the frame
            // on display stands (honest, real data) until the fresh text
            // lands, and the PPage returns at once. This was the LAST
            // keypress that still parked on the wire (2-s bg bound on a
            // silent host).
            if (was == 0) != (self.scroll == 0) {
                let want = if self.scroll > 0 { self.scrollback } else { 0 };
                let id = self.agent_id();
                if let Some(p) = self.pane() {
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
        }
    }

    /// The idle tick walks the buffer while a drag is held at the pane's
    /// edge (herdr selection_autoscroll): mouse events only arrive on
    /// MOVEMENT, so a held edge must be fed by the tick. Three lines per
    /// tick — the same step the wheel uses; `scroll_by` clamps and crosses
    /// the live boundary through the read worker like any scroll.
    pub(crate) fn step_drag_autoscroll(&mut self) {
        if self.mouse_sel.is_none() {
            return; // no live gesture: the edge memory must not drive
        }
        if let Some(d) = self.mouse_gest.drag_edge {
            self.scroll_by(d * 3);
        }
    }

    /// Enter copy mode (P1.1): pin a snapshot, put the cursor on the last
    /// visible line, and pull scrollback so history is copyable. Screen
    /// re-reads pause while copying. No pane → nothing to copy.
    fn enter_copy_mode(&mut self) {
        if self.pane().is_none() {
            return;
        }
        // Copy mode owns selection from here: the mouse gesture hands over
        // (its range is not this snapshot's currency).
        self.mouse_sel = None;
        self.mouse_gest = Default::default();
        self.copy = Some(CopyState::default()); // refresh_screen sees copy.is_some()
        self.refresh_screen(); // loads self.scrollback
        let lines: Vec<&str> = self.screen.lines().collect();
        let total = lines.len();
        if total == 0 {
            self.copy = None; // empty screen: nothing to select
            return;
        }
        let inner_h = self.screen_h.max(1) as usize;
        let end = total.saturating_sub(self.scroll as usize);
        let start = end.saturating_sub(inner_h);
        let row = end.saturating_sub(1).max(start).min(total - 1);
        self.copy = Some(CopyState {
            linewise: false,
            cursor: Pos { row, col: 0 },
            anchor: None,
        });
    }

    /// Enter direct mode: drover stops interpreting keys; each one is
    /// forwarded to the pane (`keys::translate`), so Tab completes, arrows
    /// recall history, ctrl+c interrupts, Esc cancels.
    fn enter_direct(&mut self) {
        if self.pane().is_none() {
            // Wave 839: on a send-only host "ctrl+p starts one" is false
            // advice — ctrl+p refuses there (the guard speaks send-only).
            // The refusal names the host instead of pointing at a dead key.
            let name = self.agent_name();
            if self.send_only_check(&name).is_err() {
                toast(
                    self,
                    format!("{name} is send-only — pick a host that runs things"),
                    true,
                );
            } else {
                toast(
                    self,
                    "no pane to type into — ctrl+p starts one".into(),
                    true,
                );
            }
            return;
        }
        self.direct = true;
        self.direct_buf.clear();
        self.scroll = 0;
        // The fresh screen comes from the worker (wave 745): a silenced
        // host must not park the ctrl+t itself — the tick's detached poll
        // lands the pane text a frame later.
        self.poll_screen_detached();
    }

    /// Leave direct mode (flushing anything typed but not yet sent).
    fn leave_direct(&mut self) {
        self.flush_direct();
        self.direct = false;
    }

    /// Send coalesced printable text from direct mode (one wire call).
    /// BOUNDED (BACKLOG #15): a send is fire-and-ack — a silent host costs
    /// the 2 s bg budget, then the toast says so, instead of parking the
    /// console for the 30 s user-path bound per burst.
    fn flush_direct(&mut self) {
        if self.direct_buf.is_empty() {
            return;
        }
        let text = std::mem::take(&mut self.direct_buf);
        let Some(p) = self.pane() else {
            return;
        };
        let id = self.agent_id();
        let target = p.target.clone();
        self.send_detached(
            &id,
            SendKind::Direct,
            drover_core::remote_agents_shared::Command::PaneSend {
                target,
                text,
                enter: false,
                keys: None,
            },
        );
    }

    /// Send one tmux key name to the pane. Detached like its siblings
    /// (wave 745): direct-mode keys enqueue and return — a silent host
    /// delays the ACK's toast, never the keyboard.
    fn send_pane_keys(&mut self, keys: String) {
        let Some(p) = self.pane() else { return };
        let id = self.agent_id();
        let target = p.target.clone();
        self.send_detached(
            &id,
            SendKind::DirectKey,
            drover_core::remote_agents_shared::Command::PaneSend {
                target,
                text: String::new(),
                enter: false,
                keys: Some(keys),
            },
        );
    }

    /// Route one key in direct mode. `ctrl+t` leaves, `ctrl+q` quits before
    /// this is reached; everything else is the agent's.
    fn direct_key(&mut self, key: &KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && key.code == KeyCode::Char('t') {
            self.leave_direct();
            toast(self, "compose mode".into(), false);
            return;
        }
        match keys::translate(key) {
            keys::Send::Text(t) => self.direct_buf.push_str(&t),
            keys::Send::Key(k) => {
                // Order matters: the typed text must land before the key.
                self.flush_direct();
                self.send_pane_keys(k);
            }
            keys::Send::Nothing => {}
        }
    }

    /// Send the input line into the selected pane. Detached (wave 745):
    /// compose ⏎ enqueues and returns; the worker re-reads the screen right
    /// after the ack, so the echo keeps its send→read order and the loop
    /// never parks on either (a silent host delays the failure toast, not
    /// the console).
    fn send_input(&mut self) {
        let name = self.agent_name();
        let id = self.agent_id();
        let text = self.input.as_str().to_string();
        let Some(p) = self.pane() else {
            // Wave 839 live find: with text in the line and NO pane, ⏎ used
            // to return silently — the footer advertises `⏎ send`, and a
            // silent no-op is the 838 class (an advertised verb that
            // swallows). The refusal speaks the situation's own words and
            // KEEPS the draft: start a pane (ctrl+p) and the same ⏎ sends
            // it. On a send-only host the pane can never exist — the
            // words are the ctrl+p guard's (ctrl+p would refuse too), so
            // the refusal never advises a key that refuses back. An EMPTY
            // line has nothing to send — the no-op stays silent.
            if !text.is_empty() {
                if self.send_only_check(&name).is_err() {
                    toast(
                        self,
                        format!("{name} is send-only — pick a host that runs things"),
                        true,
                    );
                } else {
                    toast(
                        self,
                        "no pane to type into — ctrl+p starts one".into(),
                        true,
                    );
                }
            }
            return;
        };
        self.input.clear();
        if id.is_empty() || text.is_empty() {
            return;
        }
        // The echo's history window, decided now (the same formula
        // `refresh_screen` applies): copy mode reads scrollback.
        let history = if self.scroll > 0 || self.copy.is_some() {
            self.scrollback
        } else {
            0
        };
        let target = p.target.clone();
        // The sent line enters the history ring (also ends any walk — the
        // interrupted draft was abandoned the moment this line went out).
        self.hist.push(&text);
        self.send_detached(
            &id,
            SendKind::Compose {
                target: target.clone(),
                history,
            },
            drover_core::remote_agents_shared::Command::PaneSend {
                target,
                text,
                enter: true,
                keys: None,
            },
        );
    }

    /// One paste into the compose line (wave 728): the chunk is folded into
    /// ONE line (the compose input is a line widget) and lands whole — a
    /// pasted `\n` used to tear the text across separate sends. Typing
    /// while scrolled means you want to write: snap to live first, exactly
    /// like the typed-char branch of `screen_keys`.
    pub(crate) fn paste_compose(&mut self, text: &str) {
        let line = crate::text_editor::normalize_inline(text);
        if line.is_empty() {
            return;
        }
        if self.scroll > 0 {
            self.scroll_by(-i32::from(self.max_scroll()));
        }
        self.input.insert(&line);
    }

    /// One paste, direct mode (wave 728): the chunk rides as ONE PaneSend
    /// (text literal, newlines intact — the pane's shell treats them as
    /// Enter), after anything already typed. This is the same
    /// "one atomic send per delivery" discipline the E2E driver follows:
    /// a paste is a delivery, not a burst of keys.
    pub(crate) fn paste_direct(&mut self, text: &str) {
        self.flush_direct();
        let Some(p) = self.pane() else {
            return;
        };
        let id = self.agent_id();
        let target = p.target.clone();
        self.send_detached(
            &id,
            SendKind::DirectPaste,
            drover_core::remote_agents_shared::Command::PaneSend {
                target,
                text: text.to_string(),
                enter: false,
                keys: None,
            },
        );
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
        // typing context — `M` types there).
        KeyCode::Char('M') if ui.view != View::Screen && !ui.wf_filter.typing => {
            ui.modal = Some(Modal::Inbox {
                mail: crate::inbox::sorted_newest_first(&board.envelopes),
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
        // The editor is single-line: a multi-line prompt (CLI --prompt
        // 'a\nb') enters COLLAPSED — the form arms what it shows. The
        // verbatim text stays on the contract.
        prompt: TextEditor::new(&crate::workflows::note_oneline(&wf.prompt), true),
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
) -> (&'static str, &'static str) {
    const SEP: usize = 3; // the "   " between keys and exit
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
        // the board each frame — replies land and marks flip while you
        // watch, no Esc+M reopen. Cursor rides the selected envelope's id.
        if let Modal::Inbox {
            mail,
            cursor,
            query,
            ..
        } = &mut modal
        {
            crate::inbox::refresh(
                mail,
                cursor,
                query.as_str(),
                &board.envelopes,
                &mut ui.locally_failed_mail,
            );
        }
        // The envelope DETAIL lives too (wave 797 — the list's sibling):
        // the reply you opened it for shows up when it lands, and `y`
        // yanks what exists now. Gone from the board → the last known
        // snapshot stays (a reading surface never closes itself).
        if let Modal::EnvelopeDetail { env, .. } = &mut modal {
            crate::inbox::refresh_detail(env, &board.envelopes);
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

#[cfg(test)]
mod shorten_column_tests {
    use super::*;

    #[test]
    fn a_wide_glyph_cell_fits_its_column_budget_and_names_the_cut() {
        // Four CJK glyphs = 8 columns in a 5-column cell: the ellipsis is
        // budgeted, the paint never exceeds the budget (a char-counted
        // cut would have painted 8 columns into a 5-column row).
        let s = shorten("中文测试", 5);
        assert_eq!(s, "中文…", "two glyphs + the cut word: {s}");
        let w = unicode_width::UnicodeWidthStr::width(s.as_str());
        assert!(w <= 5, "the cell fits its budget: {w}");
        // A fitting cell rides whole — the cut names itself only on a cut.
        assert_eq!(shorten("中文", 5), "中文");
        // ASCII: the old contract byte for byte.
        assert_eq!(shorten("abcdefgh", 5), "abcd…");
        assert_eq!(shorten("abc", 5), "abc");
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
        crate::dialogs::header_text(agent),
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

#[cfg(test)]
mod copy_cursor_paint_tests {
    //! The copy cursor's visible cell (wave 932, BACKLOG #41): the paint
    //! reverses `copy_mode::cursor_cell` — the cursor's own glyph while it
    //! fits the pane, the LAST paintable glyph when a search landed past the
    //! cut. The old paint reversed the raw char and let `hslice_line` drop
    //! the cell: `h/l` at the tail of a wide row moved a cursor nobody saw.

    use super::*;

    /// The index of the one span carrying REVERSED (the cursor cell).
    fn reversed_span(line: &Line<'_>) -> Option<usize> {
        use ratatui::style::Modifier;
        line.spans
            .iter()
            .position(|s| s.style.add_modifier.contains(Modifier::REVERSED))
    }

    #[test]
    fn the_painted_cell_parks_at_the_edge_of_a_wide_row() {
        // 100 CJK glyphs + ` err`: the match (char 101) paints at column
        // 202 — past the 148-column pane. The cell parks on glyph 73.
        let text = format!("{} err", "日".repeat(100));
        let line = styled_copy_line(&text, 0, Some(Pos { row: 0, col: 101 }), None, &[], 148);
        assert_eq!(reversed_span(&line), Some(73), "the parked edge glyph");
        // Mid-window the cell is the cursor's own glyph.
        let line = styled_copy_line(&text, 0, Some(Pos { row: 0, col: 5 }), None, &[], 148);
        assert_eq!(reversed_span(&line), Some(5));
        // A fitting (ASCII) row keeps the plain contract: the cell is the
        // cursor's char, even at the line's end.
        let line = styled_copy_line(
            "plain text",
            0,
            Some(Pos { row: 0, col: 9 }),
            None,
            &[],
            148,
        );
        assert_eq!(reversed_span(&line), Some(9));
        // Other rows are untouched by this row's cursor.
        let line = styled_copy_line(&text, 1, Some(Pos { row: 0, col: 5 }), None, &[], 148);
        assert_eq!(reversed_span(&line), None);
    }
}

#[cfg(test)]
mod freeze_tests {
    //! The console thread must never park on wire replies for BACKGROUND
    //! data. Wave 21 caught it live: a host that went silent (roster entry
    //! alive, host gone) made every 1 Hz peek eat its full reply timeout
    //! serially, per pane — `drover-console` sat in `futex_do_wait` for
    //! minutes while keys queued behind it. Guards: background reads are
    //! bounded (`cmd_bg`), peek passes are paced round-robin, the manual
    //! re-scan waits with a deadline and toasts instead of wedging.

    use super::*;
    use crate::ui::direct_mode_tests::ui_with_engine;

    fn silent_host() -> drover_core::AgentInfo {
        drover_core::AgentInfo {
            id: "a1".into(),
            name: "silent".into(),
            mode: drover_core::remote_agents_shared::AgentMode::Bypass,
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "h".into(),
            tags: Vec::new(),
            platform: Default::default(),
            version: "0.3.1".into(),
            autonomous: true,
            accepts_commands: true,
            connected_at: 0,
            connections: None,
            session_id: None,
            update_available: None,
        }
    }

    pub(crate) fn pane_of(target: &str) -> drover_core::remote_agents_shared::PaneInfo {
        drover_core::remote_agents_shared::PaneInfo {
            target: target.into(),
            pane_id: target.into(),
            session: "ra".into(),
            window: "w".into(),
            command: "bash".into(),
            dead: false,
        }
    }

    /// Wave 31 lead: the kkk agent lists the console's OWN pty as a pane
    /// (`e2e:bash.0` — session == the console's tmux session). Picking it
    /// turns compose ⏎ into a mirror loop. `refresh_panes` must drop it.
    #[test]
    fn own_session_panes_are_filtered_from_the_strip() {
        let mut mirror = pane_of("e2e:bash.0");
        mirror.session = "e2e".into();
        let panes = vec![mirror, pane_of("ra:bash.0"), pane_of("ra:bash.1")];
        let kept = filter_own_panes(panes, Some("e2e"));
        assert_eq!(
            kept.iter().map(|p| p.target.as_str()).collect::<Vec<_>>(),
            vec!["ra:bash.0", "ra:bash.1"],
            "the console's own pane is not an agent surface"
        );
        // Order of the rest is preserved.
        assert_eq!(filter_own_panes(Vec::new(), Some("e2e")).len(), 0);
        // Not in tmux (own = None): no filtering at all.
        let panes = vec![pane_of("e2e:bash.0"), pane_of("ra:bash.0")];
        assert_eq!(filter_own_panes(panes, None).len(), 2);
    }

    /// BACKLOG #20 (found live in 724): the tick's pane-list poll must KEEP
    /// the strip when the wire answers without a list (one silent probe is
    /// no news, not "no panes" — the strip must not flash empty on a flaky
    /// host), while the EVENT-driven refresh stays authoritative (a reset).
    /// Wave 748: the poll rides the read worker, so the answer is driven
    /// through the drain (deterministic, not racy).
    #[test]
    fn the_tick_poll_keeps_panes_when_the_wire_answers_no_list() {
        let (mut ui, _cap) = ui_with_engine();
        let mut shell = pane_of("ra:shell.0");
        shell.window = "shell".into();
        ui.apply_pane_list(vec![pane_of("ra:bash.0"), shell]);
        assert_eq!(ui.panes.len(), 2);
        // The wire answered no list (plain Ok) — the poll keeps the strip.
        ui.job_tx
            .send(JobDone::Read {
                kind: ReadKind::List,
                agent: "local".into(),
                outcome: Ok(drover_core::remote_agents_shared::CommandResult::Ok),
            })
            .unwrap();
        ui.drain_jobs();
        assert_eq!(
            ui.panes.len(),
            2,
            "a failed pane-list probe is no news, not 'no panes'"
        );
        // The event-driven refresh is a reset: stale panes must not survive
        // a boot / an authoritative switch.
        ui.refresh_panes();
        assert!(ui.panes.is_empty(), "the event-driven refresh clears");
    }

    /// The poll APPLIES a fresh list: panes that died outside drop, the
    /// selection clamps (the 724 live repro — a killed pane hung with `✓`).
    #[test]
    fn a_fresh_pane_list_drops_the_dead_and_clamps_the_selection() {
        let (mut ui, _cap) = ui_with_engine();
        ui.apply_pane_list(vec![pane_of("ra:bash.0"), pane_of("ra:shell.0")]);
        ui.pane_idx = 1; // the operator sits on ra:shell.0
                         // The truth shrank (the pane was killed outside): the poll applies
                         // the fresh list and clamps the selection into it.
        ui.apply_pane_list(vec![pane_of("ra:bash.0")]);
        assert_eq!(ui.panes.len(), 1, "the killed pane dropped");
        assert_eq!(ui.pane_idx, 0, "the selection clamped to the fresh list");
    }

    /// Wave 703 (live find): the pane the operator just started becomes the
    /// selected pane the moment it shows up — the input must aim at what you
    /// started, not at the pane that happened to hold the selection before.
    /// Wave 783: the verdict needs the before-state — a name that was
    /// already listed AT the ask is not a started pane, and a name that
    /// misses two pane lists speaks and is spent.
    #[test]
    fn a_started_pane_grabs_the_selection_when_it_shows_up() {
        let mut shell = pane_of("ra:shell.0");
        shell.window = "shell".into();
        let mut list = vec![pane_of("ra:bash.0"), pane_of("ra:bash.1")];
        let ask = PendingStart {
            agent: "local".into(),
            name: "shell".into(),
            was_listed: false,
            polls: 0,
        };
        // The pane is already there (fast host): first refresh selects it.
        list.push(shell);
        match pending_verdict(ask.clone(), &list) {
            PendingVerdict::AimedNew(i) => assert_eq!(i, 2, "the started pane is selected"),
            v => panic!("expected AimedNew, got {v:?}"),
        }
        // The ask rides along until the pane appears (slow host).
        let panes = vec![pane_of("ra:bash.0"), pane_of("ra:bash.1")];
        match pending_verdict(ask.clone(), &panes) {
            PendingVerdict::Still(p) => {
                assert_eq!(p.name, "shell", "the ask is kept, not dropped");
                assert_eq!(p.polls, 1, "one silent check counted");
            }
            v => panic!("expected Still, got {v:?}"),
        }
        // A duplicate name (was listed AT the ask) is NOT a started pane:
        // the verdict aims at the existing pane and the words correct the
        // acceptance toast (wave 782: the peer answers Ok and starts none).
        let dup = PendingStart {
            agent: "local".into(),
            name: "shell".into(),
            was_listed: true,
            polls: 0,
        };
        match pending_verdict(dup, &list) {
            PendingVerdict::AimedExisting(i) => {
                assert_eq!(i, 2, "the existing pane is aimed at")
            }
            v => panic!("expected AimedExisting, got {v:?}"),
        }
        // No pending ask is not a state the verdict reaches; a missing
        // pane that misses the patience budget speaks and is spent.
        match pending_verdict(
            PendingStart {
                polls: PENDING_PANE_POLLS - 1,
                ..ask
            },
            &panes,
        ) {
            PendingVerdict::Never(name) => assert_eq!(name, "shell", "the ask speaks"),
            v => panic!("expected Never, got {v:?}"),
        }
    }

    /// Ui wired to a fake engine. `stall = true`: it takes every request and
    /// never replies, holding the oneshots alive — a silent host behind a
    /// live link, exactly the wave-21 situation. `stall = false`: it answers
    /// `PaneRead` instantly (a healthy host), recording the targets it saw.
    #[allow(clippy::type_complexity)]
    pub(crate) fn ui_on_engine(
        panes: Vec<drover_core::remote_agents_shared::PaneInfo>,
        stall: bool,
    ) -> (
        Ui,
        std::sync::Arc<std::sync::atomic::AtomicUsize>,
        std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    ) {
        let (wake, _wr) = mpsc::channel::<()>(1);
        let (req, mut rx) = mpsc::channel::<UiRequest>(64);
        let seen = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let targets: std::sync::Arc<std::sync::Mutex<Vec<String>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen_t = seen.clone();
        let targets_t = targets.clone();
        std::thread::spawn(move || {
            let mut held = Vec::new();
            while let Some(msg) = rx.blocking_recv() {
                seen_t.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if stall {
                    held.push(msg); // held, never replied
                    continue;
                }
                if let UiRequest::Cmd { cmd, reply, .. } = msg {
                    if let drover_core::remote_agents_shared::Command::PaneRead { target, .. } =
                        &cmd
                    {
                        targets_t.lock().unwrap().push(target.clone());
                    }
                    let _ = reply.send(Ok(
                        drover_core::remote_agents_shared::CommandResult::PaneText {
                            text: "fresh".into(),
                        },
                    ));
                }
            }
        });
        let board = drover_core::board::shared();
        {
            let mut b = board.blocking_write();
            b.agents = vec![silent_host()];
        }
        // A UNIQUE store per test — a fixed temp path leaked state between
        // runs before (the "typed src lost a source" lesson).
        let store = std::env::temp_dir().join(format!("drover-freeze-{}.db", uuid::Uuid::new_v4()));
        let (job_tx, jobs) = std::sync::mpsc::channel::<JobDone>();
        let (send_tx, send_rx) = std::sync::mpsc::sync_channel::<SendJob>(SEND_QUEUE_CAP);
        // The real send worker here too: the no-park guards press keys on a
        // STALLING engine — the send must leave the handler, park the
        // WORKER (not the console), and still reach this wire.
        spawn_send_worker(req.clone(), send_rx, job_tx.clone());
        let (read_tx, read_rx) = std::sync::mpsc::sync_channel::<ReadJob>(READ_QUEUE_CAP);
        spawn_read_worker(req.clone(), read_rx, job_tx.clone());
        let ui = Ui {
            own_session: None,
            board,
            store: Arc::new(Store::load(store)),
            wake,
            locally_failed_mail: Vec::new(),
            locally_cancelled_wf: Vec::new(),
            req,
            job_tx,
            jobs,
            send_tx,
            read_tx,
            strip_host: Some("a1".into()), // silent_host()'s id — the wave-912 keyspace
            view: View::Screen,
            agent_idx: 0,
            sel_id: String::new(),
            sel_name: String::new(),
            panes,
            pane_idx: 0,
            pane_sel: None,
            pending_pane: None,
            fleet_search: None,
            screen: "the last screen we had".into(),
            scroll: 0,
            screen_h: 10,
            screen_w: 150,
            tree_h: 10,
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
            toasts: Vec::new(),
            notify_mode: crate::notify::NotifyMode::Off,
            term_caps: crate::notify::TermCaps::default(),
            notif_prev: None,
            cfg: drover_core::config::UiConfig::default(),
            scrollback: drover_core::config::DEFAULT_SCROLLBACK,
            poll_ticks: 1,
        };
        (ui, seen, targets)
    }

    #[test]
    fn refresh_screen_survives_a_silent_host_within_the_bg_budget() {
        let (mut ui, seen, _) = ui_on_engine(vec![pane_of("ra:0.0")], true);
        let t0 = std::time::Instant::now();
        ui.refresh_screen();
        let took = t0.elapsed();
        // Back within the bg budget (2 s) — not the 30 s user-path bound, and
        // definitely not the 60 s engine-side wire timeout.
        assert!(
            took < std::time::Duration::from_secs(5),
            "refresh_screen parked {took:?} on a silent host"
        );
        // Honest, too: no data arrived, the screen keeps its last snapshot.
        assert_eq!(ui.screen, "the last screen we had");
        assert_eq!(seen.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[test]
    fn peek_panes_paces_two_panes_per_pass_round_robin() {
        let panes: Vec<_> = (0..5).map(|i| pane_of(&format!("ra:{i}.0"))).collect();
        let (mut ui, _, targets) = ui_on_engine(panes, false);
        ui.view = View::Hosts; // in Screen the visible pane is read separately
        ui.peek_panes();
        // Wave 748: the peeks ENQUEUE — the two reads cross the wire from
        // the read worker a moment later. Wait for them (deadline, not a
        // sleep): the enqueue itself returns at once.
        let wait_for = |targets: &std::sync::Arc<std::sync::Mutex<Vec<String>>>, n: usize| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while std::time::Instant::now() < deadline {
                if targets.lock().unwrap().len() >= n {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!(
                "the reads never crossed the wire; targets={:?}",
                targets.lock().unwrap()
            );
        };
        wait_for(&targets, 2);
        assert_eq!(
            targets.lock().unwrap().as_slice(),
            ["ra:0.0".to_string(), "ra:1.0".to_string()],
            "one pass touches at most PEEK_PER_TICK panes"
        );
        ui.ticks = 3; // the round-robin base advances with the poll tick
        ui.peek_panes();
        wait_for(&targets, 4);
        assert_eq!(
            targets.lock().unwrap().as_slice(),
            ["ra:0.0", "ra:1.0", "ra:3.0", "ra:4.0"].map(std::string::ToString::to_string),
            "the next pass peeks the NEXT slice, not the same two"
        );
    }

    #[test]
    fn rescan_selected_toasts_instead_of_waiting_forever_on_a_gone_engine() {
        let (mut ui, _, _) = ui_on_engine(Vec::new(), false);
        // Swap in a dead request channel: the engine is gone.
        let (req, rr) = mpsc::channel::<UiRequest>(1);
        drop(rr);
        ui.req = req;
        ui.view = View::Hosts;
        let t0 = std::time::Instant::now();
        // The focused host — rescan() takes the host from the caller now.
        let host = ui.agent().expect("focused host");
        rescan(&mut ui, &host);
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(1),
            "a gone engine must fail instantly, not park the console"
        );
        assert!(
            ui.toasts.iter().any(|t| t.text.contains("engine is gone")),
            "says the engine is gone: {:?}",
            ui.toasts
        );
    }

    /// SEND-ONLY gate (wave 28 lead): `d` on a send-only peer must say so
    /// INSTANTLY — no request queued (the old path parked that agent's lane
    /// on a wire call that can never be answered, and the console sat out
    /// its 10 s bound for nothing).
    #[test]
    fn rescan_selected_fails_instantly_on_a_send_only_peer() {
        let (mut ui, _, _) = ui_on_engine(Vec::new(), false);
        {
            let mut b = ui.board.blocking_write();
            let mut drover = silent_host();
            drover.id = "d1".into();
            drover.name = "drover".into();
            drover.accepts_commands = false;
            drover.autonomous = false;
            b.agents = vec![drover];
        }
        ui.agent_idx = 0;
        ui.view = View::Hosts;
        let (req, mut rx) = mpsc::channel::<UiRequest>(4);
        ui.req = req;
        let t0 = std::time::Instant::now();
        // The focused host — rescan() takes the host from the caller now.
        let host = ui.agent().expect("focused host");
        rescan(&mut ui, &host);
        assert!(
            t0.elapsed() < std::time::Duration::from_millis(200),
            "the gate must answer instantly, took {:?}",
            t0.elapsed()
        );
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("send-only") && t.text.contains("drover")),
            "names the peer honestly: {:?}",
            ui.toasts
        );
        assert!(
            rx.try_recv().is_err(),
            "no rescan request was queued for a send-only peer"
        );
    }

    /// A queue-filling helper: a channel with ONE slot, already occupied by
    /// an unanswered request — the console's view of an engine stalled on a
    /// dead peer (BACKLOG #16). The receiver is kept alive: a closed
    /// channel is "engine gone", a FULL one is "engine busy".
    fn full_engine_queue() -> (
        mpsc::Sender<UiRequest>,
        mpsc::Receiver<UiRequest>,
        tokio::sync::oneshot::Receiver<
            std::result::Result<drover_core::remote_agents_shared::CommandResult, String>,
        >,
    ) {
        let (tx, rx) = mpsc::channel::<UiRequest>(1);
        let (msg, held) =
            UiRequest::cmd("a1", drover_core::remote_agents_shared::Command::PaneList);
        tx.try_send(msg).unwrap();
        (tx, rx, held)
    }

    #[test]
    fn refresh_screen_survives_a_full_request_queue() {
        // BACKLOG #16: the engine stalled on a dead-but-rostered peer and
        // stopped draining its request queue. Once full, the old
        // `blocking_send` parked the console thread FOREVER — dead screen,
        // keys queueing behind it. The bounded send drops the call at the
        // door: the screen keeps its last snapshot, the console stays live.
        let (mut ui, _, _) = ui_on_engine(vec![pane_of("ra:0.0")], false);
        let (full_tx, _full_rx, _held) = full_engine_queue();
        ui.req = full_tx;
        let t0 = std::time::Instant::now();
        ui.refresh_screen();
        let took = t0.elapsed();
        assert!(
            took < std::time::Duration::from_millis(200),
            "refresh_screen parked {took:?} on a full queue"
        );
        // Honest, too: no data arrived, the screen keeps its last snapshot.
        assert_eq!(ui.screen, "the last screen we had");
    }

    #[test]
    fn rescan_selected_on_a_full_queue_toasts_busy_instead_of_parking() {
        // The manual re-scan used to `blocking_send` into the stalled
        // engine's full queue — an infinite park of the same freeze class.
        // Now: instant "engine busy" toast, no scan queued behind the stall.
        let (mut ui, _, _) = ui_on_engine(Vec::new(), false);
        let (full_tx, mut full_rx, _held) = full_engine_queue();
        ui.req = full_tx;
        ui.view = View::Hosts;
        let t0 = std::time::Instant::now();
        // The focused host — rescan() takes the host from the caller now.
        let host = ui.agent().expect("focused host");
        rescan(&mut ui, &host);
        let took = t0.elapsed();
        assert!(
            took < std::time::Duration::from_millis(200),
            "rescan parked {took:?} on a full queue"
        );
        assert!(
            ui.toasts.iter().any(|t| t.text.contains("busy")),
            "says the engine is busy: {:?}",
            ui.toasts
        );
        // The re-scan itself was dropped at the door: the queue still holds
        // exactly the one pre-filled request.
        assert!(full_rx.try_recv().is_ok());
        assert!(full_rx.try_recv().is_err(), "no rescan was queued");
    }

    /// BACKLOG #16 + #15: a user verb (`m` model picker) against a stalled
    /// engine with a FULL queue — the picker opens instantly (loading), the
    /// worker's bounded send fails fast, and the error lands as a toast
    /// that CLOSES the picker. No dead modal, no parked console.
    #[test]
    fn model_picker_verb_on_a_full_queue_toasts_and_closes_fast() {
        let (mut ui, _, _) = ui_on_engine(Vec::new(), true);
        let agent = ui.agents()[0].clone();
        let (full_tx, _full_rx, _held) = full_engine_queue();
        ui.req = full_tx;
        let t0 = std::time::Instant::now();
        model_picker_for(
            &mut ui,
            &agent,
            drover_core::models::Detected {
                kind: AgentKind::Opencode,
                home: String::new(),
                config_root: String::new(),
                data_root: String::new(),
            },
        );
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(1),
            "the picker must open before any wire reply, took {:?}",
            t0.elapsed()
        );
        assert!(ui.modal.is_some(), "loading picker is up");
        // The worker fails on the bounded send almost immediately; drain
        // until the error lands (it closes the picker + toasts).
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while ui.modal.is_some() && std::time::Instant::now() < deadline {
            ui.drain_jobs();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            ui.modal.is_none(),
            "the busy error must close the picker, modal still: {:?}",
            ui.modal
        );
        assert!(
            ui.toasts.iter().any(|t| t.text.contains("busy")),
            "says the engine is busy: {:?}",
            ui.toasts
        );
    }

    /// BACKLOG #15: `m` is two wire reads (current model + live list); on a
    /// silent host they used to park the console for up to 60 s BEFORE the
    /// picker appeared. Now the picker opens immediately and the reads park
    /// a detached worker.
    #[test]
    fn model_picker_opens_instantly_on_a_silent_host() {
        let (mut ui, _, _) = ui_on_engine(Vec::new(), true);
        let agent = ui.agents()[0].clone();
        let t0 = std::time::Instant::now();
        model_picker_for(
            &mut ui,
            &agent,
            drover_core::models::Detected {
                kind: AgentKind::Opencode,
                home: String::new(),
                config_root: String::new(),
                data_root: String::new(),
            },
        );
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(1),
            "the picker must open before any wire reply, took {:?}",
            t0.elapsed()
        );
        match &ui.modal {
            Some(Modal::ModelPicker(crate::model_picker::ModelPickerState {
                job: Some(_),
                models,
                ..
            })) => assert!(models.is_empty(), "loading, not a fake list"),
            other => panic!("m must open the picker immediately, got {other:?}"),
        }
    }

    /// BACKLOG #15: `t` pulls the whole `TaskGet` over the wire; on a silent
    /// host it used to park the console for the full 30 s reply bound before
    /// the toast. Now the transcript modal opens immediately, loading.
    #[test]
    fn transcript_verb_opens_instantly_on_a_silent_host() {
        let (mut ui, _, _) = ui_on_engine(Vec::new(), true);
        let wf = drover_core::Workflow {
            id: "w1".into(),
            name: "w".into(),
            sources: vec![],
            join: drover_core::Join::All,
            dst_agent: "a1".into(), // the roster's silent host
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: "fired".into(),
            iterations: 1,
            fired_task: Some("t-1".into()),
            note: None,
            created_at: 0,
            state_changed_at: 0,
            wake_at: None,
            fired_task_status: None,
        };
        let t0 = std::time::Instant::now();
        open_task_transcript(&mut ui, &wf, None);
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(1),
            "the transcript must open before any wire reply, took {:?}",
            t0.elapsed()
        );
        match &ui.modal {
            Some(Modal::TaskTranscript {
                task: None,
                receipt: None,
                job: Some(_),
                ..
            }) => {}
            other => panic!("t must open the loading transcript, got {other:?}"),
        }
    }

    /// BACKLOG #15 (wave 23) → wave 745: direct-mode typing does not even
    /// take the 2 s bg budget in the HANDLER anymore — the keypress returns
    /// at once, the send worker parks on the reply bound off the console
    /// thread, and the ack (the toast + leaving direct) speaks in the drain.
    #[test]
    fn direct_typing_on_a_silent_host_costs_the_bg_budget() {
        let (mut ui, _, _) = ui_on_engine(vec![pane_of("ra:0.0")], true);
        ui.direct = true;
        ui.direct_buf = "echo hi".into();
        let t0 = std::time::Instant::now();
        ui.flush_direct();
        let took = t0.elapsed();
        assert!(
            took < std::time::Duration::from_millis(300),
            "the keypress parked {took:?} on a silent host"
        );
        // The ack speaks late: the worker rides out the full 2 s bound on
        // this STALLING engine — the console never did.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            ui.drain_jobs();
            if ui
                .toasts
                .iter()
                .any(|t| t.text.contains("direct:") && t.text.contains("no reply"))
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("direct:") && t.text.contains("no reply")),
            "says the host is not answering: {:?}",
            ui.toasts
        );
        assert!(!ui.direct, "a dead direct target leaves direct mode");
    }

    /// Wave 745, the keyboard-level guard: on a host that takes requests
    /// and never answers, TYPING keeps working — the burst flush, the key
    /// that flushed it, and a compose ⏎ all return in milliseconds (the
    /// old code parked 2 s per keypress, so a burst of keys queued seconds
    /// of freezes behind them), the sends still reach the wire, and the
    /// escape hatch (ctrl+t out of direct) answers instantly.
    #[test]
    fn a_silenced_host_never_parks_the_keyboard() {
        let (mut ui, seen, _) = ui_on_engine(vec![pane_of("ra:0.0")], true);
        let k = |code: KeyCode, mods: KeyModifiers| {
            let mut k = KeyEvent::new(code, mods);
            k.kind = KeyEventKind::Press;
            k
        };
        let board = ui.board.blocking_read().clone();
        ui.direct = true;
        // Two direct-mode keypresses: text, then the Enter that flushes it.
        let t0 = std::time::Instant::now();
        handle_key(&mut ui, &board, k(KeyCode::Char('l'), KeyModifiers::NONE)).unwrap();
        handle_key(&mut ui, &board, k(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        let typed = t0.elapsed();
        assert!(
            typed < std::time::Duration::from_millis(300),
            "two keypresses on a silenced host took {typed:?} — the keyboard parked"
        );
        // The sends rode the wire anyway (the worker took them; the engine
        // holds them forever — the seen counter is the proof of delivery).
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline
            && seen.load(std::sync::atomic::Ordering::SeqCst) < 1
        {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            seen.load(std::sync::atomic::Ordering::SeqCst) >= 1,
            "the send reached the wire despite the silence"
        );
        // The escape hatch answers instantly (it is checked BEFORE any
        // send path — the operator can always leave direct mode).
        let t1 = std::time::Instant::now();
        handle_key(
            &mut ui,
            &board,
            k(KeyCode::Char('t'), KeyModifiers::CONTROL),
        )
        .unwrap();
        assert!(!ui.direct, "ctrl+t still leaves direct");
        assert!(
            t1.elapsed() < std::time::Duration::from_millis(300),
            "the escape hatch parked: {:?}",
            t1.elapsed()
        );
        // Compose ⏎ is just as detached.
        ui.input.insert("echo hi");
        let t2 = std::time::Instant::now();
        handle_key(&mut ui, &board, k(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        assert!(
            t2.elapsed() < std::time::Duration::from_millis(300),
            "compose ⏎ parked on a silent host: {:?}",
            t2.elapsed()
        );
        assert!(ui.input.is_empty(), "the line left for the pane");
        // Re-entering direct is just as instant — ctrl+t's screen read is
        // a detached poll now (the old inline read parked 2 s per ctrl+t
        // on a silenced host).
        let t3 = std::time::Instant::now();
        handle_key(
            &mut ui,
            &board,
            k(KeyCode::Char('t'), KeyModifiers::CONTROL),
        )
        .unwrap();
        assert!(ui.direct, "ctrl+t re-enters direct");
        assert!(
            t3.elapsed() < std::time::Duration::from_millis(300),
            "ctrl+t parked on a silent host: {:?}",
            t3.elapsed()
        );
    }

    /// The tick's screen poll is detached (wave 745): on a HEALTHY host
    /// the fresh text lands via the drain; on a SILENCED host the poll
    /// neither parks the loop nor says a word — silence is no news, the
    /// last honest frame stands (the poll_panes rule).
    #[test]
    fn the_screen_poll_rides_the_worker_and_silence_is_no_news() {
        // Healthy: the poll reaches the wire and the text lands.
        let (mut ui, _seen, targets) = ui_on_engine(vec![pane_of("ra:0.0")], false);
        let t0 = std::time::Instant::now();
        ui.poll_screen_detached();
        assert!(
            t0.elapsed() < std::time::Duration::from_millis(300),
            "the poll parked: {:?}",
            t0.elapsed()
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while std::time::Instant::now() < deadline && ui.screen != "fresh" {
            ui.drain_jobs();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(ui.screen, "fresh", "the polled text lands on the screen");
        assert!(
            targets.lock().unwrap().iter().any(|t| t == "ra:0.0"),
            "the poll reached the wire: {:?}",
            targets.lock().unwrap()
        );
        assert!(ui.toasts.is_empty(), "a poll never talks: {:?}", ui.toasts);

        // Silenced: the same poll — instant return, no toast, the screen
        // keeps its last honest frame.
        let (mut ui, _, _) = ui_on_engine(vec![pane_of("ra:0.0")], true);
        let t0 = std::time::Instant::now();
        ui.poll_screen_detached();
        assert!(
            t0.elapsed() < std::time::Duration::from_millis(300),
            "the poll parked on a silent host: {:?}",
            t0.elapsed()
        );
        assert!(ui.toasts.is_empty(), "silence is no news: {:?}", ui.toasts);
        assert_eq!(
            ui.screen, "the last screen we had",
            "the last honest frame stands"
        );
    }
}

#[cfg(test)]
mod job_tests {
    //! BACKLOG #15: modal-opening user verbs (`m` model picker, `t`
    //! transcript) open IMMEDIATELY and fill from detached workers — a
    //! silent host delays the DATA, never the console. Guards here:
    //! only the modal that started a job gets filled (a closed modal is
    //! never resurrected — the invisible-modal bug class); loading keys
    //! are inert (no underflow on an empty list, no empty-model write);
    //! a silent host toasts and closes instead of leaving a dead modal.

    use super::*;

    /// A minimal Ui for drain/queue tests — no wire, no worker: jobs and
    /// sends are pushed (or enqueued) by hand and drained by hand, so the
    /// words are asserted deterministically.
    pub(crate) fn bare() -> Ui {
        let (wake, _wr) = mpsc::channel::<()>(1);
        let (req, _rr) = mpsc::channel::<UiRequest>(1);
        let (job_tx, jobs) = std::sync::mpsc::channel::<JobDone>();
        let (send_tx, _send_rx) = std::sync::mpsc::sync_channel::<SendJob>(SEND_QUEUE_CAP);
        let (read_tx, _read_rx) = std::sync::mpsc::sync_channel::<ReadJob>(READ_QUEUE_CAP);
        Ui {
            own_session: None,
            board: drover_core::board::shared(),
            store: Arc::new(Store::load(
                std::env::temp_dir().join(format!("drover-jobs-{}.db", uuid::Uuid::new_v4())),
            )),
            wake,
            locally_failed_mail: Vec::new(),
            locally_cancelled_wf: Vec::new(),
            req,
            job_tx,
            jobs,
            send_tx,
            read_tx,
            strip_host: None,
            view: View::Hosts,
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
            toasts: Vec::new(),
            notify_mode: crate::notify::NotifyMode::Off,
            term_caps: crate::notify::TermCaps::default(),
            notif_prev: None,
            cfg: drover_core::config::UiConfig::default(),
            scrollback: drover_core::config::DEFAULT_SCROLLBACK,
            poll_ticks: 1,
        }
    }

    fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        let mut k = KeyEvent::new(code, mods);
        k.kind = KeyEventKind::Press;
        k
    }

    fn loading_picker(job: u64) -> Modal {
        Modal::ModelPicker(crate::model_picker::ModelPickerState {
            agent: "a1".into(),
            kind: AgentKind::Opencode,
            models: Vec::new(),
            current: None,
            cursor: 0,
            job: Some(job),
            query: crate::text_editor::TextEditor::new("", false),
            typing: false,
            win: 0,
        })
    }

    fn loading_transcript(job: u64) -> Modal {
        Modal::TaskTranscript {
            verify: Vec::new(),
            wf_id: None,
            verify_ts: 0,
            wf_name: "w".into(),
            agent: "a1".into(),
            task: None,
            scroll: 0,
            hx: 0,
            receipt: None,
            job: Some(job),
            restore: None,
        }
    }

    fn sample_task() -> drover_core::remote_agents_shared::AutonomousTask {
        drover_core::remote_agents_shared::AutonomousTask {
            id: "t-1".into(),
            initiator: None,
            prompt: "p".into(),
            status: drover_core::remote_agents_shared::TaskStatus::Done,
            result: None,
            error: None,
            created_at: 0,
            started_at: None,
            finished_at: None,
            exit_code: None,
        }
    }

    #[test]
    fn model_picker_fills_from_its_job_and_points_at_the_current_model() {
        let mut ui = bare();
        ui.modal = Some(loading_picker(7));
        ui.job_tx
            .send(JobDone::Models {
                job: 7,
                current: Some("o/y".into()),
                list: vec!["o/x".into(), "o/y".into()],
                err: None,
            })
            .unwrap();
        ui.drain_jobs();
        match &ui.modal {
            Some(Modal::ModelPicker(crate::model_picker::ModelPickerState {
                models,
                current,
                cursor,
                job,
                ..
            })) => {
                assert_eq!(models, &vec!["o/x".to_string(), "o/y".to_string()]);
                assert_eq!(current.as_deref(), Some("o/y"));
                assert_eq!(*cursor, 1, "the cursor lands on the current model");
                assert!(job.is_none(), "job done — the loading state must clear");
            }
            other => panic!("the picker must stay a picker, got {other:?}"),
        }
    }

    #[test]
    fn an_empty_list_swaps_the_loading_picker_into_the_free_text_form() {
        // A host that answered but has no model list (CLI without one):
        // the free-text form, prefilled with the current model.
        let mut ui = bare();
        ui.modal = Some(loading_picker(7));
        ui.job_tx
            .send(JobDone::Models {
                job: 7,
                current: Some("keep".into()),
                list: Vec::new(),
                err: None,
            })
            .unwrap();
        ui.drain_jobs();
        assert!(
            matches!(&ui.modal, Some(Modal::ModelForm { .. })),
            "empty live list → free-text form, got {:?}",
            ui.modal
        );
    }

    #[test]
    fn a_silent_host_toasts_and_closes_the_loading_picker() {
        // The inspect probe never answered: the picker must not linger as a
        // dead modal, and the free-text fallback must NOT appear (that
        // would look like the verb worked).
        let mut ui = bare();
        ui.modal = Some(loading_picker(7));
        ui.job_tx
            .send(JobDone::Models {
                job: 7,
                current: None,
                list: Vec::new(),
                err: Some("no reply within 30000ms — peer silent, call abandoned".into()),
            })
            .unwrap();
        ui.drain_jobs();
        assert!(ui.modal.is_none(), "a silent host closes the picker");
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("models: no reply")),
            "the toast names the silent host: {:?}",
            ui.toasts
        );
    }

    #[test]
    fn a_result_for_a_closed_or_newer_modal_is_dropped() {
        // The picker was esc'd before the reply landed: the result must not
        // resurrect anything (the invisible-modal bug class).
        let mut ui = bare();
        ui.job_tx
            .send(JobDone::Models {
                job: 7,
                current: None,
                list: vec!["o/x".into()],
                err: None,
            })
            .unwrap();
        ui.drain_jobs();
        assert!(ui.modal.is_none(), "closed modal stays closed");

        // A NEWER picker (fresh job id) must not be filled by the stale job.
        ui.modal = Some(loading_picker(8));
        ui.job_tx
            .send(JobDone::Models {
                job: 7,
                current: None,
                list: vec!["o/x".into()],
                err: None,
            })
            .unwrap();
        ui.drain_jobs();
        match &ui.modal {
            Some(Modal::ModelPicker(crate::model_picker::ModelPickerState {
                models, job, ..
            })) => {
                assert!(models.is_empty(), "stale result dropped");
                assert_eq!(*job, Some(8), "still loading its OWN job");
            }
            other => panic!("got {other:?}"),
        }
    }

    #[test]
    fn loading_picker_keys_are_inert_no_panic_no_write() {
        // j/k over an EMPTY list used to underflow usize in the j arm
        // (`(c + 1).min(n - 1)` with n == 0); a typed char must not move a
        // cursor over nothing. None of it may reach set_model — its wire
        // call on this dead channel would park 30 s, and this test
        // timing out IS the regression.
        let mut ui = bare();
        ui.modal = Some(loading_picker(9));
        let board = drover_core::board::shared();
        let b = board.blocking_read().clone();
        let t0 = std::time::Instant::now();
        for c in ['j', 'k', 'a', 'x'] {
            let m = ui.modal.clone().unwrap();
            modal_key(&mut ui, &b, m, &key(KeyCode::Char(c), KeyModifiers::NONE)).unwrap();
        }
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(1),
            "loading keys answer instantly, took {:?}",
            t0.elapsed()
        );
        match &ui.modal {
            Some(Modal::ModelPicker(crate::model_picker::ModelPickerState {
                models, job, ..
            })) => {
                assert!(
                    models.is_empty() && job.is_some(),
                    "still loading, untouched"
                );
            }
            other => panic!("got {other:?}"),
        }
    }

    #[test]
    fn enter_while_loading_closes_without_writing() {
        // Enter on a loading picker closes it — there is nothing to pick,
        // so nothing may be written to the host's config.
        let mut ui = bare();
        ui.modal = Some(loading_picker(9));
        let board = drover_core::board::shared();
        let b = board.blocking_read().clone();
        let t0 = std::time::Instant::now();
        let m = ui.modal.clone().unwrap();
        modal_key(&mut ui, &b, m, &key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(1),
            "Enter while loading must not reach the wire, took {:?}",
            t0.elapsed()
        );
        assert!(ui.modal.is_none(), "Enter closes the loading picker");
    }

    #[test]
    fn fill_task_delivers_the_task_and_keeps_the_scroll_position() {
        let mut ui = bare();
        ui.modal = Some(Modal::TaskTranscript {
            verify: Vec::new(),
            wf_id: None,
            verify_ts: 0,
            wf_name: "w".into(),
            agent: "a1".into(),
            task: None,
            scroll: 5,
            hx: 1,
            receipt: None,
            job: Some(3),
            restore: None,
        });
        ui.job_tx
            .send(JobDone::Task {
                job: 3,
                task: Ok(Some(sample_task())),
            })
            .unwrap();
        ui.drain_jobs();
        match &ui.modal {
            Some(Modal::TaskTranscript {
                verify: _,
                task,
                job,
                scroll,
                hx,
                ..
            }) => {
                assert_eq!(task.as_ref().map(|t| t.id.as_str()), Some("t-1"));
                assert!(job.is_none(), "loading done");
                assert_eq!(
                    (*scroll, *hx),
                    (5, 1),
                    "the user's scroll survives the fill"
                );
            }
            other => panic!("got {other:?}"),
        }
    }

    #[test]
    fn fill_task_keeps_a_receipt_modal_open_when_the_host_forgot_the_task() {
        // Wave 771: a resume transcript (receipt present) stays open and
        // shows the store's receipt; a BOARD transcript (receipt: None)
        // closes with the not-found toast, as before.
        let mut ui = bare();
        ui.modal = Some(Modal::TaskTranscript {
            verify: Vec::new(),
            wf_id: None,
            verify_ts: 0,
            wf_name: "Echo w771".into(),
            agent: "a1".into(),
            task: None,
            scroll: 0,
            hx: 0,
            receipt: Some("resumed \"Echo w771\" on a1 — done\nalive-again".into()),
            job: Some(3),
            restore: None,
        });
        ui.job_tx
            .send(JobDone::Task {
                job: 3,
                task: Ok(None),
            })
            .unwrap();
        ui.drain_jobs();
        match &ui.modal {
            Some(Modal::TaskTranscript {
                task, job, receipt, ..
            }) => {
                assert!(task.is_none() && job.is_none(), "filled, no longer loading");
                assert!(
                    receipt.is_some(),
                    "the receipt rides for the render's fallback"
                );
            }
            other => panic!("the receipt modal must stay open, got {other:?}"),
        }
        assert!(
            !ui.toasts
                .iter()
                .any(|t| t.text().contains("task not found")),
            "the receipt IS the answer — no dead-end toast"
        );
        // The board path: no receipt → close + toast (unchanged).
        let mut ui = bare();
        ui.modal = Some(loading_transcript(3));
        ui.job_tx
            .send(JobDone::Task {
                job: 3,
                task: Ok(None),
            })
            .unwrap();
        ui.drain_jobs();
        assert!(ui.modal.is_none(), "the board transcript closes");
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("task not found")),
            "the honest not-found toast stays"
        );
    }

    #[test]
    fn fill_task_closes_with_a_not_found_or_wire_error_toast() {
        // Task gone (host restarted): toast + close.
        let mut ui = bare();
        ui.modal = Some(loading_transcript(3));
        ui.job_tx
            .send(JobDone::Task {
                job: 3,
                task: Ok(None),
            })
            .unwrap();
        ui.drain_jobs();
        assert!(ui.modal.is_none(), "not-found closes the transcript");
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("task not found on a1")),
            "the toast says which host: {:?}",
            ui.toasts
        );

        // Wire failure (silent host): toast + close.
        let mut ui = bare();
        ui.modal = Some(loading_transcript(4));
        ui.job_tx
            .send(JobDone::Task {
                job: 4,
                task: Err("no reply within 30000ms — peer silent, call abandoned".into()),
            })
            .unwrap();
        ui.drain_jobs();
        assert!(ui.modal.is_none(), "a wire error closes the transcript");
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("transcript: no reply")),
            "the toast names the silent host: {:?}",
            ui.toasts
        );
    }

    // === wave 745: detached sends speak from the drain, with the verb's
    // === own words — the words are pinned here so a refactor cannot
    // === quietly rename what the operator reads.

    fn sent_failure(kind: SendKind) -> JobDone {
        JobDone::Sent {
            kind,
            agent: "local".into(),
            result: Err("no reply within 2000ms — peer silent, call abandoned".into()),
            screen: None,
        }
    }

    /// Every verb's failure keeps its own prefix and its own side effects
    /// (what the inline handler did, now one frame later): direct keys and
    /// pastes leave direct mode, compose and kill do not.
    #[test]
    fn each_send_verb_speaks_its_own_failure_words() {
        let mut ui = bare();
        ui.direct = true;
        ui.job_tx.send(sent_failure(SendKind::Direct)).unwrap();
        ui.drain_jobs();
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("direct: no reply within 2000ms")),
            "the direct prefix: {:?}",
            ui.toasts
        );
        assert!(!ui.direct, "a failed flush leaves direct mode");

        ui.direct = true;
        ui.job_tx.send(sent_failure(SendKind::DirectPaste)).unwrap();
        ui.drain_jobs();
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("paste: no reply within 2000ms")),
            "the paste prefix: {:?}",
            ui.toasts
        );
        assert!(!ui.direct, "a failed paste leaves direct mode");

        ui.direct = true;
        ui.job_tx
            .send(sent_failure(SendKind::Compose {
                target: "ra:test.0".into(),
                history: 0,
            }))
            .unwrap();
        ui.drain_jobs();
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("send: no reply within 2000ms")),
            "the compose prefix: {:?}",
            ui.toasts
        );
        assert!(ui.direct, "compose mode survives a failed ⏎");

        ui.job_tx
            .send(sent_failure(SendKind::KillPane {
                agent: "local".into(),
                target: "ra:shell.0".into(),
            }))
            .unwrap();
        ui.drain_jobs();
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("kill pane: no reply within 2000ms")),
            "the kill prefix: {:?}",
            ui.toasts
        );
    }

    /// The kill's ACK: the success toast names the pane and the host, and
    /// the strip/screen refresh follows (what `do_action` did inline).
    #[test]
    fn the_kill_ack_toasts_and_refreshes() {
        let mut ui = bare();
        ui.job_tx
            .send(JobDone::Sent {
                kind: SendKind::KillPane {
                    agent: "local".into(),
                    target: "ra:shell.0".into(),
                },
                agent: "local".into(),
                result: Ok(drover_core::remote_agents_shared::CommandResult::Ok),
                screen: None,
            })
            .unwrap();
        ui.drain_jobs();
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text == "killed ra:shell.0 on local"),
            "the ack toast: {:?}",
            ui.toasts
        );
    }

    /// The compose echo (the worker's post-ack read) lands on the screen
    /// while the operator is still on that pane — and is NOT hung under
    /// another agent's header after a switch during the reply bound (the
    /// stale-screen bug class). Wave 749: the echo's history window must
    /// also still MATCH the surface's current want — an echo of a scrolled
    /// read landing after a snap-back drops (the history-window guard).
    #[test]
    fn the_compose_echo_lands_only_while_still_on_the_pane() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        ui.job_tx
            .send(JobDone::Sent {
                kind: SendKind::Compose {
                    target: "ra:test.0".into(),
                    history: 0,
                },
                agent: "local".into(),
                result: Ok(drover_core::remote_agents_shared::CommandResult::Ok),
                screen: Some(("ra:test.0".into(), 0, "ECHO".into())),
            })
            .unwrap();
        ui.drain_jobs();
        assert_eq!(ui.screen, "ECHO", "the echo is the screen");
        assert_eq!(ui.history, 0, "the echo's history window applies");

        // The operator switched agents during the bound: the late echo of
        // the OLD pane must not replace the NEW agent's screen.
        {
            let mut b = ui.board.blocking_write();
            let mut second = crate::ui::direct_mode_tests::agent("other");
            second.id = "id-other".into();
            b.agents.push(second);
        }
        ui.agent_idx = 1;
        ui.screen = "the other agent's screen".into();
        ui.job_tx
            .send(JobDone::Sent {
                kind: SendKind::Compose {
                    target: "ra:test.0".into(),
                    history: 0,
                },
                agent: "local".into(),
                result: Ok(drover_core::remote_agents_shared::CommandResult::Ok),
                screen: Some(("ra:test.0".into(), 0, "STALE".into())),
            })
            .unwrap();
        ui.drain_jobs();
        assert_eq!(
            ui.screen, "the other agent's screen",
            "a late echo never hangs under another agent's header"
        );
        // Wave 749, the history-window guard: back on the pane (live), an
        // echo of a SCROLLED read (history 400) drops — history text must
        // not hang under the live cursor.
        ui.agent_idx = 0;
        ui.screen = "live frame".into();
        ui.job_tx
            .send(JobDone::Sent {
                kind: SendKind::Compose {
                    target: "ra:test.0".into(),
                    history: drover_core::config::DEFAULT_SCROLLBACK,
                },
                agent: "local".into(),
                result: Ok(drover_core::remote_agents_shared::CommandResult::Ok),
                screen: Some((
                    "ra:test.0".into(),
                    drover_core::config::DEFAULT_SCROLLBACK,
                    "STALE SCROLLED".into(),
                )),
            })
            .unwrap();
        ui.drain_jobs();
        assert_eq!(ui.screen, "live frame", "the mismatched window drops");
    }

    /// The withdraw's drain-driven half: the wave-744 honesty survives the
    /// detach — the outcome words, the journal record, the row flip, the
    /// local-hold (the board must not clobber the ✗ back). A closed inbox
    /// keeps everything but the row flip — the modal is not resurrected.
    #[test]
    fn the_withdraw_speaks_late_and_still_honest() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let env = ui.store.queue_envelope("local", "w745", "p", "me").unwrap();
        ui.store
            .set_envelope_failed(&env.id, "withdrawn by operator")
            .unwrap();
        let mut row = env.clone();
        row.state = "delivered".into();
        row.task_id = Some("task-745".into());
        ui.modal = Some(Modal::Inbox {
            mail: vec![row],
            cursor: 0,
            query: crate::text_editor::TextEditor::default(),
            typing: false,
        });
        // The PRESS side of the contract (the store write above is its
        // doing): membership of the quiet set is taken at the press —
        // the board's delivered → failed transition rides the wake and
        // must stay quiet while this test drives only the LATE drain
        // (the 961 split: press = membership + store, drain = verdict).
        ui.locally_failed_mail.push(env.id.clone());
        ui.job_tx
            .send(sent_failure(SendKind::Withdraw {
                task: "task-745".into(),
                host: "local".into(),
                envelope: env.id.clone(),
            }))
            .unwrap();
        ui.drain_jobs();
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("the cancel did not land")
                    && t.text.contains("no reply within 2000ms")),
            "the wave-744 words ride the drain: {:?}",
            ui.toasts
        );
        assert!(
            ui.locally_failed_mail.contains(&env.id),
            "the flip is locally held against the stale board"
        );
        match &ui.modal {
            Some(Modal::Inbox { mail, .. }) => {
                assert_eq!(mail[0].state, "failed", "the open row shows ✗");
            }
            other => panic!("the inbox stays open, got {other:?}"),
        }
        // The journal carries the evidence, verbatim host and reason.
        let lines = ui.store.envelopes().unwrap();
        assert!(
            lines.iter().any(|e| e.id == env.id),
            "the row is in the store"
        );
        // A CLOSED inbox: the flip holds, no modal comes back.
        let mut ui2 = bare();
        // The press (offscreen) took the quiet-set membership; it lives
        // on the Ui, not in the modal — closing the inbox does not spend
        // it, and the drain only speaks the verdict (the 961 split).
        ui2.locally_failed_mail.push("e-closed".into());
        ui2.job_tx
            .send(sent_failure(SendKind::Withdraw {
                task: "task-746".into(),
                host: "local".into(),
                envelope: "e-closed".into(),
            }))
            .unwrap();
        ui2.drain_jobs();
        assert!(
            ui2.toasts.iter().any(|t| t.text.contains("did not land")),
            "the words speak regardless: {:?}",
            ui2.toasts
        );
        assert!(ui2.modal.is_none(), "no modal is resurrected");
        assert!(ui2.locally_failed_mail.contains(&"e-closed".to_string()));
    }

    /// The 961 wiring pin: the EMITTER passes the quiet set. The press
    /// (the real `x`, through the dispatcher) joins `locally_failed_mail`;
    /// the board's caught-up `failed` must arrive SILENT in
    /// note_envelopes — while a failure the console only watched stays
    /// loud. Dropping the pass-through resurrects the ghost toast
    /// (`mail → … FAILED` stacked over the withdraw verdict); this pin
    /// falls exactly there.
    #[test]
    fn the_emitter_quiets_the_withdraws_lifecycle_transition() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let queued = ui
            .store
            .queue_envelope("nosuchhost", "ghostw", "sits queued", "me")
            .unwrap();
        let board = drover_core::board::shared();
        {
            board.blocking_write().envelopes = vec![queued.clone()];
        }
        // First sight: silent (the boot-quiet contract).
        ui.note_envelopes(&board.blocking_read());
        assert!(
            !ui.toasts.iter().any(|t| t.text.contains("FAILED")),
            "a first-sight letter never toasts: {:?}",
            ui.toasts
        );
        // The REAL press through the dispatcher.
        ui.modal = Some(Modal::Inbox {
            mail: vec![queued.clone()],
            cursor: 0,
            query: crate::text_editor::TextEditor::default(),
            typing: false,
        });
        let snap = board.blocking_read().clone();
        crate::ui::handle_key(&mut ui, &snap, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
        assert!(
            ui.locally_failed_mail.contains(&queued.id),
            "the press joined the quiet set"
        );
        // The board catches up (the wake made the tick fast): the
        // emitter must NOT speak the ghost.
        {
            let mut failed = queued.clone();
            failed.state = "failed".into();
            board.blocking_write().envelopes = vec![failed];
        }
        ui.note_envelopes(&board.blocking_read());
        assert!(
            !ui.toasts.iter().any(|t| t.text.contains("FAILED")),
            "our own recall is not a failure: {:?}",
            ui.toasts
        );
        // The honest audit lives: a letter the console only WATCHED
        // (delivered, then failed — no withdraw) still toasts loudly.
        let mut watched = ui
            .store
            .queue_envelope("otherhost", "watched", "not mine", "me")
            .unwrap();
        watched.state = "delivered".into();
        {
            board.blocking_write().envelopes = vec![watched.clone()];
        }
        ui.note_envelopes(&board.blocking_read());
        let mut watched_failed = watched;
        watched_failed.state = "failed".into();
        {
            board.blocking_write().envelopes = vec![watched_failed];
        }
        ui.note_envelopes(&board.blocking_read());
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("mail → otherhost FAILED")),
            "a failure we did not cause stays loud: {:?}",
            ui.toasts
        );
    }

    /// The workflow factory for the 962 pins: a live `armed` row, the
    /// shape the board carries (the 845 factory's fields).
    fn wf962(state: &str) -> drover_core::Workflow {
        drover_core::Workflow {
            id: "wf-962".into(),
            name: "w962".into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: state.into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: 1,
            state_changed_at: 1,
            wake_at: None,
            fired_task_status: None,
        }
    }

    /// The 962 wiring pin (the 961 emitter pin's twin, workflows carrier):
    /// the REAL cancel press (board `x` → confirm `y`, through
    /// handle_key) joins `locally_cancelled_wf`; the board's caught-up
    /// `ended:cancelled` must arrive SILENT in note_changes — while a
    /// cancel the console only WATCHED (a CLI twin's store write riding
    /// the same board) stays loud. Dropping the quiet check resurrects
    /// the red ghost (`{name} ended: cancelled` stacked over the press's
    /// `cancelled {name}` — the 961 ghost class on this carrier); this
    /// pin falls exactly there.
    #[test]
    fn the_confirm_quiets_the_cancels_board_catchup() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        ui.store.insert(&wf962("armed")).unwrap();
        let board = drover_core::board::shared();
        {
            board.blocking_write().workflows = vec![wf962("armed")];
        }
        // First snapshot seeds silently (history is not news).
        ui.note_changes(&board.blocking_read());
        assert!(
            !ui.toasts.iter().any(|t| t.text.contains("ended")),
            "the seed never toasts: {:?}",
            ui.toasts
        );
        // The REAL press: `x` on the board row opens the confirm, `y`
        // cancels in the store.
        ui.view = View::Workflows;
        let snap = board.blocking_read().clone();
        crate::ui::handle_key(&mut ui, &snap, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
        match &ui.modal {
            Some(Modal::Confirm { question, .. }) => assert!(
                question.contains("cancel workflow 'w962'?"),
                "x on an active row asks: {question}"
            ),
            other => panic!("x on an active row confirms, got {other:?}"),
        }
        let snap = board.blocking_read().clone();
        crate::ui::handle_key(&mut ui, &snap, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
        assert!(
            ui.toasts.iter().any(|t| t.text.contains("cancelled w962")),
            "the press speaks its verdict: {:?}",
            ui.toasts
        );
        assert!(
            ui.locally_cancelled_wf.contains(&"wf-962".to_string()),
            "the press joined the quiet set"
        );
        // The board catches up (the wake made the tick fast): the
        // emitter must NOT speak the ghost.
        {
            board.blocking_write().workflows = vec![wf962("ended:cancelled")];
        }
        ui.note_changes(&board.blocking_read());
        assert!(
            !ui.toasts
                .iter()
                .any(|t| t.text.contains("ended: cancelled")),
            "our own cancel is not news: {:?}",
            ui.toasts
        );
        // The honest audit lives: a cancel the console only WATCHED (the
        // CLI twin: its own store, its own hand) is not in the set — the
        // ending still toasts loudly.
        let mut watched = wf962("armed");
        watched.id = "wf-962w".into();
        watched.name = "w962w".into();
        ui.store.insert(&watched).unwrap();
        {
            board.blocking_write().workflows = vec![wf962("ended:cancelled"), watched.clone()];
        }
        ui.note_changes(&board.blocking_read()); // new row seeds silently
        let mut watched_ended = watched;
        watched_ended.state = "ended:cancelled".into();
        {
            board.blocking_write().workflows = vec![wf962("ended:cancelled"), watched_ended];
        }
        ui.note_changes(&board.blocking_read());
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("w962w ended: cancelled")),
            "a cancel we did not cause stays loud: {:?}",
            ui.toasts
        );
    }

    /// The stale window (the 961 first-fix lesson, workflows carrier):
    /// between the press and the tick the console keeps reading the
    /// PRE-cancel board (the row still `armed`) — such frames must NOT
    /// spend the quiet id; the caught-up frame is quieted BY THE SET,
    /// and only then is the id spent (no leak).
    #[test]
    fn the_quiet_set_survives_the_stale_frames_between_press_and_tick() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        ui.store.insert(&wf962("armed")).unwrap();
        let board = drover_core::board::shared();
        {
            board.blocking_write().workflows = vec![wf962("armed")];
        }
        ui.note_changes(&board.blocking_read()); // seed
        ui.view = View::Workflows;
        let snap = board.blocking_read().clone();
        crate::ui::handle_key(&mut ui, &snap, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
        let snap = board.blocking_read().clone();
        crate::ui::handle_key(&mut ui, &snap, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
        assert!(ui.locally_cancelled_wf.contains(&"wf-962".to_string()));
        // The stale frames (the publish has not caught up): no
        // transition, no spend — the set holds the knowledge.
        ui.note_changes(&board.blocking_read());
        assert!(
            ui.locally_cancelled_wf.contains(&"wf-962".to_string()),
            "a stale frame must not spend the quiet id"
        );
        // The caught-up frame: quieted BY THE SET, then spent.
        {
            board.blocking_write().workflows = vec![wf962("ended:cancelled")];
        }
        ui.note_changes(&board.blocking_read());
        assert!(
            !ui.toasts
                .iter()
                .any(|t| t.text.contains("ended: cancelled")),
            "the catch-up is quiet: {:?}",
            ui.toasts
        );
        assert!(
            ui.locally_cancelled_wf.is_empty(),
            "the board agreed — the id is spent (no leak)"
        );
    }

    /// The audit lives past the set: after the board agreed (the id
    /// spent), the engine's own newest-wins re-ending
    /// (`ended:cancelled` → `ended:done`, its race between engine paths)
    /// speaks again — the operator must hear a workflow they cancelled
    /// actually complete.
    #[test]
    fn a_reending_after_the_board_agreed_speaks_again() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        ui.store.insert(&wf962("armed")).unwrap();
        let board = drover_core::board::shared();
        {
            board.blocking_write().workflows = vec![wf962("armed")];
        }
        ui.note_changes(&board.blocking_read()); // seed
        ui.view = View::Workflows;
        let snap = board.blocking_read().clone();
        crate::ui::handle_key(&mut ui, &snap, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
        let snap = board.blocking_read().clone();
        crate::ui::handle_key(&mut ui, &snap, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
        {
            board.blocking_write().workflows = vec![wf962("ended:cancelled")];
        }
        ui.note_changes(&board.blocking_read()); // quiet + spent
        assert!(ui.locally_cancelled_wf.is_empty(), "the id is spent");
        // The re-ending (the engine's own ending wins over the cancel):
        let mut done = wf962("ended:done");
        done.note = Some("follow-up done: ok".into());
        {
            board.blocking_write().workflows = vec![done];
        }
        ui.note_changes(&board.blocking_read());
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("w962 ended: done")),
            "a re-ending after the board agreed is news again: {:?}",
            ui.toasts
        );
    }

    /// A host that stopped answering fills the bounded queue: the next
    /// send refuses at the DOOR with an honest toast (the wave-24
    /// send-side honesty), instead of piling up unbounded. A queue whose
    /// worker is GONE refuses just as loudly — feedback never hides a
    /// fault.
    #[test]
    fn a_full_send_queue_refuses_and_says_so() {
        let cmd = || drover_core::remote_agents_shared::Command::PaneSend {
            target: "ra:test.0".into(),
            text: "x".into(),
            enter: false,
            keys: None,
        };
        // bare()'s queue has no live worker: the disconnected refusal.
        let mut ui = bare();
        ui.direct = true;
        ui.send_detached("local", SendKind::Direct, cmd());
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("direct:") && t.text.contains("the send worker is gone")),
            "a dead worker is heard: {:?}",
            ui.toasts
        );
        assert!(!ui.direct, "a refused send leaves direct mode");

        // A LIVE bounded queue with no consumer: SEND_QUEUE_CAP sends land
        // quietly, the next one refuses at the door.
        let mut ui = bare();
        ui.direct = true;
        let (tx, rx) = std::sync::mpsc::sync_channel::<SendJob>(SEND_QUEUE_CAP);
        ui.send_tx = tx;
        std::mem::forget(rx); // nobody consumes: the queue really fills
        for _ in 0..SEND_QUEUE_CAP {
            ui.send_detached("local", SendKind::Direct, cmd());
        }
        assert!(
            ui.toasts.is_empty(),
            "the queue took every send quietly: {:?}",
            ui.toasts
        );
        ui.send_detached("local", SendKind::Direct, cmd());
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("direct:") && t.text.contains("send queue is full")),
            "the refusal is honest: {:?}",
            ui.toasts
        );
        assert!(!ui.direct, "a refused send leaves direct mode");
    }
}

#[cfg(test)]
mod wf_detail_tests {

    /// P2 parity: a timed workflow's contract shows WHEN it fires — the
    /// deadline is part of the contract the operator armed.
    #[test]
    fn wf_detail_shows_the_wake_deadline() {
        let now = drover_core::now_ms();
        let mut w = drover_core::workflow::Workflow {
            id: "w".into(),
            name: "timed".into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: "armed".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: now,
            state_changed_at: now,
            wake_at: Some(now + 120_000),
            fired_task_status: None,
        };
        let board = drover_core::board::shared();
        {
            let mut b = board.blocking_write();
            b.updated_at = now;
        }
        let text = crate::detail::wf_detail(&w, &board.blocking_read()).to_string();
        assert!(
            text.contains("wake    fires in"),
            "the deadline is in the contract: {text}"
        );
        // A passed deadline says "now", not a negative nonsense.
        w.wake_at = Some(now - 5_000);
        let text = crate::detail::wf_detail(&w, &board.blocking_read()).to_string();
        assert!(
            text.contains("wake    fires now"),
            "passed deadline: {text}"
        );
        // No wake → no wake line at all.
        w.wake_at = None;
        let text = crate::detail::wf_detail(&w, &board.blocking_read()).to_string();
        assert!(!text.contains("wake    "), "no timer, no line: {text}");
    }

    /// The wave-735 live find: an `ended:done` contract still wore the
    /// countdown "wake fires now" (nothing will fire anymore — the deadline
    /// is history) and the red "human approval required" the human had
    /// released long ago. A dead contract advertises no live requirements.
    #[test]
    fn a_dead_contract_does_not_advertise_live_requirements() {
        let now = drover_core::now_ms();
        let w = drover_core::workflow::Workflow {
            id: "w".into(),
            name: "spent".into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: true,
            state: "ended:done".into(),
            iterations: 1,
            fired_task: None,
            note: Some("follow-up done: ok".into()),
            created_at: now,
            state_changed_at: now,
            wake_at: Some(now - 60_000),
            fired_task_status: None,
        };
        let board = drover_core::board::shared();
        {
            let mut b = board.blocking_write();
            b.updated_at = now;
        }
        let text = crate::detail::wf_detail(&w, &board.blocking_read()).to_string();
        assert!(
            !text.contains("wake    "),
            "a dead timer is not a countdown: {text}"
        );
        assert!(
            !text.contains("approval required"),
            "nothing is required on a corpse: {text}"
        );
        assert!(
            text.contains("gate    released by a human"),
            "only an approval dispatches — the gate speaks the past: {text}"
        );
    }

    /// Parked behind a gate the contract stays loud — and honest about the
    /// wake: the deadline is due ("fires now") and the gate is what holds it.
    #[test]
    fn a_parked_gated_contract_stays_loud() {
        let now = drover_core::now_ms();
        let w = drover_core::workflow::Workflow {
            id: "w".into(),
            name: "held".into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: true,
            state: "needs_human:no sources — the join is vacuously met: approve to dispatch".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: now,
            state_changed_at: now,
            wake_at: Some(now - 5_000),
            fired_task_status: None,
        };
        let board = drover_core::board::shared();
        {
            let mut b = board.blocking_write();
            b.updated_at = now;
        }
        let text = crate::detail::wf_detail(&w, &board.blocking_read()).to_string();
        assert!(
            text.contains("gate    human approval required"),
            "the gate is the loud truth while parked: {text}"
        );
        assert!(
            text.contains("wake    fires now"),
            "a due wake says now — held by the gate, not by the timer: {text}"
        );
    }

    /// A cancelled contract's gate is neither pending nor released — the
    /// human never approved (cancel from the park) or the release is moot
    /// (cancel mid-run); the honest line is that the gate died with it.
    #[test]
    fn a_cancelled_gate_neither_requires_nor_claims_release() {
        let now = drover_core::now_ms();
        let w = drover_core::workflow::Workflow {
            id: "w".into(),
            name: "axed".into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: true,
            state: "ended:cancelled".into(),
            iterations: 0,
            fired_task: None,
            note: Some("cancelled by operator".into()),
            created_at: now,
            state_changed_at: now,
            wake_at: Some(now + 60_000),
            fired_task_status: None,
        };
        let board = drover_core::board::shared();
        {
            let mut b = board.blocking_write();
            b.updated_at = now;
        }
        let text = crate::detail::wf_detail(&w, &board.blocking_read()).to_string();
        assert!(
            !text.contains("approval required") && !text.contains("released by a human"),
            "cancelled claims neither: {text}"
        );
        assert!(
            text.contains("gate    cancelled with the workflow"),
            "the gate died with the workflow: {text}"
        );
        assert!(
            !text.contains("wake    "),
            "a cancelled contract fires never — no countdown: {text}"
        );
    }

    /// The wave-735 live find, healed: the contract of a `fired` workflow
    /// says whether the host has STARTED the task (`running`) or it sits in
    /// the companion's serialized queue (`queued`). A stale word is history
    /// — a terminal row renders no task line; an unprobed flight renders
    /// none either (honest absence, never a fabricated state).
    #[test]
    fn a_fired_contract_says_whether_the_host_started_the_task() {
        let now = drover_core::now_ms();
        let mut w = drover_core::workflow::Workflow {
            id: "w".into(),
            name: "flight".into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: "fired".into(),
            iterations: 1,
            fired_task: Some("t-1".into()),
            note: None,
            created_at: now,
            state_changed_at: now,
            wake_at: None,
            fired_task_status: Some("running".into()),
        };
        let board = drover_core::board::shared();
        {
            let mut b = board.blocking_write();
            b.updated_at = now;
        }
        let text = crate::detail::wf_detail(&w, &board.blocking_read()).to_string();
        assert!(
            text.contains("task    running on local"),
            "the live flight names its state: {text}"
        );

        // The serialized companion queues it — the word flips.
        w.fired_task_status = Some("queued".into());
        let text = crate::detail::wf_detail(&w, &board.blocking_read()).to_string();
        assert!(
            text.contains("task    queued on local"),
            "queued is a state the operator must see: {text}"
        );

        // A terminal row's word is history — no task line at all.
        w.state = "ended:done".into();
        let text = crate::detail::wf_detail(&w, &board.blocking_read()).to_string();
        assert!(
            !text.contains("task    "),
            "a stale word is not a live state: {text}"
        );

        // Not probed yet — honest absence, no fabricated line.
        w.state = "fired".into();
        w.fired_task_status = None;
        let text = crate::detail::wf_detail(&w, &board.blocking_read()).to_string();
        assert!(!text.contains("task    "), "no probe, no claim: {text}");
    }
}

#[cfg(test)]
mod board_peek_tests {
    //! Wave 867: the board's inline contract peek joined the reading
    //! family — the LOGICAL rows crop (no re-wrap), and a truncation
    //! names the ⏎ door instead of ballooning the note past the fold of
    //! a pane that has no scroll of its own.

    use super::*;

    fn wf(name: &str, prompt: &str) -> drover_core::workflow::Workflow {
        let now = drover_core::now_ms();
        drover_core::workflow::Workflow {
            id: format!("w-{name}"),
            name: name.into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: prompt.into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: "armed".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: now,
            state_changed_at: now,
            wake_at: None,
            fired_task_status: None,
        }
    }

    fn draw(b: &Board, ui: &mut Ui, w: u16, h: u16) -> String {
        let backend = ratatui::backend::TestBackend::new(w, h);
        let mut term = ratatui::Terminal::new(backend).unwrap();
        term.draw(|f| {
            crate::workflows::render_workflows(f, b, ui, ratatui::layout::Rect::new(0, 0, w, h))
        })
        .unwrap();
        let buf = term.backend().buffer();
        (0..h)
            .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// THE pin: a contract taller than the pane truncates HONESTLY — the
    /// last row names the ⏎ door (the 865 inbox-preview words) — and the
    /// wide prompt crops instead of wrapping: the head rows stay in
    /// frame beside the tail row.
    #[test]
    fn a_long_contract_crops_and_the_tail_names_the_door() {
        let mut ui = super::key_close_tests::bare_ui();
        let mut b = Board::default();
        let mut lines = vec![format!("line-{}", "x".repeat(96))];
        for i in 1..30 {
            lines.push(format!("cont-{i} is a plain continuation row"));
        }
        b.workflows.push(wf("peek", &lines.join("\n")));
        b.updated_at = drover_core::now_ms();
        ui.view = View::Workflows;
        // 100 wide → the detail pane is 42 cols (inner 40), 20 tall
        // (inner 18): 35 logical rows overflow by more than a page.
        let s = draw(&b, &mut ui, 100, 20);
        assert!(
            s.contains("… ⏎ reads the whole contract"),
            "the truncation names the door: {s}"
        );
        assert!(
            s.contains("state   armed"),
            "the head is still in frame: {s}"
        );
        assert!(
            s.contains("line-xxx"),
            "the wide prompt crops, its head shows: {s}"
        );
    }

    /// A fitting contract keeps the quiet peek: a door-name on a contract
    /// that fits would be noise (the 773 rule).
    #[test]
    fn a_fitting_contract_keeps_the_peek_quiet() {
        let mut ui = super::key_close_tests::bare_ui();
        let mut b = Board::default();
        b.workflows.push(wf("tiny", "p"));
        b.updated_at = drover_core::now_ms();
        ui.view = View::Workflows;
        let s = draw(&b, &mut ui, 100, 20);
        assert!(
            !s.contains("… ⏎ reads the whole contract"),
            "no door-name on a fitting contract: {s}"
        );
        assert!(
            s.contains("state   armed"),
            "the whole contract is in frame: {s}"
        );
    }
}

#[cfg(test)]
mod modal_window_fact_tests {
    //! Wave 868: the window a modal shows must follow what the POPUP
    //! actually fits — `centered_abs`/`picker_popup` clamp on a short
    //! terminal, and a window (or a page, or an End-clamp) computed from
    //! a constant left the tail painted off-view: unreachable forever at
    //! exactly the geometry with the least space.

    use super::*;
    use crossterm::event::{KeyCode, KeyModifiers};

    fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        let mut k = KeyEvent::new(code, mods);
        k.kind = KeyEventKind::Press;
        k
    }

    /// Draws ONLY the open modal (the pin's subject): the renderer
    /// publishes the popup's inner height as a side effect — the fact the
    /// keys must follow.
    fn draw(ui: &mut Ui, w: u16, h: u16) -> String {
        let backend = ratatui::backend::TestBackend::new(w, h);
        let mut term = ratatui::Terminal::new(backend).unwrap();
        let mut modal = ui.modal.take().expect("the pin drives an open modal");
        term.draw(|f| {
            crate::ui::render_modal(f, ratatui::layout::Rect::new(0, 0, w, h), ui, &mut modal)
        })
        .unwrap();
        ui.modal = Some(modal);
        let buf = term.backend().buffer();
        (0..h)
            .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// THE help pin: on a short terminal the popup shrinks below the
    /// INFO_VISIBLE const — G must still reach the help's LAST line (the
    /// old const math stopped six rows short of the true end: the tail
    /// of the keys table was painted off-view forever).
    #[test]
    fn the_help_tail_is_in_frame_at_g_on_a_short_terminal() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let b = ui.board.blocking_read().clone();
        handle_key(&mut ui, &b, key(KeyCode::F(1), KeyModifiers::NONE)).unwrap();
        assert!(matches!(ui.modal, Some(Modal::Info { .. })));
        draw(&mut ui, 60, 16); // the renderer publishes the popup's inner height
        assert_eq!(
            ui.modal_h, 12,
            "60×16 leaves a 12-row window, not the 18-row const"
        );
        handle_key(&mut ui, &b, key(KeyCode::Char('G'), KeyModifiers::NONE)).unwrap();
        let s = draw(&mut ui, 60, 16);
        // The popup is 58 wide (inner 56): the tail line CROPS there — its
        // head must be in frame, never wrapped away by a balloon.
        let tail = crate::help::HELP.lines().last().unwrap().to_string();
        let head: String = tail.chars().take(40).collect();
        assert!(
            s.contains(&head),
            "G lands the help's LAST line IN FRAME at 60×16 (tail: {tail:?})"
        );
    }

    /// THE src-picker pin: End + the keys line — a short terminal's
    /// clamped popup hid the window tail AND the `esc cancel` line the
    /// footer promises; the cursor walked rows nobody painted.
    #[test]
    fn the_src_picker_end_and_its_keys_line_stay_in_frame_on_a_short_terminal() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let form = crate::ui::ArmFormData {
            field: 8,
            name: crate::text_editor::TextEditor::new("", true),
            dst: crate::text_editor::TextEditor::new("local", true),
            prompt: crate::text_editor::TextEditor::new("", true),
            verify: crate::text_editor::TextEditor::new("", true),
            verify_on: crate::text_editor::TextEditor::new("", true),
            max_iter: crate::text_editor::TextEditor::new("", true),
            wake_in: crate::text_editor::TextEditor::new("", true),
            join_any: false,
            gate: false,
            src: crate::text_editor::TextEditor::new("", true),
        };
        let tasks: Vec<drover_core::remote_agents_shared::AutonomousTask> = (0..40)
            .map(|i| drover_core::remote_agents_shared::AutonomousTask {
                id: format!("t{i}"),
                initiator: None,
                prompt: format!("task number {i} of forty"),
                status: drover_core::remote_agents_shared::TaskStatus::Done,
                result: None,
                error: None,
                created_at: 1,
                started_at: None,
                finished_at: None,
                exit_code: None,
            })
            .collect();
        ui.modal = Some(Modal::SrcPicker(crate::ui::SrcPickerState {
            form,
            agent: "local".into(),
            hosts: vec!["local".into()],
            host_idx: 0,
            tasks,
            picked: vec![],
            cursor: 0,
            query: crate::text_editor::TextEditor::new("", true),
            win: 0,
            typing: false,
        }));
        draw(&mut ui, 60, 16);
        handle_key(
            &mut ui,
            &Board::default(),
            key(KeyCode::End, KeyModifiers::NONE),
        )
        .unwrap();
        let s = draw(&mut ui, 60, 16);
        assert!(
            s.contains("task number 39"),
            "End lands the LAST task IN FRAME at 60×16: {s}"
        );
        assert!(
            s.contains("esc cancel"),
            "the keys line stays above the fold: {s}"
        );
    }

    /// THE wave-874 render pin (BACKLOG #42): the confirm's height rides
    /// the PAINT's wrap math — the journal's stop question with a wide
    /// dialog title wraps into FOUR display rows at 60×16 and the y-hint
    /// stays above the popup's own bottom border. The div-ceil estimate
    /// sized the popup one row short and the hint clipped — the
    /// invisible-y class on a decision surface.
    #[test]
    fn the_confirm_hint_survives_a_wide_word_question_at_60x16() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let name = "测试工作流名字很长".repeat(6); // 54 glyphs = 108 columns
        ui.modal = Some(Modal::Confirm {
            question: format!("stop the resumed \"{name}\" task abcd1234 on kkk?"),
            then_do: Box::new(Action::StopResumeTask {
                task: "task-aaaa874-rest-of-it".into(),
                host: "local".into(),
            }),
            restore: None,
        });
        let s = draw(&mut ui, 60, 16);
        assert!(
            s.contains("y yes · any other key no"),
            "the confirm's hint stays in frame over a wide-word question: {s}"
        );
        assert!(
            s.contains("stop the resumed"),
            "the question head is in frame: {s}"
        );
    }

    /// THE wave-873 render pin: wide-glyph labels used to paint 80-column
    /// rows the window counted as one display row — at 60×16 each such row
    /// wrapped to 2 and the fold ate the keys line (rows nobody counted).
    /// The column cap keeps every task row ONE display row: End lands the
    /// last task IN FRAME and `esc cancel` survives.
    #[test]
    fn cjk_task_labels_keep_the_window_honest_on_a_short_terminal() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let form = crate::ui::ArmFormData {
            field: 8,
            name: crate::text_editor::TextEditor::new("", true),
            dst: crate::text_editor::TextEditor::new("local", true),
            prompt: crate::text_editor::TextEditor::new("", true),
            verify: crate::text_editor::TextEditor::new("", true),
            verify_on: crate::text_editor::TextEditor::new("", true),
            max_iter: crate::text_editor::TextEditor::new("", true),
            wake_in: crate::text_editor::TextEditor::new("", true),
            join_any: false,
            gate: false,
            src: crate::text_editor::TextEditor::new("", true),
        };
        let tasks: Vec<drover_core::remote_agents_shared::AutonomousTask> = (0..40)
            .map(|i| drover_core::remote_agents_shared::AutonomousTask {
                id: format!("t{i}"),
                initiator: None,
                prompt: format!("测试任务{i} {}", "长".repeat(30)),
                status: drover_core::remote_agents_shared::TaskStatus::Done,
                result: None,
                error: None,
                created_at: 1,
                started_at: None,
                finished_at: None,
                exit_code: None,
            })
            .collect();
        ui.modal = Some(Modal::SrcPicker(crate::ui::SrcPickerState {
            form,
            agent: "local".into(),
            hosts: vec!["local".into()],
            host_idx: 0,
            tasks,
            picked: vec![],
            cursor: 0,
            query: crate::text_editor::TextEditor::new("", true),
            win: 0,
            typing: false,
        }));
        draw(&mut ui, 60, 16);
        handle_key(
            &mut ui,
            &Board::default(),
            key(KeyCode::End, KeyModifiers::NONE),
        )
        .unwrap();
        let s = draw(&mut ui, 60, 16);
        // TestBackend gives a wide glyph two buffer cells — the capture
        // interleaves spaces; strip them before matching the label head.
        let plain = s.replace(' ', "");
        // The label head AND its clipped body on the SAME display row —
        // a wrapped (multi-row) label puts the 长-run rows below the head
        // or clips them outright; neither reads as one honest row.
        assert!(
            plain.contains("测试任务39长"),
            "the last task's label rides ONE display row (head + column-capped tail): {s}"
        );
        // The keys line's own words — the header speaks `esc cancel` too,
        // but only the keys line says `merge into src`.
        assert!(
            s.contains("merge into src"),
            "the keys line stays in frame over CJK labels: {s}"
        );
    }

    /// The page rides the visible window: at 60×16 the popup fits 7 task
    /// rows, so one PgDn steps 7 — not the 18-row const (the old math
    /// walked the cursor 11 rows past what anyone could see).
    #[test]
    fn paging_follows_the_visible_window_on_a_short_terminal() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let form = crate::ui::ArmFormData {
            field: 8,
            name: crate::text_editor::TextEditor::new("", true),
            dst: crate::text_editor::TextEditor::new("local", true),
            prompt: crate::text_editor::TextEditor::new("", true),
            verify: crate::text_editor::TextEditor::new("", true),
            verify_on: crate::text_editor::TextEditor::new("", true),
            max_iter: crate::text_editor::TextEditor::new("", true),
            wake_in: crate::text_editor::TextEditor::new("", true),
            join_any: false,
            gate: false,
            src: crate::text_editor::TextEditor::new("", true),
        };
        let tasks: Vec<drover_core::remote_agents_shared::AutonomousTask> = (0..40)
            .map(|i| drover_core::remote_agents_shared::AutonomousTask {
                id: format!("t{i}"),
                initiator: None,
                prompt: format!("task {i}"),
                status: drover_core::remote_agents_shared::TaskStatus::Done,
                result: None,
                error: None,
                created_at: 1,
                started_at: None,
                finished_at: None,
                exit_code: None,
            })
            .collect();
        ui.modal = Some(Modal::SrcPicker(crate::ui::SrcPickerState {
            form,
            agent: "local".into(),
            hosts: vec!["local".into()],
            host_idx: 0,
            tasks,
            picked: vec![],
            cursor: 0,
            win: 0,
            query: crate::text_editor::TextEditor::new("", true),
            typing: false,
        }));
        draw(&mut ui, 60, 16);
        handle_key(
            &mut ui,
            &Board::default(),
            key(KeyCode::PageDown, KeyModifiers::NONE),
        )
        .unwrap();
        match ui.modal {
            Some(Modal::SrcPicker(ref pp)) => {
                // 60×16: the wrapped chrome eats most of the popup — the
                // conservative budget paints 3 task rows, and one PgDn
                // steps exactly what was visible.
                assert_eq!(pp.cursor, 3, "one page = what the popup paints");
            }
            other => panic!("the picker stays, got {other:?}"),
        }
    }

    /// The standard geometry keeps the const window: the budget only
    /// shrinks when the terminal genuinely cannot fit the full window.
    #[test]
    fn a_standard_terminal_keeps_the_full_window() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let form = crate::ui::ArmFormData {
            field: 8,
            name: crate::text_editor::TextEditor::new("", true),
            dst: crate::text_editor::TextEditor::new("local", true),
            prompt: crate::text_editor::TextEditor::new("", true),
            verify: crate::text_editor::TextEditor::new("", true),
            verify_on: crate::text_editor::TextEditor::new("", true),
            max_iter: crate::text_editor::TextEditor::new("", true),
            wake_in: crate::text_editor::TextEditor::new("", true),
            join_any: false,
            gate: false,
            src: crate::text_editor::TextEditor::new("", true),
        };
        let tasks: Vec<drover_core::remote_agents_shared::AutonomousTask> = (0..40)
            .map(|i| drover_core::remote_agents_shared::AutonomousTask {
                id: format!("t{i}"),
                initiator: None,
                prompt: format!("task {i}"),
                status: drover_core::remote_agents_shared::TaskStatus::Done,
                result: None,
                error: None,
                created_at: 1,
                started_at: None,
                finished_at: None,
                exit_code: None,
            })
            .collect();
        ui.modal = Some(Modal::SrcPicker(crate::ui::SrcPickerState {
            form,
            agent: "local".into(),
            hosts: vec!["local".into()],
            host_idx: 0,
            tasks,
            picked: vec![],
            win: 0,
            cursor: 0,
            query: crate::text_editor::TextEditor::new("", true),
            typing: false,
        }));
        draw(&mut ui, 150, 44);
        match ui.modal {
            Some(Modal::SrcPicker(ref pp)) => {
                assert_eq!(
                    pp.win,
                    crate::src_picker::TASKS_VISIBLE as u16,
                    "the standard terminal paints the const window"
                );
            }
            other => panic!("the picker stays, got {other:?}"),
        }
    }

    /// THE model-picker pin (wave 869, BACKLOG #40): on a short terminal
    /// the clamped popup hid the window tail AND the hint line the footer
    /// promised — the const-12 window kept painting rows nobody saw while
    /// the cursor walked them. Now the painted budget is 2 rows at 60×16
    /// and the honest `… 40 of 40` tail is IN FRAME at the far end.
    #[test]
    fn the_model_picker_tail_stays_in_frame_on_a_short_terminal() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let models: Vec<String> = (0..40).map(|i| format!("opencode/model-{i:02}")).collect();
        let mut p = crate::model_picker::ModelPickerState {
            agent: "local".into(),
            kind: drover_core::models::AgentKind::Opencode,
            models: models.clone(),
            current: None,
            cursor: 0,
            job: None,
            query: crate::text_editor::TextEditor::new("", false),
            typing: false,
            win: 0,
        };
        p.cursor = 39; // the far end: the const window painted past the fold
        ui.modal = Some(Modal::ModelPicker(p));
        draw(&mut ui, 60, 16); // the renderer publishes the painted budget
        match &ui.modal {
            Some(Modal::ModelPicker(pp)) => {
                let want = crate::model_picker::rows_budget(16, 60) as u16;
                assert_eq!(
                    pp.win, want,
                    "the paint publishes the SHORT terminal's budget, not the const"
                );
                assert!(pp.win < 12, "60×16 shrinks below the const: {}", pp.win);
            }
            other => panic!("the picker stays, got {other:?}"),
        }
        let s = draw(&mut ui, 60, 16);
        assert!(
            s.contains("opencode/model-39"),
            "the LAST model is IN FRAME at 60×16: {s}"
        );
        assert!(
            s.contains("40 of 40"),
            "the honest tail is IN FRAME, not clipped by the const window: {s}"
        );
        assert!(
            s.contains("a letter jumps"),
            "the hint line stays above the fold: {s}"
        );
    }

    /// THE host-picker pin (wave 869, BACKLOG #40): the same const class
    /// on the dst picker — at 60×16 the wrapped header ate the popup and
    /// the const-14 window's tail rode below the fold.
    #[test]
    fn the_host_picker_tail_stays_in_frame_on_a_short_terminal() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let hosts: Vec<String> = (0..40).map(|i| format!("host-{i:02}")).collect();
        let p = crate::ui::HostPickerState {
            target: crate::ui::PickerTarget::Arm(crate::ui::ArmFormData {
                field: 1,
                name: crate::text_editor::TextEditor::new("", true),
                dst: crate::text_editor::TextEditor::new("", true),
                prompt: crate::text_editor::TextEditor::new("", true),
                verify: crate::text_editor::TextEditor::new("", true),
                verify_on: crate::text_editor::TextEditor::new("", true),
                max_iter: crate::text_editor::TextEditor::new("", true),
                wake_in: crate::text_editor::TextEditor::new("", true),
                join_any: false,
                gate: false,
                src: crate::text_editor::TextEditor::new("", true),
            }),
            hosts: hosts.clone(),
            cursor: 39, // the far end
            query: crate::text_editor::TextEditor::new("", true),
            typing: false,
            win: 0,
        };
        ui.modal = Some(Modal::HostPicker(p));
        draw(&mut ui, 60, 16);
        match &ui.modal {
            Some(Modal::HostPicker(pp)) => {
                let want = crate::host_picker::rows_budget(16, 60) as u16;
                assert_eq!(
                    pp.win, want,
                    "the paint publishes the SHORT terminal's budget, not the const"
                );
                assert!(pp.win < 14, "60×16 shrinks below the const: {}", pp.win);
            }
            other => panic!("the picker stays, got {other:?}"),
        }
        let s = draw(&mut ui, 60, 16);
        assert!(
            s.contains("host-39"),
            "the LAST host is IN FRAME at 60×16 (the const window painted past it): {s}"
        );
        assert!(
            s.contains("esc cancel"),
            "the header's words stay above the fold: {s}"
        );
        // Mid-list, the window's coverage is honest: 6 painted rows and a
        // tail naming exactly where the window stops.
        if let Some(Modal::HostPicker(mut pp)) = ui.modal.take() {
            pp.cursor = 0;
            ui.modal = Some(Modal::HostPicker(pp));
        }
        let s = draw(&mut ui, 60, 16);
        assert!(
            s.contains("6 of 40"),
            "the partial window names its coverage: {s}"
        );
        assert!(
            s.contains("host-05"),
            "the head window paints exactly the budget: {s}"
        );
        assert!(
            !s.contains("host-06"),
            "nothing beyond the painted budget: {s}"
        );
    }

    /// The standard geometry keeps the const window for both new pickers:
    /// the budget only shrinks when the terminal genuinely cannot fit.
    #[test]
    fn standard_terminals_keep_the_model_and_host_consts() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let models: Vec<String> = (0..40).map(|i| format!("opencode/model-{i:02}")).collect();
        ui.modal = Some(Modal::ModelPicker(crate::model_picker::ModelPickerState {
            agent: "local".into(),
            kind: drover_core::models::AgentKind::Opencode,
            models: models.clone(),
            current: None,
            cursor: 0,
            job: None,
            query: crate::text_editor::TextEditor::new("", false),
            typing: false,
            win: 0,
        }));
        draw(&mut ui, 150, 44);
        match &ui.modal {
            Some(Modal::ModelPicker(pp)) => {
                assert_eq!(
                    pp.win,
                    crate::model_picker::MODELS_VISIBLE as u16,
                    "the standard terminal paints the const window"
                );
            }
            other => panic!("the picker stays, got {other:?}"),
        }
        let hosts: Vec<String> = (0..40).map(|i| format!("host-{i:02}")).collect();
        ui.modal = Some(Modal::HostPicker(crate::ui::HostPickerState {
            target: crate::ui::PickerTarget::Arm(crate::ui::ArmFormData {
                field: 1,
                name: crate::text_editor::TextEditor::new("", true),
                dst: crate::text_editor::TextEditor::new("", true),
                prompt: crate::text_editor::TextEditor::new("", true),
                verify: crate::text_editor::TextEditor::new("", true),
                verify_on: crate::text_editor::TextEditor::new("", true),
                max_iter: crate::text_editor::TextEditor::new("", true),
                wake_in: crate::text_editor::TextEditor::new("", true),
                join_any: false,
                gate: false,
                src: crate::text_editor::TextEditor::new("", true),
            }),
            hosts,
            cursor: 0,
            query: crate::text_editor::TextEditor::new("", true),
            typing: false,
            win: 0,
        }));
        draw(&mut ui, 150, 44);
        match &ui.modal {
            Some(Modal::HostPicker(pp)) => {
                assert_eq!(
                    pp.win,
                    crate::host_picker::HOSTS_VISIBLE as u16,
                    "the standard terminal paints the const window"
                );
            }
            other => panic!("the picker stays, got {other:?}"),
        }
    }

    /// THE dialogs-picker pin (wave 870): the same const class on the
    /// biggest list in the product — a 200-dialog host at 60×16 must keep
    /// the far end and the `esc cancel` words IN FRAME, and the page must
    /// ride the painted budget.
    #[test]
    fn the_dialogs_tail_and_its_words_stay_in_frame_on_a_short_terminal() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let sessions: Vec<drover_core::remote_agents_shared::SessionMeta> = (0..40)
            .map(|i| drover_core::remote_agents_shared::SessionMeta {
                provider: "opencode".into(),
                id: format!("s{i}"),
                title: format!("dialog {i:02}"),
                updated: 0,
                cwd: None,
                resumable: true,
            })
            .collect();
        let p = Modal::DialogPicker {
            agent: "local".into(),
            agent_id: "aid".into(),
            sessions,
            active: Vec::new(),
            cursor: 39, // the far end
            query: crate::text_editor::TextEditor::new("", false),
            typing: false,
            win: 0,
        };
        ui.modal = Some(p);
        draw(&mut ui, 60, 16); // the renderer publishes the painted budget
        match &ui.modal {
            Some(Modal::DialogPicker { win, .. }) => {
                let want = crate::dialogs::rows_budget(16, 60, "kkk") as u16;
                assert_eq!(*win, want, "the paint publishes the SHORT budget");
                assert!(*win < 14, "60×16 shrinks below the const: {win}");
            }
            other => panic!("the picker stays, got {other:?}"),
        }
        let b = ui.board.blocking_read().clone();
        handle_key(&mut ui, &b, key(KeyCode::Char('G'), KeyModifiers::NONE)).unwrap();
        let s = draw(&mut ui, 60, 16);
        assert!(
            s.contains("dialog 39"),
            "G lands the LAST dialog IN FRAME at 60×16: {s}"
        );
        assert!(
            s.contains("esc cancel"),
            "the header's words stay above the fold: {s}"
        );
        // Mid-list, the window's coverage is honest and IN FRAME: the
        // budget paints 6 rows and the tail names exactly where it stops.
        if let Some(Modal::DialogPicker { cursor, .. }) = ui.modal.as_mut() {
            *cursor = 0;
        }
        let s = draw(&mut ui, 60, 16);
        assert!(
            s.contains("6 of 40"),
            "the partial window names its coverage: {s}"
        );
        assert!(
            !s.contains("dialog 06"),
            "nothing beyond the painted budget: {s}"
        );
    }

    /// THE hits pin (wave 870): the percent-bucket popup at 60×16 is 6
    /// inner rows and the wrapped header eats 3 — the const-12 window
    /// painted past the fold forever. The fact window keeps the last hit
    /// and the honest tail in frame.
    #[test]
    fn the_hits_tail_stays_in_frame_on_a_short_terminal() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let hits: Vec<drover_core::remote_agents_shared::SessionSearchHit> = (0..40)
            .map(|i| drover_core::remote_agents_shared::SessionSearchHit {
                provider: "opencode".into(),
                session_id: format!("s{i}"),
                title: format!("a very long dialog title about testing {i:02}"),
                role: "user".into(),
                snippet: format!("the snippet text rides near the shorten cap {i:02}"),
                ts: None,
                seq: 0,
                score: 1.0,
                match_count: 1,
                cwd: None,
            })
            .collect();
        ui.modal = Some(Modal::SearchHits {
            agent: "local".into(),
            hits: hits.clone(),
            cursor: 39, // the far end
            win: 0,
        });
        draw(&mut ui, 60, 16);
        match &ui.modal {
            Some(Modal::SearchHits { win, .. }) => {
                assert_eq!(
                    *win, 4,
                    "the fact budget at 60×16 (each hit row wraps ×2 at inner 58)"
                );
            }
            other => panic!("the picker stays, got {other:?}"),
        }
        let s = draw(&mut ui, 60, 16);
        assert!(
            s.contains("cap 39"),
            "the LAST hit is IN FRAME at 60×16: {s}"
        );
        assert!(s.contains("40 of 40"), "the honest tail is IN FRAME: {s}");
        assert!(
            s.contains("esc close"),
            "the header's words stay above the fold: {s}"
        );
    }

    /// THE fleet-hits pin (wave 870): the failed hosts' notes ride below
    /// the list — the window reserves their rows so the note AND the tail
    /// stay in frame on a short terminal.
    #[test]
    fn the_fleet_hits_tail_and_notes_stay_in_frame_on_a_short_terminal() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let mk = |i: usize| crate::fleet_search::FleetRow {
            agent: "ra0".into(),
            hit: drover_core::remote_agents_shared::SessionSearchHit {
                provider: "opencode".into(),
                session_id: format!("s{i}"),
                title: format!("a very long dialog title about testing {i:02}"),
                role: "user".into(),
                snippet: format!("s{i:02} the quick fleet text"),
                ts: None,
                seq: 0,
                score: 1.0,
                match_count: 1,
                cwd: None,
            },
        };
        let rows: Vec<crate::fleet_search::FleetRow> = (0..40).map(mk).collect();
        ui.modal = Some(Modal::FleetHits {
            rows: rows.clone(),
            cursor: 39, // the far end
            notes: vec!["ra1: the host is slow".into()],
            win: 0,
        });
        draw(&mut ui, 60, 16);
        match &ui.modal {
            Some(Modal::FleetHits { win, .. }) => {
                assert_eq!(
                    *win, 4,
                    "the fact budget reserves the note's wrapped row at 60×16"
                );
            }
            other => panic!("the picker stays, got {other:?}"),
        }
        let s = draw(&mut ui, 60, 16);
        assert!(
            s.contains("s39"),
            "the LAST fleet hit is IN FRAME at 60×16: {s}"
        );
        assert!(s.contains("40 of 40"), "the honest tail is IN FRAME: {s}");
        assert!(
            s.contains("⚠ ra1"),
            "the failed host's note survives the fold: {s}"
        );
    }

    /// The standard geometry keeps the const windows for the whole
    /// family: the budget only shrinks when the terminal genuinely
    /// cannot fit.
    #[test]
    fn standard_terminals_keep_the_dialogs_and_hits_consts() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let sessions: Vec<drover_core::remote_agents_shared::SessionMeta> = (0..40)
            .map(|i| drover_core::remote_agents_shared::SessionMeta {
                provider: "opencode".into(),
                id: format!("s{i}"),
                title: format!("dialog {i:02}"),
                updated: 0,
                cwd: None,
                resumable: true,
            })
            .collect();
        ui.modal = Some(Modal::DialogPicker {
            agent: "local".into(),
            agent_id: "aid".into(),
            sessions,
            active: Vec::new(),
            cursor: 0,
            query: crate::text_editor::TextEditor::new("", false),
            typing: false,
            win: 0,
        });
        draw(&mut ui, 150, 44);
        match &ui.modal {
            Some(Modal::DialogPicker { win, .. }) => {
                assert_eq!(
                    *win,
                    crate::dialogs::DIALOGS_VISIBLE as u16,
                    "the standard terminal paints the const window"
                );
            }
            other => panic!("the picker stays, got {other:?}"),
        }
        let hits: Vec<drover_core::remote_agents_shared::SessionSearchHit> = (0..40)
            .map(|i| drover_core::remote_agents_shared::SessionSearchHit {
                provider: "opencode".into(),
                session_id: format!("s{i}"),
                title: format!("a very long dialog title about testing {i:02}"),
                role: "user".into(),
                snippet: format!("the snippet text rides near the shorten cap {i:02}"),
                ts: None,
                seq: 0,
                score: 1.0,
                match_count: 1,
                cwd: None,
            })
            .collect();
        ui.modal = Some(Modal::SearchHits {
            agent: "local".into(),
            hits: hits.clone(),
            cursor: 0,
            win: 0,
        });
        draw(&mut ui, 150, 44);
        match &ui.modal {
            Some(Modal::SearchHits { win, .. }) => {
                assert_eq!(
                    *win,
                    crate::transcript::HITS_VISIBLE as u16,
                    "the standard terminal paints the const window"
                );
            }
            other => panic!("the picker stays, got {other:?}"),
        }
        let rows: Vec<crate::fleet_search::FleetRow> = hits
            .into_iter()
            .map(|hit| crate::fleet_search::FleetRow {
                agent: "ra0".into(),
                hit,
            })
            .collect();
        ui.modal = Some(Modal::FleetHits {
            rows,
            cursor: 0,
            notes: Vec::new(),
            win: 0,
        });
        draw(&mut ui, 150, 44);
        match &ui.modal {
            Some(Modal::FleetHits { win, .. }) => {
                assert_eq!(
                    *win,
                    crate::fleet_search::FLEET_HITS_VISIBLE as u16,
                    "the standard terminal paints the const window"
                );
            }
            other => panic!("the picker stays, got {other:?}"),
        }
    }
}

#[cfg(test)]
pub(crate) mod key_close_tests {

    //! Escape must CLOSE every modal, on the real handler — not just in the
    //! routing sketch. Two live bugs came from forms that re-created
    //! themselves after the Esc arm had set `ui.modal = None`, so the console
    //! looked normal while the invisible modal ate every key.

    use super::*;
    /// Wave 32-добор: yank inside tmux rides BOTH transports — the raw
    /// OSC52 (modern tmux forwards it with `set-clipboard external`) AND
    /// the tmux-passthrough wrapper (old/locked-down tmuxes forward it when
    /// `allow-passthrough` is on). Outside tmux: raw only, byte-identical
    /// to the plain sequence.

    #[test]
    fn osc52_bytes_wraps_the_sequence_when_in_tmux() {
        use crate::notify;
        let raw = copy_mode::osc52_sequence("hi");
        // Outside tmux: raw only.
        assert_eq!(osc52_bytes("hi", false), raw.as_bytes());
        // Inside tmux: raw first, then the wrapped copy.
        let both = osc52_bytes("hi", true);
        let raw_bytes = raw.clone().into_bytes();
        assert!(
            both.starts_with(&raw_bytes),
            "the raw sequence goes first: {:?}",
            String::from_utf8_lossy(&both)
        );
        let wrapped = notify::wrap_tmux_passthrough(raw.as_bytes());
        assert!(
            both.ends_with(&wrapped),
            "then the passthrough copy: {:?}",
            String::from_utf8_lossy(&both)
        );
        // The wrapped copy carries the same payload between the DCS wrapper.
        let inner = String::from_utf8_lossy(&both[raw_bytes.len()..]).to_string();
        assert!(inner.starts_with("\x1bPtmux;"));
        assert!(inner.contains(&raw));
        assert!(inner.ends_with("\x1b\\"));
    }

    /// The suite is not a terminal: a yank through the REAL copy-mode door
    /// puts exactly the terminal-bound bytes into the test sink — and none
    /// of them reach the harness's stdout. The old emitter wrote `]52;c;…`
    /// straight to fd 1 (bypassing the capture), so every `cargo test` run
    /// carried ten raw clipboard writes — any OSC52-capable viewer of the
    /// log applied them.
    #[test]
    fn yank_through_the_real_door_feeds_the_sink_never_the_terminal() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.view = View::Screen;
        ui.screen = "PINBODY".into();
        ui.screen_h = 10;
        ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
            target: "ra:1.0".into(),
            pane_id: "%1".into(),
            session: "ra".into(),
            window: "1".into(),
            command: "bash".into(),
            dead: false,
        }];
        let board = drover_core::board::shared();
        let board = board.blocking_read().clone();
        handle_key(&mut ui, &board, key(KeyCode::F(2), KeyModifiers::NONE)).unwrap();
        assert!(ui.copy.is_some(), "F2 must enter copy mode");
        handle_key(&mut ui, &board, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
        assert!(ui.copy.is_none(), "y yanks and exits copy mode");
        // No selection: the whole CURRENT line, no trailing newline —
        // exactly what the terminal would have received.
        let want = osc52_bytes("PINBODY", ui.term_caps.tmux);
        // Other yank tests share this process's sink and may interleave —
        // the pin owns its payload: PINBODY's bytes appear verbatim. The
        // message never carries the sink's bytes themselves (a dump here
        // would spray escapes back into the log it guards).
        let sink = osc52_sink().lock().expect("osc52 sink");
        assert!(
            sink.windows(want.len()).any(|w| w == want),
            "the yank's OSC52 bytes (PINBODY) never reached the sink — sink len {}",
            sink.len()
        );
    }

    /// `o` inside copy mode: a miss speaks in words and copy mode STAYS
    /// (the cursor is the reading place — the operator may walk to the
    /// next link). The HIT path hands the URL to the platform opener; it
    /// is proven live in tmux (BROWSER stub), never spawned by tests.
    #[test]
    fn o_on_a_linkless_line_says_so_and_copy_mode_stays() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.view = View::Screen;
        ui.screen = "no url on this line".into();
        ui.screen_h = 10;
        ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
            target: "ra:1.0".into(),
            pane_id: "%1".into(),
            session: "ra".into(),
            window: "1".into(),
            command: "bash".into(),
            dead: false,
        }];
        let board = drover_core::board::shared();
        let board = board.blocking_read().clone();
        handle_key(&mut ui, &board, key(KeyCode::F(2), KeyModifiers::NONE)).unwrap();
        assert!(ui.copy.is_some(), "F2 must enter copy mode");
        handle_key(&mut ui, &board, key(KeyCode::Char('o'), KeyModifiers::NONE)).unwrap();
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("no link under the cursor")),
            "the miss speaks: {:?}",
            ui.toasts.iter().map(|t| &t.text).collect::<Vec<_>>()
        );
        assert!(ui.copy.is_some(), "a miss must not leave copy mode");
        // The walk onto a link is the door's own motion (`w` = next word);
        // from there the hit path is live-E2E only (it spawns the opener).
        ui.screen = "see https://example.com/x here".into();
        handle_key(&mut ui, &board, key(KeyCode::Char('w'), KeyModifiers::NONE)).unwrap();
        let cp = ui.copy.expect("copy mode held");
        assert_eq!(
            crate::copy_mode::link_at(
                &ui.screen.lines().map(str::to_string).collect::<Vec<_>>(),
                cp.cursor.row,
                cp.cursor.col
            )
            .as_deref(),
            Some("https://example.com/x"),
            "the cursor parked on a URL opens it"
        );
    }

    /// The NEEDS YOU notification edge rides the REAL tick path: a
    /// workflow that parks while the console watches speaks OSC 9 — into
    /// the test sink, never the harness's stdout. This door had NO
    /// live-path pin at all: the fixtures all run `notify = off`, so the
    /// fd-1 emitter survived unwired (the wave-844 class audit stopped at
    /// its own OSC52 member).
    #[test]
    fn the_needs_you_edge_notification_feeds_the_sink_never_the_terminal() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.notify_mode = crate::notify::NotifyMode::Osc9;
        ui.term_caps.osc9 = true;
        let wf = |state: &str| drover_core::Workflow {
            id: "wf-845".into(),
            name: "w845-notify".into(),
            sources: Vec::new(),
            join: drover_core::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: state.into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: 1,
            state_changed_at: 1,
            wake_at: None,
            fired_task_status: None,
        };
        // The first snapshot seeds silently (history is not news); the
        // parked row arriving on the SECOND pass is the edge.
        let seed = drover_core::Board::default();
        ui.note_changes(&seed);
        assert!(ui.notif_prev.is_some(), "the first snapshot seeds");
        let mut parked = seed.clone();
        parked.workflows.push(wf("needs_human"));
        ui.note_changes(&parked);
        let want = crate::notify::osc9_sequence("drover: w845-notify needs you");
        // Other notification tests share this process's sink — the pin
        // owns its payload, and the message never carries the bytes.
        let sink = notify_sink().lock().expect("notify sink");
        assert!(
            sink.windows(want.len()).any(|w| w == want),
            "the OSC 9 needs-you bytes never reached the sink — sink len {}",
            sink.len()
        );
    }

    /// The waiting-pane announce rides the REAL transition path: a pane
    /// that takes a question while nobody watches speaks (OSC 9) — into
    /// the test sink, never the harness's stdout. Same fd-1 class; the
    /// transition policy itself (first sighting never speaks) is core
    /// `announce_transition`'s, pinned there — here the WIRE is pinned.
    #[test]
    fn the_waiting_announce_notification_feeds_the_sink_never_the_terminal() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.notify_mode = crate::notify::NotifyMode::Osc9;
        ui.term_caps.osc9 = true;
        ui.view = View::Hosts; // nobody watches this pane
        use drover_core::agent_state::AgentState;
        ui.announce_pane_state(
            "ra",
            "ra:1.0",
            Some(AgentState::Working),
            AgentState::Waiting,
        );
        let want = crate::notify::osc9_sequence("drover: ra:1.0 (ra) waits for you");
        let sink = notify_sink().lock().expect("notify sink");
        assert!(
            sink.windows(want.len()).any(|w| w == want),
            "the OSC 9 waiting-announce bytes never reached the sink — sink len {}",
            sink.len()
        );
    }

    fn notify_env(id: &str, to: &str, state: &str) -> drover_core::envelope::Envelope {
        drover_core::envelope::Envelope {
            id: id.into(),
            to_agent: to.into(),
            topic: "w972n".into(),
            payload: "the answer dies".into(),
            from: "drover-kkk".into(),
            state: state.into(),
            task_id: None,
            reply: None,
            created_at: 1,
            delivered_at: None,
            delivery_note: None,
        }
    }

    /// The mail's loud transition rides the same fd-1 family (the 972
    /// neighbor): a watched letter's FAILED speaks OSC 9 into the test
    /// sink — the answer the operator waited for died while they were
    /// elsewhere, and the hand (R resend) is needed. Forward progress
    /// (delivered / replied) never rings: one meaning per signal — the
    /// out-of-band pulse says "the hand is required", the in-band toast
    /// carries the rest. Each pin owns a UNIQUE payload (its own `to`),
    /// so the process-shared sink cannot cross-contaminate.
    #[test]
    fn a_watched_mails_failure_rings_the_terminal_notification() {
        let mut ui = bare_ui();
        ui.notify_mode = crate::notify::NotifyMode::Osc9;
        ui.term_caps.osc9 = true;
        // First sight seeds silently (history is not news)…
        let seed = drover_core::Board {
            envelopes: vec![notify_env("e-972n", "local", "queued")],
            ..Default::default()
        };
        ui.note_envelopes(&seed);
        assert!(
            !ui.toasts.iter().any(|t| t.text.contains("FAILED")),
            "a first-sight letter never speaks: {:?}",
            ui.toasts
        );
        // …the break lands on the second pass: the toast AND the pulse.
        let mut broken = seed.clone();
        broken.envelopes = vec![notify_env("e-972n", "local", "failed")];
        ui.note_envelopes(&broken);
        assert!(
            ui.toasts.iter().any(|t| t.text.contains("FAILED")),
            "the toast stands: {:?}",
            ui.toasts
        );
        let want = crate::notify::osc9_sequence("drover: mail → local FAILED");
        let sink = notify_sink().lock().expect("notify sink");
        assert!(
            sink.windows(want.len()).any(|w| w == want),
            "the OSC 9 mail-failed bytes never reached the sink — sink len {}",
            sink.len()
        );
    }

    /// The quiet set silences the pulse too (the 961 family's other
    /// front): the operator's OWN withdraw never rings the bell — the
    /// quiet filter sits BEFORE both arms (no event = no toast AND no
    /// pulse). The payload names its own host, so the loud pin above
    /// cannot mask it.
    #[test]
    fn the_own_withdraw_never_rings_the_bell() {
        let mut ui = bare_ui();
        ui.notify_mode = crate::notify::NotifyMode::Osc9;
        ui.term_caps.osc9 = true;
        ui.locally_failed_mail.push("e-972q".into());
        let seed = drover_core::Board {
            envelopes: vec![notify_env("e-972q", "quiet-972q", "queued")],
            ..Default::default()
        };
        ui.note_envelopes(&seed);
        let mut caught_up = seed.clone();
        caught_up.envelopes = vec![notify_env("e-972q", "quiet-972q", "failed")];
        ui.note_envelopes(&caught_up);
        assert!(
            !ui.toasts.iter().any(|t| t.text.contains("FAILED")),
            "our own recall is not a failure: {:?}",
            ui.toasts
        );
        let want = crate::notify::osc9_sequence("drover: mail → quiet-972q FAILED");
        let sink = notify_sink().lock().expect("notify sink");
        assert!(
            !sink.windows(want.len()).any(|w| w == want),
            "the quiet withdraw rang the bell — the ghost learned to ring"
        );
    }

    /// Forward progress never rings (one meaning per signal): delivered
    /// and replied speak in-band toasts only — the out-of-band channel
    /// keeps its single meaning ("the hand is required").
    #[test]
    fn forward_progress_never_rings_the_bell() {
        let mut ui = bare_ui();
        ui.notify_mode = crate::notify::NotifyMode::Osc9;
        ui.term_caps.osc9 = true;
        let seed = drover_core::Board {
            envelopes: vec![notify_env("e-972f", "forward-972f", "queued")],
            ..Default::default()
        };
        ui.note_envelopes(&seed);
        for state in ["delivered", "replied"] {
            let mut moved = seed.clone();
            moved.envelopes = vec![notify_env("e-972f", "forward-972f", state)];
            ui.note_envelopes(&moved);
        }
        assert!(
            ui.toasts.iter().any(|t| t.text.contains("replied")),
            "the in-band words stand: {:?}",
            ui.toasts
        );
        let sink = notify_sink().lock().expect("notify sink");
        let want = "drover: mail → forward-972f".as_bytes().to_vec();
        assert!(
            !sink.windows(want.len()).any(|w| w == want),
            "forward progress rang the bell — the pulse lost its meaning"
        );
    }

    pub(crate) fn bare_ui() -> Ui {
        let (wake, _wr) = mpsc::channel::<()>(1);
        let (req, _rr) = mpsc::channel::<UiRequest>(1);
        let (job_tx, jobs) = std::sync::mpsc::channel::<JobDone>();
        let (send_tx, _send_rx) = std::sync::mpsc::sync_channel::<SendJob>(SEND_QUEUE_CAP);
        let (read_tx, _read_rx) = std::sync::mpsc::sync_channel::<ReadJob>(READ_QUEUE_CAP);
        Ui {
            own_session: None,
            board: drover_core::board::shared(),
            store: Arc::new(Store::load(std::env::temp_dir().join("drover-keys.db"))),
            wake,
            locally_failed_mail: Vec::new(),
            locally_cancelled_wf: Vec::new(),
            req,
            job_tx,
            jobs,
            send_tx,
            read_tx,
            strip_host: None,
            view: View::Hosts,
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
            toasts: Vec::new(),
            notify_mode: crate::notify::NotifyMode::Off,
            term_caps: crate::notify::TermCaps::default(),
            notif_prev: None,
            cfg: drover_core::config::UiConfig::default(),
            scrollback: drover_core::config::DEFAULT_SCROLLBACK,
            poll_ticks: 1,
        }
    }

    #[test]
    fn note_pane_text_tracks_change_and_detects_state() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        // silent shell command, no prompt → working
        ui.note_pane_text("id-kkk", "ra:bash.0", "bash", "kkk@host$ sleep 5", false);
        assert_eq!(
            ui.pane_state("id-kkk", "ra:bash.0"),
            Some(AgentState::Working)
        );
        // shell back at prompt, unchanged → idle
        ui.note_pane_text("id-kkk", "ra:bash.0", "bash", "kkk@host$", false);
        assert_eq!(ui.pane_state("id-kkk", "ra:bash.0"), Some(AgentState::Idle));
        // output changed since last sample → working
        ui.note_pane_text("id-kkk", "ra:bash.0", "bash", "kkk@host$\ntick 1", false);
        assert_eq!(
            ui.pane_state("id-kkk", "ra:bash.0"),
            Some(AgentState::Working)
        );
        // a question on screen → waiting
        ui.note_pane_text(
            "id-kkk", // the notes speak the id keyspace (wave 912)
            "ra:bash.0",
            "bash",
            "kkk@host$\nContinue? [y/n]",
            false,
        );
        assert_eq!(
            ui.pane_state("id-kkk", "ra:bash.0"),
            Some(AgentState::Waiting)
        );
        // dead pane → dead
        ui.note_pane_text("id-kkk", "ra:bash.0", "bash", "whatever", true);
        assert_eq!(ui.pane_state("id-kkk", "ra:bash.0"), Some(AgentState::Dead));
        // unknown pane / empty target → None
        assert_eq!(ui.pane_state("id-kkk", "nope"), None);
        assert_eq!(ui.pane_state("id-kkk", ""), None);
    }

    #[test]
    fn a_waiting_transition_announces_one_quiet_toast() {
        // The view is Hosts in bare_ui — the operator is not watching the
        // pane, so the transition into waiting may speak.
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.note_pane_text("id-kkk", "ra:bash.0", "bash", "kkk@host$ sleep 5", false);
        let n = ui.toasts.len();
        ui.note_pane_text(
            "id-kkk", // the notes speak the id keyspace (wave 912)
            "ra:bash.0",
            "bash",
            "kkk@host$\nContinue? [y/n]",
            false,
        );
        assert_eq!(
            ui.pane_state("id-kkk", "ra:bash.0"),
            Some(AgentState::Waiting)
        );
        assert_eq!(ui.toasts.len(), n + 1, "the transition speaks once");
        let t = ui.toasts.last().unwrap();
        assert!(
            t.text.contains("ra:bash.0") && t.text.contains("waits for you"),
            "the toast names the pane: {:?}",
            t.text
        );
        assert!(!t.err, "quiet — the loud red stays NEEDS YOU");
        // waiting → waiting with fresh text is the SAME transition: silence.
        ui.note_pane_text(
            "id-kkk", // the notes speak the id keyspace (wave 912)
            "ra:bash.0",
            "bash",
            "kkk@host$\nContinue? [y/n] (hit y)",
            false,
        );
        assert_eq!(ui.toasts.len(), n + 1, "no repeat while it waits");
    }

    #[test]
    fn the_first_sighting_of_a_waiting_pane_stays_silent() {
        // A pane that was already waiting before the first peek shows its
        // ◐ from the first frame — announcing it would re-tell history.
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.note_pane_text("id-kkk", "ra:q.0", "bash", "Continue? [y/n]", false);
        assert_eq!(ui.pane_state("id-kkk", "ra:q.0"), Some(AgentState::Waiting));
        assert!(
            ui.toasts.is_empty(),
            "seed is not news: toasts={:?}",
            ui.toasts
        );
    }

    #[test]
    fn the_watched_pane_takes_its_question_silently_and_a_sibling_speaks() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.view = View::Screen;
        {
            let mut b = ui.board.blocking_write();
            b.agents.push(crate::ui::direct_mode_tests::agent("kkk"));
        }
        ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
            target: "ra:bash.0".into(),
            pane_id: "ra:bash.0".into(),
            session: "ra".into(),
            window: "0".into(),
            command: "bash".into(),
            dead: false,
        }];
        ui.agent_idx = 0;
        ui.pane_idx = 0;
        // The aimed pane takes a question: it is already in front of the
        // operator — no toast.
        ui.note_pane_text("id-kkk", "ra:bash.0", "bash", "kkk@host$ sleep 5", false);
        ui.note_pane_text(
            "id-kkk", // the notes speak the id keyspace (wave 912)
            "ra:bash.0",
            "bash",
            "kkk@host$\nContinue? [y/n]",
            false,
        );
        assert_eq!(
            ui.pane_state("id-kkk", "ra:bash.0"),
            Some(AgentState::Waiting)
        );
        assert!(
            ui.toasts.is_empty(),
            "the watched pane stays silent: toasts={:?}",
            ui.toasts
        );
        // A SIBLING pane of the same host still announces — the operator
        // is watching ra:bash.0, not ra:sib.0.
        ui.panes.push(drover_core::remote_agents_shared::PaneInfo {
            target: "ra:sib.0".into(),
            pane_id: "ra:sib.0".into(),
            session: "ra".into(),
            window: "1".into(),
            command: "bash".into(),
            dead: false,
        });
        ui.note_pane_text("id-kkk", "ra:sib.0", "bash", "kkk@host$ sleep 5", false);
        ui.note_pane_text("id-kkk", "ra:sib.0", "bash", "kkk@host$\napprove?", false);
        assert_eq!(ui.toasts.len(), 1, "the sibling pane speaks");
        assert!(
            ui.toasts[0].text.contains("ra:sib.0"),
            "the sibling is the one named: {:?}",
            ui.toasts[0].text
        );
    }

    #[test]
    fn the_board_view_keeps_the_strip_peeks_running() {
        // Wave 787: the announce reads the peeks — a view that stops the
        // peeks stops the announce with it (found live: on the board the
        // pane took its question and nothing spoke, because the loop only
        // peeked Screen and Hosts).
        assert!(peek_covers(View::Screen));
        assert!(peek_covers(View::Hosts));
        assert!(
            peek_covers(View::Workflows),
            "the board must peek: the operator deep in the board is exactly \
             the reader the announce is for"
        );
    }

    #[test]
    fn an_answered_question_re_arms_the_announce_without_clear() {
        // Wave 788: the strip leaves ◐ the moment the shell is back at its
        // prompt (the answered question in the history no longer holds it)
        // — and a NEW question announces again. Live before the fix: ◐
        // stuck until /clear, and no announce could ever fire twice.
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.note_pane_text(
            "id-kkk", // the notes speak the id keyspace (wave 912)
            "ra:bash.0",
            "bash",
            "kkk@host$ read -p 'a? [y/n]' x\na? [y/n]",
            false,
        );
        assert_eq!(
            ui.pane_state("id-kkk", "ra:bash.0"),
            Some(AgentState::Waiting)
        );
        assert!(ui.toasts.is_empty(), "first sighting is a seed, not news");
        ui.note_pane_text(
            "id-kkk", // the notes speak the id keyspace (wave 912)
            "ra:bash.0",
            "bash",
            "kkk@host$ read -p 'a? [y/n]' x\na? [y/n]y\ngot=y\nkkk@host$",
            false,
        );
        assert_eq!(
            ui.pane_state("id-kkk", "ra:bash.0"),
            Some(AgentState::Idle),
            "the fresh prompt is the decisive word — ◐ must not stick"
        );
        ui.note_pane_text(
            "id-kkk", // the notes speak the id keyspace (wave 912)
            "ra:bash.0",
            "bash",
            "kkk@host$ read -p 'b? [y/n]' z\nb? [y/n]",
            false,
        );
        assert_eq!(
            ui.pane_state("id-kkk", "ra:bash.0"),
            Some(AgentState::Waiting)
        );
        assert_eq!(
            ui.toasts.len(),
            1,
            "the second question speaks — the answer re-armed the announce: {:?}",
            ui.toasts
        );
    }

    #[test]
    fn a_death_announces_loud_and_never_repeats() {
        // Wave 789: the transition into dead speaks LOUD — a workflow
        // waiting on that pane would otherwise stall silently for hours.
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.note_pane_text("id-kkk", "ra:x.0", "bash", "kkk@host$ sleep 5", false);
        assert!(ui.toasts.is_empty(), "the working seed is not news");
        ui.note_pane_text("id-kkk", "ra:x.0", "bash", "whatever", true);
        assert_eq!(ui.toasts.len(), 1, "the death speaks");
        let t = &ui.toasts[0];
        assert!(t.err, "death is the loud red");
        assert!(
            t.text.contains("ra:x.0") && t.text.contains("died"),
            "the toast names the pane: {:?}",
            t.text
        );
        // The same death peeked again: dead→dead is the same transition.
        ui.note_pane_text("id-kkk", "ra:x.0", "bash", "whatever", true);
        assert_eq!(ui.toasts.len(), 1, "dead→dead never repeats");
    }

    #[test]
    fn a_death_reported_by_the_list_first_announces_the_same_way() {
        // The pane-list's dead pins used to set prev=Dead SILENTLY, which
        // swallowed the death forever — the peek would then see dead→dead
        // and say nothing. Wave 789: both writers feed the one announcer.
        let mut ui = crate::ui::key_close_tests::bare_ui();
        {
            let mut b = ui.board.blocking_write();
            b.agents.push(crate::ui::direct_mode_tests::agent("kkk"));
        }
        ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
            target: "ra:gone.0".into(),
            pane_id: "ra:gone.0".into(),
            session: "ra".into(),
            window: "0".into(),
            command: "bash".into(),
            dead: false,
        }];
        ui.agent_idx = 0;
        ui.note_pane_text("id-kkk", "ra:gone.0", "bash", "kkk@host$ sleep 5", false);
        assert!(ui.toasts.is_empty(), "the alive seed is not news");
        // The LIST comes back with the pane dead — before any peek did.
        ui.drain_panes(
            "kkk".into(),
            Ok(vec![drover_core::remote_agents_shared::PaneInfo {
                target: "ra:gone.0".into(),
                pane_id: "ra:gone.0".into(),
                session: "ra".into(),
                window: "0".into(),
                command: "bash".into(),
                dead: true,
            }]),
        );
        assert_eq!(ui.toasts.len(), 1, "the list-first death speaks");
        assert!(ui.toasts[0].err, "loud, like every death");
        // The next list still carries the dead pane: the pin repeats — silence.
        ui.drain_panes(
            "kkk".into(),
            Ok(vec![drover_core::remote_agents_shared::PaneInfo {
                target: "ra:gone.0".into(),
                pane_id: "ra:gone.0".into(),
                session: "ra".into(),
                window: "0".into(),
                command: "bash".into(),
                dead: true,
            }]),
        );
        assert_eq!(ui.toasts.len(), 1, "the same death never repeats");
    }

    #[test]
    fn a_vanish_from_the_list_announces_the_death() {
        // kill-window/exit destroy the tmux window outright — the pane
        // never reports dead=true, it just LEAVES the list. The prune used
        // to drop its state silently (found live: the kill announced
        // nothing); wave 789: the vanish IS a death and speaks.
        let mut ui = crate::ui::key_close_tests::bare_ui();
        {
            let mut b = ui.board.blocking_write();
            b.agents.push(crate::ui::direct_mode_tests::agent("kkk"));
        }
        ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
            target: "ra:gone.0".into(),
            pane_id: "ra:gone.0".into(),
            session: "ra".into(),
            window: "0".into(),
            command: "bash".into(),
            dead: false,
        }];
        ui.agent_idx = 0;
        ui.note_pane_text("id-kkk", "ra:gone.0", "bash", "kkk@host$ sleep 5", false);
        assert!(ui.toasts.is_empty(), "the alive seed is not news");
        // The next list no longer carries the pane at all:
        ui.drain_panes("kkk".into(), Ok(vec![]));
        assert_eq!(ui.toasts.len(), 1, "the vanish speaks");
        assert!(ui.toasts[0].err, "loud, like every death");
        assert!(
            ui.toasts[0].text.contains("ra:gone.0") && ui.toasts[0].text.contains("died"),
            "{:?}",
            ui.toasts[0].text
        );
        // The state left with the pane: further lists have nothing to speak of.
        ui.drain_panes("kkk".into(), Ok(vec![]));
        assert_eq!(ui.toasts.len(), 1, "a vanished pane does not die twice");
    }

    #[test]
    fn a_typed_marker_never_announces_a_question() {
        // Wave 790: the shell ECHOES the operator's typing — a marker
        // inside the typed line is not a question, and the announce never
        // speaks for it (found live: `grep 'approve' …` held ◐ and
        // announced while the command ran silently).
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.note_pane_text(
            "id-kkk", // the notes speak the id keyspace (wave 912)
            "ra:sh.0",
            "bash",
            "kkk@host$ grep 'approve' todo.txt",
            false,
        );
        assert_eq!(
            ui.pane_state("id-kkk", "ra:sh.0"),
            Some(AgentState::Working)
        );
        assert!(
            ui.toasts.is_empty(),
            "the typed marker is not a question: {:?}",
            ui.toasts
        );
        // the program's OWN printed question still announces.
        ui.note_pane_text(
            "id-kkk", // the notes speak the id keyspace (wave 912)
            "ra:sh.0",
            "bash",
            "kkk@host$ grep 'approve' todo.txt\napprove the retry?",
            false,
        );
        assert_eq!(
            ui.pane_state("id-kkk", "ra:sh.0"),
            Some(AgentState::Waiting)
        );
        assert_eq!(ui.toasts.len(), 1, "the printed question speaks");
    }

    fn esc() -> KeyEvent {
        let mut k = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        k.kind = KeyEventKind::Press;
        k
    }

    fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        let mut k = KeyEvent::new(code, mods);
        k.kind = KeyEventKind::Press;
        k
    }

    /// Wave 637 (live find 636): HELP documents "ctrl+e (or End) snap to
    /// live", but `screen_keys` never handled `KeyCode::End` — a documented
    /// key that did nothing. The frame must not lie: End snaps exactly like
    /// ctrl+e and never leaks into the agent's input line.
    #[test]
    fn end_snaps_the_screen_to_live_and_never_leaks_into_the_input() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.view = View::Screen;
        ui.screen = (1..=30)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        ui.screen_h = 10;
        ui.scroll_by(i32::from(ui.max_scroll()));
        assert!(ui.scroll > 0, "precondition: scrolled back");
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, key(KeyCode::End, KeyModifiers::NONE)).unwrap();
        assert_eq!(ui.scroll, 0, "End snaps to live");
        assert!(
            ui.input.as_str().is_empty(),
            "End never types into the input line"
        );
        assert!(ui.modal.is_none(), "End opens nothing");
        // ctrl+e stays the same snap (pair regression on the same arm).
        ui.scroll_by(i32::from(ui.max_scroll()));
        assert!(ui.scroll > 0, "scrolled back again");
        handle_key(
            &mut ui,
            &board,
            key(KeyCode::Char('e'), KeyModifiers::CONTROL),
        )
        .unwrap();
        assert_eq!(ui.scroll, 0, "ctrl+e unchanged");
    }

    /// The 726 live find: the board's `/` filter is a typing context, but
    /// the global digit arm ran first — `w726` lost the `2` (same view,
    /// invisible) and `1` yanked the console to [screen] mid-word. While
    /// the filter types, digits are QUERY TEXT; with the filter closed
    /// they jump views (the unchanged contract).
    #[test]
    fn digits_type_into_the_board_filter_instead_of_switching_views() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.view = View::Workflows;
        ui.wf_filter.typing = true;
        let board = ui.board.blocking_read().clone();
        for ch in ['1', '2', '3'] {
            handle_key(&mut ui, &board, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
            assert_eq!(
                ui.view,
                View::Workflows,
                "`{ch}` must not switch the view while the filter types"
            );
            assert!(
                ui.wf_filter.text().contains(ch),
                "`{ch}` must land in the filter query"
            );
            assert!(ui.wf_filter.typing, "typing stays on");
        }
        // Esc closes the filter (the honest exit) — and THEN the digits
        // jump views again.
        handle_key(&mut ui, &board, esc()).unwrap();
        assert!(!ui.wf_filter.typing, "esc leaves the filter");
        handle_key(&mut ui, &board, key(KeyCode::Char('3'), KeyModifiers::NONE)).unwrap();
        assert_eq!(ui.view, View::Hosts, "closed filter: digits jump again");
    }

    /// Wave 637 (live find 636): the footer said "2 workflows" — a literal
    /// from the first commit, never wired to the board (0 on the board, 2 in
    /// the footer). The footer is the keys of the moment; the honest counts
    /// live in the header (hosts · active · needs-you). The pin: keys render,
    /// counts don't.
    #[test]
    fn the_screen_footer_carries_keys_not_counts() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let board = ui.board.blocking_read().clone();
        let backend = ratatui::backend::TestBackend::new(150, 44);
        let mut term = ratatui::Terminal::new(backend).unwrap();
        term.draw(|f| render(f, &board, &mut ui)).unwrap();
        let buf = term.backend().buffer();
        let footer: String = (0..150).map(|x| buf[(x, 43)].symbol()).collect();
        assert!(
            footer.contains("ctrl+q quit"),
            "the keys footer renders: {footer}"
        );
        assert!(
            !footer.contains("workflows"),
            "no counts in the keys footer: {footer}"
        );
    }

    /// Wave 650 (live find, NEEDS YOU under load): four parked runs made the
    /// badge "!! 4 need you" — a pluralized one-off while every other surface
    /// (toasts, the OSC9 notification, the screen-view box, README) keeps the
    /// fixed phrase. The badge is THE alarm: it says needs you, the same way,
    /// at any count.
    #[test]
    fn the_badge_says_needs_you_at_any_count() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let now = drover_core::now_ms();
        let mk = |id: &str, name: &str| drover_core::workflow::Workflow {
            id: id.into(),
            name: name.into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: true,
            state: "needs_human".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: now,
            state_changed_at: now,
            wake_at: None,
            fired_task_status: None,
        };
        {
            let mut b = ui.board.blocking_write();
            b.workflows = vec![
                mk("a", "w650a"),
                mk("b", "w650b"),
                mk("c", "w650c"),
                mk("m", "w650m"),
            ];
        }
        let board = ui.board.blocking_read().clone();
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 44)).unwrap();
        term.draw(|f| render(f, &board, &mut ui)).unwrap();
        let buf = term.backend().buffer();
        let header: String = (0..150).map(|x| buf[(x, 0)].symbol()).collect();
        assert!(
            header.contains("!! 4 needs you"),
            "the fixed phrase at any count: {header}"
        );
        assert!(
            !header.contains("4 need you"),
            "no pluralized one-off: {header}"
        );
    }

    /// Wave 637 (live find 636): README, the host card title and the [3]
    /// footer document `m model`; HELP (F1) omitted it. The discoverability
    /// surface must carry the same verb set as the surfaces it explains.
    #[test]
    fn help_documents_every_hosts_view_verb() {
        for verb in [
            "m model",
            "K key",
            "d re-scan",
            "/ search",
            "S search the whole fleet",
        ] {
            assert!(crate::help::HELP.contains(verb), "HELP carries `{verb}`");
        }
    }

    /// Wave 640 (live find): the arm form's popup was a static 14 rows while
    /// its content wraps to 15–17 — on the STANDARD 150×44 a gated re-arm
    /// (`R` on an ended gated workflow) hid the gate row below the fold at
    /// focus 0, the very field that says a human must approve. The popup
    /// now sizes itself from its rows' wrap math (`form_height`).
    #[test]
    fn the_gated_rearm_form_shows_its_gate_row_at_the_standard_size() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        ui.view = View::Workflows;
        ui.modal = Some(Modal::ArmForm(ArmFormData {
            field: 0,
            name: TextEditor::from("w640-base"),
            dst: TextEditor::from("local"),
            prompt: TextEditor::from("reply with the single token BASE640_OK and nothing else"),
            verify: TextEditor::new("", true),
            verify_on: TextEditor::new("", true),
            max_iter: TextEditor::from("1"),
            wake_in: TextEditor::new("", true),
            join_any: false,
            gate: true,
            src: TextEditor::new("", true),
        }));
        let frame = form_frame(&mut ui);
        assert!(
            frame.contains("gate    YES — parked for a human"),
            "the gate row renders without any scrolling:\n{frame}"
        );
    }

    /// Same class: the fresh arm form (gate off) fits entirely too — the
    /// submit hint used to be the budget's first casualty even at 150×44.
    #[test]
    fn the_fresh_arm_form_shows_its_submit_hint() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        ui.view = View::Workflows;
        ui.modal = Some(Modal::ArmForm(ArmFormData {
            field: 0,
            name: TextEditor::new("", true),
            dst: TextEditor::new("", true),
            prompt: TextEditor::new("", true),
            verify: TextEditor::new("", true),
            verify_on: TextEditor::new("", true),
            max_iter: TextEditor::new("", true),
            wake_in: TextEditor::new("", true),
            join_any: false,
            gate: false,
            src: TextEditor::new("", true),
        }));
        let frame = form_frame(&mut ui);
        assert!(
            frame.contains("tab next · ⏎ arm · esc cancel"),
            "the submit hint renders at the standard size:\n{frame}"
        );
    }

    /// The other stretched popups carry their tails too: the pane form's
    /// "name optional (defaults to the cli)" and the key form's "esc
    /// cancel" were the fold's regular victims at the static heights.
    #[test]
    fn the_pane_and_key_forms_show_their_tail_hints() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        ui.view = View::Screen;
        ui.modal = Some(Modal::PaneForm {
            field: 0,
            agent: TextEditor::from("local"),
            name: TextEditor::new("", true),
            cli_idx: 0,
            clis: vec![0],
            job: None,
        });
        let frame = form_frame(&mut ui);
        assert!(
            frame.contains("name optional (defaults to") && frame.contains("the cli)"),
            "the pane form's name hint renders (wrapped):\n{frame}"
        );
        ui.modal = Some(Modal::KeyForm {
            agent: "local".into(),
            kind: AgentKind::Opencode,
            provider: "openrouter".into(),
            value: TextEditor::new("", true),
        });
        let frame = form_frame(&mut ui);
        assert!(
            frame.contains("esc cancel"),
            "the key form's esc hint renders:\n{frame}"
        );
    }

    /// Wave 804: the key form's editor renders BULLETS — the hint
    /// "(shown masked: the key never renders in full)" used to lie (the
    /// raw text rode form_line and the whole secret sat in the frame).
    /// Pinned through a REAL frame render, paste included.
    #[test]
    fn the_key_form_never_renders_the_secret() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        ui.modal = Some(Modal::KeyForm {
            agent: "local".into(),
            kind: AgentKind::Opencode,
            provider: "openrouter".into(),
            value: TextEditor::from("sk-abc123def456ghi789"),
        });
        let frame = form_frame(&mut ui);
        assert!(
            !frame.contains("abc123def456"),
            "the secret leaks into the frame:\n{frame}"
        );
        assert!(
            !frame.contains("sk-"),
            "the key's head leaks into the frame:\n{frame}"
        );
        assert!(
            frame.matches('•').count() >= 21,
            "one bullet per character of the key:\n{frame}"
        );
        assert!(
            frame.contains("(shown masked: the key never renders in full)"),
            "the hint stays:\n{frame}"
        );
    }

    /// Wave 642 (live find 641): the pickers sat in the PERCENT bucket
    /// (`centered(60, 50)`) and a percent height clips the modal's OWN
    /// rows when the content grows — the src picker's keys line was below
    /// the fold at the STANDARD 150×44. Heights are now content-sized
    /// (`picker_popup`); the elastic scrollers keep the percent bucket.
    #[test]
    fn the_src_picker_shows_its_keys_line_at_the_standard_size() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        ui.view = View::Workflows;
        let mut form = ArmFormData {
            field: 8,
            name: TextEditor::new("", true),
            dst: TextEditor::from("local"),
            prompt: TextEditor::new("", true),
            verify: TextEditor::new("", true),
            verify_on: TextEditor::new("", true),
            max_iter: TextEditor::new("", true),
            wake_in: TextEditor::new("", true),
            join_any: false,
            gate: false,
            src: TextEditor::new("", true),
        };
        form.dst = TextEditor::from("local");
        ui.modal = Some(Modal::SrcPicker(SrcPickerState {
            form,
            agent: "local".into(),
            hosts: vec!["local".into()],
            host_idx: 0,
            tasks: (0..40u16)
                .map(|i| drover_core::remote_agents_shared::AutonomousTask {
                    id: format!("t{i}"),
                    initiator: None,
                    prompt: format!("task {i}"),
                    status: drover_core::remote_agents_shared::TaskStatus::Done,
                    result: None,
                    error: None,
                    created_at: 1,
                    started_at: None,
                    finished_at: None,
                    exit_code: None,
                })
                .collect(),
            picked: vec![],
            cursor: 0,
            query: TextEditor::new("", true),
            typing: false,
            win: 0,
        }));
        let frame = form_frame(&mut ui);
        assert!(
            frame.contains("PgUp/PgDn page"),
            "the src picker's keys line renders (the 641 live find):\n{frame}"
        );
    }

    /// Same class, the other three fixed-content modals: the dialogs tail
    /// counter, the model hint and the confirm keys all fit their popup
    /// now — and stay visible when the terminal is SHORTER than the old
    /// percent would have cared about.
    #[test]
    fn the_dialogs_models_and_confirm_modals_fit_their_rows() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        ui.view = View::Hosts;
        use drover_core::remote_agents_shared::SessionMeta;
        let mk = |id: &str| SessionMeta {
            provider: "opencode".into(),
            id: id.into(),
            title: format!("dialog {id}"),
            updated: 0,
            cwd: Some("/tmp".into()),
            resumable: true,
        };
        let sessions: Vec<SessionMeta> = (0..40).map(|i| mk(&format!("s{i}"))).collect();
        ui.modal = Some(Modal::DialogPicker {
            query: crate::text_editor::TextEditor::new("", false),
            typing: false,
            win: 0,
            agent: "local".into(),
            agent_id: "aid".into(),
            sessions,
            active: vec![],
            cursor: 0,
        });
        let frame = form_frame(&mut ui);
        assert!(
            frame.contains("… 14 of 40"),
            "the dialogs tail renders in the popup:\n{frame}"
        );
        ui.modal = Some(Modal::ModelPicker(crate::model_picker::ModelPickerState {
            query: crate::text_editor::TextEditor::new("", false),
            typing: false,
            win: 0,
            agent: "local".into(),
            kind: AgentKind::Opencode,
            models: (0..30).map(|i| format!("opencode/model-{i:02}")).collect(),
            current: None,
            cursor: 0,
            job: None,
        }));
        let frame = form_frame(&mut ui);
        assert!(
            frame.contains("a letter jumps to its first match · / filters the list"),
            "the model picker's hint renders:\n{frame}"
        );
        ui.modal = Some(Modal::Confirm {
            question: "cancel workflow 'w642'?".into(),
            then_do: Box::new(Action::CancelWorkflow {
                id: "w642".into(),
                name: "w642".into(),
            }),
            restore: None,
        });
        let frame = form_frame(&mut ui);
        assert!(
            frame.contains("y yes · any other key no") && frame.contains("cancel workflow 'w642'?"),
            "the confirm question and keys render:\n{frame}"
        );
    }

    /// Wave 944 (the screen's x-word reaches the info reader): the help's
    /// hand-wrapped lines SLICE at narrow widths and the tails are
    /// unreachable (the help has no horizontal reader) — an unstated cut
    /// hides content forever. The title names the cut (` x{N}+`, the
    /// screen's badge word) whenever any info row exceeds the slice.
    /// Wave 945 restored the hand-wrap contract (every line ≤ 72): the
    /// STANDARD slice (73) now fits the real help and reads bare — the
    /// badge speaks only where the geometry is genuinely below contract
    /// (60 cols → slice 55 < 72).
    #[test]
    fn the_info_title_speaks_the_crop_at_narrow_geometry() {
        let (mut ui, _cap) = direct_mode_tests::ui_with_engine();
        ui.modal = Some(Modal::Info {
            title: " help ".into(),
            body: crate::help::HELP.into(),
            scroll: 0,
        });
        let wide = form_frame_at(&mut ui, 150, 44);
        assert!(
            wide.contains("┌ help ─"),
            "the standard help honors the contract (≤72 ≤ slice 73) — bare:\n{wide}"
        );
        let narrow = form_frame_at(&mut ui, 60, 16);
        assert!(
            narrow.contains(" help  x55+"),
            "below contract the cut is named with the family x-word:\n{narrow}"
        );
        // A body that fits both ways reads bare — the badge never lies.
        ui.modal = Some(Modal::Info {
            title: " help ".into(),
            body: "short body".into(),
            scroll: 0,
        });
        let bare = form_frame_at(&mut ui, 150, 44);
        assert!(
            bare.contains("┌ help ─"),
            "a fitting info reads bare:\n{bare}"
        );
    }

    /// Wave 644 (live find): the palette was the LAST fixed-content modal in
    /// the percent bucket (`centered(44, 50)`): at the STANDARD 150×44 the
    /// popup carried ~8 dead rows under its hint, and on a short terminal
    /// `j` could move the cursor onto items the fold had clipped (blind
    /// Enter). The popup sizes from its own rows now (`popup_height`) — the
    /// hint is the last inner row, the border hugs it.
    /// The palette popup hugs its rows at the standard size (wave 644 —
    /// the 642 lesson's last straggler): the popup sizes from its own rows
    /// now (`popup_height`) — the hint is the last inner row, the border
    /// hugs it.
    #[test]
    fn the_palette_popup_hugs_its_rows_at_the_standard_size() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        ui.view = View::Workflows;
        ui.modal = Some(Modal::Palette {
            items: crate::palette::cmds_for(true),
            query: crate::text_editor::TextEditor::default(),
            cursor: 0,
        });
        let frame = form_frame(&mut ui);
        let lines: Vec<&str> = frame.lines().collect();
        let (hint_row, hint_col) = lines
            .iter()
            .enumerate()
            .find_map(|(i, l)| {
                l.find("type to filter")
                    .map(|b| (i, l[..b].chars().count()))
            })
            .expect("the palette hint renders at 150x44");
        // The width is the same elastic 44% the geometry arm computes; the
        // hint is the popup's last inner row, so the row below is the
        // popup's own bottom border (before the fix, percent rows sat
        // between them).
        let w = crate::palette::popup_width(150) as usize;
        let chars: Vec<char> = lines[hint_row + 1].chars().collect();
        let x = hint_col - 1; // the popup's left border (rows start one col in)
        assert_eq!(chars[x], '└', "the border hugs the hint:\n{frame}");
        assert_eq!(chars[x + w - 1], '┘', "the border hugs the hint:\n{frame}");
        assert!(
            chars[x + 1..x + w - 1].iter().all(|&c| c == '─'),
            "the border hugs the hint (no dead rows below):\n{frame}"
        );
    }

    /// Wave 645 (live find): on a NARROW terminal the pickers' elastic
    /// percent width cut their own header hints mid-phrase — the palette
    /// lost its `close` (`…⏎ run · esc`), the dialogs and model hints
    /// wrapped onto a second line. The popup width now fits the popup's
    /// own rows (the elastic percent is only the floor): at 100×26 every
    /// hint renders whole, on one line.
    #[test]
    fn the_picker_hints_survive_a_narrow_terminal() {
        use drover_core::remote_agents_shared::SessionMeta;
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        ui.view = View::Hosts;

        ui.modal = Some(Modal::Palette {
            items: crate::palette::cmds_for(true),
            query: crate::text_editor::TextEditor::default(),
            cursor: 0,
        });
        let frame = form_frame_at(&mut ui, 100, 26);
        assert!(
            frame.contains("⏎ run · esc close"),
            "the palette hint renders whole at 100x26:\n{frame}"
        );

        let mk = |id: &str| SessionMeta {
            provider: "opencode".into(),
            id: id.into(),
            title: "(без названия)".into(),
            updated: 1,
            cwd: None,
            resumable: true,
        };
        ui.modal = Some(Modal::DialogPicker {
            query: crate::text_editor::TextEditor::new("", false),
            typing: false,
            win: 0,
            agent: "local".into(),
            agent_id: "aid".into(),
            sessions: (0..40).map(|i| mk(&format!("s{i}"))).collect(),
            active: vec![],
            cursor: 0,
        });
        let frame = form_frame_at(&mut ui, 100, 26);
        assert!(
            frame.contains("g/G ends · ⏎ resume · esc cancel"),
            "the dialogs hint renders whole at 100x26:\n{frame}"
        );

        ui.modal = Some(Modal::ModelPicker(crate::model_picker::ModelPickerState {
            query: crate::text_editor::TextEditor::new("", false),
            typing: false,
            win: 0,
            agent: "local".into(),
            kind: AgentKind::Opencode,
            models: (0..30).map(|i| format!("opencode/model-{i:02}")).collect(),
            current: None,
            cursor: 0,
            job: None,
        }));
        let frame = form_frame_at(&mut ui, 100, 26);
        assert!(
            frame.contains("⏎ set · esc cancel"),
            "the model hint renders whole at 100x26:\n{frame}"
        );
    }

    /// Wave 643: the history-search hits page like every other list (the
    /// wave-10 pattern via `page_cursor`): PgUp/PgDn move HITS_VISIBLE rows
    /// with a clamp, g/G jump the ends, ⏎/esc keep their contracts. On the
    /// real `handle_key` routing.
    #[test]
    fn search_hits_page_jump_and_keep_their_contracts() {
        use drover_core::remote_agents_shared::SessionSearchHit;
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        ui.view = View::Workflows;
        let mk = |i: usize| SessionSearchHit {
            provider: "opencode".into(),
            session_id: format!("s{i}"),
            title: format!("dialog {i}"),
            role: "user".into(),
            snippet: format!("match {i}"),
            ts: None,
            seq: i as u32,
            score: 1.0,
            match_count: 1,
            cwd: None,
        };
        let hits: Vec<SessionSearchHit> = (0..30).map(mk).collect();
        let board = ui.board.blocking_read().clone();
        let open = |ui: &mut Ui, cursor: usize| {
            ui.modal = Some(Modal::SearchHits {
                agent: "local".into(),
                hits: hits.clone(),
                cursor,
                win: 0,
            });
        };
        let cursor_of = |ui: &Ui| match &ui.modal {
            Some(Modal::SearchHits { cursor, .. }) => *cursor,
            other => panic!("the hits stay, got {other:?}"),
        };
        open(&mut ui, 0);
        handle_key(&mut ui, &board, key(KeyCode::PageDown, KeyModifiers::NONE)).unwrap();
        assert_eq!(
            cursor_of(&ui),
            crate::transcript::HITS_VISIBLE,
            "one page down"
        );
        open(&mut ui, 29);
        handle_key(&mut ui, &board, key(KeyCode::PageDown, KeyModifiers::NONE)).unwrap();
        assert_eq!(cursor_of(&ui), 29, "clamped at the last hit");
        open(&mut ui, 29);
        handle_key(&mut ui, &board, key(KeyCode::Char('g'), KeyModifiers::NONE)).unwrap();
        assert_eq!(cursor_of(&ui), 0, "g = first hit");
        open(&mut ui, 0);
        handle_key(&mut ui, &board, key(KeyCode::Char('G'), KeyModifiers::NONE)).unwrap();
        assert_eq!(cursor_of(&ui), 29, "G = last hit");
        open(&mut ui, 5);
        handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
        assert!(ui.modal.is_none(), "esc still closes the hits");
    }

    /// Full-frame text of the standard 150×44 stand with the current modal.
    fn form_frame(ui: &mut Ui) -> String {
        form_frame_at(ui, 150, 44)
    }

    /// Full-frame text at an arbitrary size (the narrow-terminal pins of
    /// wave 645 live at 100×26).
    fn form_frame_at(ui: &mut Ui, w: u16, h: u16) -> String {
        let board = ui.board.blocking_read().clone();
        let backend = ratatui::backend::TestBackend::new(w, h);
        let mut term = ratatui::Terminal::new(backend).unwrap();
        term.draw(|f| render(f, &board, ui)).unwrap();
        let buf = term.backend().buffer();
        (0..h)
            .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn modals() -> Vec<(&'static str, Modal)> {
        vec![
            (
                "PaneForm",
                Modal::PaneForm {
                    field: 0,
                    agent: TextEditor::from("local"),
                    name: TextEditor::new("", true),
                    cli_idx: 0,
                    clis: vec![0],
                    job: None,
                },
            ),
            (
                "ArmForm",
                Modal::ArmForm(ArmFormData {
                    join_any: false,
                    field: 0,
                    name: TextEditor::new("", true),
                    dst: TextEditor::new("", true),
                    prompt: TextEditor::new("", true),
                    verify: TextEditor::new("", true),
                    verify_on: TextEditor::new("", true),
                    max_iter: TextEditor::new("", true),
                    wake_in: TextEditor::new("", true),
                    gate: false,
                    src: TextEditor::new("", true),
                }),
            ),
            (
                "SendForm",
                Modal::SendForm {
                    field: 0,
                    to: TextEditor::from("local"),
                    topic: TextEditor::new("", true),
                    payload: TextEditor::new("", true),
                    inbox_return: None,
                },
            ),
            (
                "ModelPicker",
                Modal::ModelPicker(crate::model_picker::ModelPickerState {
                    agent: "local".into(),
                    kind: AgentKind::Opencode,
                    models: vec!["openrouter/x".into(), "openrouter/y".into()],
                    current: None,
                    cursor: 0,
                    job: None,
                    query: crate::text_editor::TextEditor::new("", false),
                    typing: false,
                    win: 0,
                }),
            ),
            (
                "ModelPicker (loading)",
                Modal::ModelPicker(crate::model_picker::ModelPickerState {
                    agent: "local".into(),
                    kind: AgentKind::Opencode,
                    models: Vec::new(),
                    current: None,
                    cursor: 0,
                    job: Some(9),
                    query: crate::text_editor::TextEditor::new("", false),
                    typing: false,
                    win: 0,
                }),
            ),
            (
                "KeyForm",
                Modal::KeyForm {
                    agent: "local".into(),
                    kind: AgentKind::Opencode,
                    provider: "openrouter".into(),
                    value: TextEditor::new("", true),
                },
            ),
            (
                "ModelForm",
                Modal::ModelForm {
                    agent: "local".into(),
                    kind: AgentKind::Opencode,
                    value: TextEditor::new("", true),
                },
            ),
            (
                "DialogPicker",
                Modal::DialogPicker {
                    agent: "local".into(),
                    agent_id: "aid".into(),
                    sessions: vec![drover_core::remote_agents_shared::SessionMeta {
                        provider: "opencode".into(),
                        id: "ses_1".into(),
                        title: "t".into(),
                        updated: 0,
                        cwd: None,
                        resumable: true,
                    }],
                    active: Vec::new(),
                    cursor: 0,
                    query: crate::text_editor::TextEditor::new("", false),
                    typing: false,
                    win: 0,
                },
            ),
            (
                "ResumeForm",
                Modal::ResumeForm {
                    agent: "local".into(),
                    provider: "opencode".into(),
                    id: "ses_1".into(),
                    title: "t".into(),
                    prompt: TextEditor::new("", true),
                },
            ),
            (
                "SearchForm",
                Modal::SearchForm {
                    agent: "local".into(),
                    query: TextEditor::new("", true),
                },
            ),
            (
                "SearchHits",
                Modal::SearchHits {
                    agent: "local".into(),
                    hits: vec![],
                    cursor: 0,
                    win: 0,
                },
            ),
            (
                "FleetSearchForm",
                Modal::FleetSearchForm {
                    query: TextEditor::new("", true),
                },
            ),
            (
                "FleetHits",
                Modal::FleetHits {
                    rows: vec![crate::fleet_search::FleetRow {
                        agent: "local".into(),
                        hit: sample_hit(),
                    }],
                    cursor: 0,
                    notes: Vec::new(),
                    win: 0,
                },
            ),
            // FleetTranscript is deliberately absent (like TranscriptView /
            // SrcPicker): Esc goes BACK to the fleet hits — "still a modal"
            // is the contract there, pinned by a dedicated routing test.
            (
                "Confirm",
                Modal::Confirm {
                    question: "sure?".into(),
                    then_do: Box::new(Action::CancelWorkflow {
                        id: "x".into(),
                        name: "x".into(),
                    }),
                    restore: None,
                },
            ),
            (
                "Info",
                Modal::Info {
                    title: "t".into(),
                    body: "b".into(),
                    scroll: 0,
                },
            ),
            (
                "TaskTranscript",
                Modal::TaskTranscript {
                    verify: Vec::new(),
                    wf_id: None,
                    verify_ts: 0,
                    wf_name: "w".into(),
                    agent: "local".into(),
                    task: Some(sample_task()),
                    scroll: 0,
                    hx: 0,
                    receipt: None,
                    job: None,
                    restore: None,
                },
            ),
            (
                "TaskTranscript (loading)",
                Modal::TaskTranscript {
                    verify: Vec::new(),
                    wf_id: None,
                    verify_ts: 0,
                    wf_name: "w".into(),
                    agent: "local".into(),
                    task: None,
                    scroll: 0,
                    hx: 0,
                    receipt: None,
                    job: Some(9),
                    restore: None,
                },
            ),
            (
                "Inbox",
                Modal::Inbox {
                    mail: Vec::new(),
                    cursor: 0,
                    query: crate::text_editor::TextEditor::default(),
                    typing: false,
                },
            ),
            (
                "EnvelopeDetail",
                Modal::EnvelopeDetail {
                    env: drover_core::envelope::Envelope {
                        id: "e".into(),
                        to_agent: "local".into(),
                        topic: "t".into(),
                        payload: "p".into(),
                        from: "drover-kkk".into(),
                        state: "replied".into(),
                        task_id: None,
                        reply: Some("r".into()),
                        created_at: 1,
                        delivered_at: None,
                        delivery_note: None,
                    },
                    scroll: 0,
                    hx: 0,
                    row: 0,
                    query: crate::text_editor::TextEditor::default(),
                },
            ),
            (
                "Palette",
                Modal::Palette {
                    items: palette::workflow_cmds(),
                    query: crate::text_editor::TextEditor::default(),
                    cursor: 0,
                },
            ),
            (
                "Journal",
                Modal::Journal {
                    can_stop: false,
                    can_read: false,
                    entries: vec![
                        drover_core::board::JournalLine {
                            t: 0,
                            agent: Some("kkk".into()),
                            line: "host joined".into(),
                        },
                        drover_core::board::JournalLine {
                            t: 0,
                            agent: None,
                            line: "connected · session ab12".into(),
                        },
                    ],
                    query: crate::text_editor::TextEditor::default(),
                    cursor: 0,
                    hx: 0,
                },
            ),
            (
                "Settings",
                Modal::Settings {
                    cfg: drover_core::config::UiConfig::default(),
                },
            ),
        ]
    }

    fn sample_task() -> drover_core::remote_agents_shared::AutonomousTask {
        drover_core::remote_agents_shared::AutonomousTask {
            id: "t-1".into(),
            initiator: None,
            prompt: "p".into(),
            status: drover_core::remote_agents_shared::TaskStatus::Done,
            result: Some("all green".into()),
            error: None,
            created_at: 0,
            started_at: None,
            finished_at: None,
            exit_code: Some(0),
        }
    }

    fn sample_hit() -> drover_core::remote_agents_shared::SessionSearchHit {
        drover_core::remote_agents_shared::SessionSearchHit {
            provider: "opencode".into(),
            session_id: "s1".into(),
            title: "dialog".into(),
            role: "user".into(),
            snippet: "match".into(),
            ts: None,
            seq: 0,
            score: 1.0,
            match_count: 1,
            cwd: None,
        }
    }

    #[test]
    fn esc_closes_every_modal_for_real() {
        let board = drover_core::board::shared();
        let board = board.blocking_read().clone();
        for (name, modal) in modals() {
            let mut ui = crate::ui::key_close_tests::bare_ui();
            ui.modal = Some(modal);
            let m = ui.modal.clone().unwrap();
            modal_key(&mut ui, &board, m, &esc()).unwrap();
            let still_open = ui.modal.is_some();
            // Esc on a transcript goes BACK to the hits (still a modal), Esc
            // on the src picker (P3 #10) goes BACK to the arm form (the
            // typed fields are carried — never dropped), and Esc on the
            // envelope detail (wave 62) goes BACK to the inbox (the mail
            // list re-derives from the board) — the three deliberate
            // exceptions, and none is in this list.
            if name == "EnvelopeDetail" {
                assert!(
                    matches!(ui.modal, Some(Modal::Inbox { .. })),
                    "{name}: Esc returns to the inbox (the documented exception)"
                );
                continue;
            }
            assert!(
                !still_open,
                "{name}: Esc must close the modal, it stayed open"
            );
        }
    }

    #[test]
    fn esc_exits_copy_mode_for_real() {
        // Same guard class as modals: a copy-mode state that survives Esc
        // would eat every key on the screen view ("dead keyboard").
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.view = View::Screen;
        ui.screen = "hello world\nsecond line".into();
        ui.screen_h = 10;
        ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
            target: "ra:1.0".into(),
            pane_id: "%1".into(),
            session: "ra".into(),
            window: "1".into(),
            command: "bash".into(),
            dead: false,
        }];
        let board = drover_core::board::shared();
        let board = board.blocking_read().clone();
        // Enter with ctrl+y on the screen view.
        handle_key(
            &mut ui,
            &board,
            key(KeyCode::Char('y'), KeyModifiers::CONTROL),
        )
        .unwrap();
        assert!(ui.copy.is_some(), "ctrl+y must enter copy mode");
        // Movement does NOT leak into pane input, and does not exit.
        handle_key(&mut ui, &board, key(KeyCode::Char('j'), KeyModifiers::NONE)).unwrap();
        assert!(ui.copy.is_some());
        assert!(
            ui.input.as_str().is_empty(),
            "copy mode must not type into the pane"
        );
        // Esc closes it for real.
        handle_key(&mut ui, &board, esc()).unwrap();
        assert!(ui.copy.is_none(), "Esc must exit copy mode");
        // And ordinary typing works again afterwards.
        handle_key(&mut ui, &board, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
        assert_eq!(ui.input.as_str(), "x");
    }

    #[test]
    fn copy_search_jumps_repeats_and_esc_cancels_the_prompt_not_copy_mode() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.view = View::Screen;
        ui.screen = "alpha err beta\nmid err tail\nplain".into();
        ui.screen_h = 10;
        ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
            target: "ra:1.0".into(),
            pane_id: "%1".into(),
            session: "ra".into(),
            window: "1".into(),
            command: "bash".into(),
            dead: false,
        }];
        let board = drover_core::board::shared();
        let board = board.blocking_read().clone();
        let k = |c: KeyCode| key(c, KeyModifiers::NONE);
        handle_key(
            &mut ui,
            &board,
            key(KeyCode::Char('y'), KeyModifiers::CONTROL),
        )
        .unwrap();
        assert!(ui.copy.is_some(), "ctrl+y must enter copy mode");
        // `/` opens the prompt; typed chars land in it, NOT in the pane.
        handle_key(&mut ui, &board, k(KeyCode::Char('/'))).unwrap();
        assert_eq!(ui.copy_search.as_deref(), Some(""));
        for c in "err".chars() {
            handle_key(&mut ui, &board, k(KeyCode::Char(c))).unwrap();
        }
        assert_eq!(ui.copy_search.as_deref(), Some("err"));
        assert!(
            ui.input.as_str().is_empty(),
            "the prompt must not type into the pane"
        );
        // Enter commits: prompt closes, cursor lands on the first match
        // ("alpha err beta": col 6), footer indicator 1/2.
        handle_key(&mut ui, &board, k(KeyCode::Enter)).unwrap();
        assert!(ui.copy.is_some());
        assert!(ui.copy_search.is_none());
        assert_eq!(ui.copy.unwrap().cursor, Pos { row: 0, col: 6 });
        assert_eq!(ui.copy_hit, Some((0, 2)));
        // `n` repeats forward: the second match (row 1, col 4), 2/2.
        handle_key(&mut ui, &board, k(KeyCode::Char('n'))).unwrap();
        assert_eq!(ui.copy.unwrap().cursor, Pos { row: 1, col: 4 });
        assert_eq!(ui.copy_hit, Some((1, 2)));
        // `N` goes back.
        handle_key(&mut ui, &board, k(KeyCode::Char('N'))).unwrap();
        assert_eq!(ui.copy.unwrap().cursor, Pos { row: 0, col: 6 });
        assert_eq!(ui.copy_hit, Some((0, 2)));
        // Esc cancels the PROMPT first — copy mode must survive it.
        handle_key(&mut ui, &board, k(KeyCode::Char('/'))).unwrap();
        assert!(ui.copy_search.is_some());
        handle_key(&mut ui, &board, esc()).unwrap();
        assert!(ui.copy_search.is_none(), "Esc cancels the prompt");
        assert!(ui.copy.is_some(), "copy mode stays open after the prompt");
        // Empty prompt + Enter: closes without jumping or inventing a query.
        handle_key(&mut ui, &board, k(KeyCode::Char('/'))).unwrap();
        handle_key(&mut ui, &board, k(KeyCode::Enter)).unwrap();
        assert!(ui.copy_search.is_none());
        assert_eq!(ui.copy_last.as_deref(), Some("err"), "no phantom query");
        // Second Esc leaves copy mode for real (and the search state with it).
        handle_key(&mut ui, &board, esc()).unwrap();
        assert!(ui.copy.is_none());
        assert!(ui.copy_search.is_none() && ui.copy_last.is_none() && ui.copy_hit.is_none());
        // Ordinary typing works again.
        handle_key(&mut ui, &board, k(KeyCode::Char('x'))).unwrap();
        assert_eq!(ui.input.as_str(), "x");
    }

    #[test]
    fn copy_search_without_a_query_toasts_and_exit_clears_the_state() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.view = View::Screen;
        ui.screen = "one err two".into();
        ui.screen_h = 10;
        ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
            target: "ra:1.0".into(),
            pane_id: "%1".into(),
            session: "ra".into(),
            window: "1".into(),
            command: "bash".into(),
            dead: false,
        }];
        let board = drover_core::board::shared();
        let board = board.blocking_read().clone();
        let k = |c: KeyCode| key(c, KeyModifiers::NONE);
        handle_key(&mut ui, &board, k(KeyCode::F(2))).unwrap();
        // `n` before any `/`: no crash, an honest toast.
        handle_key(&mut ui, &board, k(KeyCode::Char('n'))).unwrap();
        assert!(ui.copy.is_some());
        assert!(
            ui.toasts.iter().any(|t| t.text.contains("no search yet")),
            "toast says what happened"
        );
        // Search a needle that does not match: a toast, no stale indicator.
        handle_key(&mut ui, &board, k(KeyCode::Char('/'))).unwrap();
        handle_key(&mut ui, &board, k(KeyCode::Char('z'))).unwrap();
        handle_key(&mut ui, &board, k(KeyCode::Enter)).unwrap();
        assert!(
            ui.toasts.iter().any(|t| t.text.contains("no match")),
            "no match is said, not silent"
        );
        assert!(ui.copy_hit.is_none());
        // yank exits via exit_copy: nothing of the search survives.
        ui.copy_last = Some("err".into());
        ui.copy_hit = Some((0, 1));
        handle_key(&mut ui, &board, k(KeyCode::Char('y'))).unwrap();
        assert!(ui.copy.is_none(), "y yanks and exits");
        assert!(ui.copy_last.is_none() && ui.copy_hit.is_none());
    }

    #[test]
    fn copy_mode_yank_copies_and_exits() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.view = View::Screen;
        ui.screen = "alpha\nbeta".into();
        ui.screen_h = 10;
        ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
            target: "ra:1.0".into(),
            pane_id: "%1".into(),
            session: "ra".into(),
            window: "1".into(),
            command: "bash".into(),
            dead: false,
        }];
        let board = drover_core::board::shared();
        let board = board.blocking_read().clone();
        handle_key(&mut ui, &board, key(KeyCode::F(2), KeyModifiers::NONE)).unwrap();
        assert!(ui.copy.is_some(), "F2 must enter copy mode");
        handle_key(&mut ui, &board, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
        assert!(ui.copy.is_none(), "y yanks and exits copy mode");
        assert!(
            ui.toasts.iter().any(|t| t.text.contains("copied")),
            "toast says what happened"
        );
    }

    /// Wave 30: `V` starts a whole-line selection — the yank carries WHOLE
    /// lines (with the trailing newline), and `v` inside drops to char-wise
    /// while `V` again leaves selection. On the real handler.
    #[test]
    fn capital_v_selects_whole_lines_and_yanks_them() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.view = View::Screen;
        ui.screen = "first row here\nsecond row\nthird".into();
        ui.screen_h = 10;
        ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
            target: "ra:1.0".into(),
            pane_id: "%1".into(),
            session: "ra".into(),
            window: "1".into(),
            command: "bash".into(),
            dead: false,
        }];
        let board = drover_core::board::shared();
        let board = board.blocking_read().clone();
        handle_key(&mut ui, &board, key(KeyCode::F(2), KeyModifiers::NONE)).unwrap();
        handle_key(&mut ui, &board, key(KeyCode::Char('g'), KeyModifiers::NONE)).unwrap();
        handle_key(
            &mut ui,
            &board,
            key(KeyCode::Char('V'), KeyModifiers::SHIFT),
        )
        .unwrap();
        let cp = ui.copy.as_ref().expect("still in copy mode");
        assert!(cp.linewise, "V enters linewise");
        assert_eq!(cp.anchor, Some(Pos { row: 0, col: 0 }));
        handle_key(&mut ui, &board, key(KeyCode::Char('j'), KeyModifiers::NONE)).unwrap();
        // y: the whole first two lines, trailing newline kept.
        handle_key(&mut ui, &board, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
        assert!(ui.copy.is_none(), "y exits");
        let toast = ui
            .toasts
            .iter()
            .find(|t| t.text.contains("copied"))
            .expect("yank toast");
        // "first row here\nsecond row\n" = 14 + 1 + 10 + 1 = 26 chars.
        assert!(
            toast.text.contains("26"),
            "whole lines yanked, got: {}",
            toast.text
        );
        // Fresh session: v inside a linewise selection drops to char-wise.
        handle_key(&mut ui, &board, key(KeyCode::F(2), KeyModifiers::NONE)).unwrap();
        handle_key(
            &mut ui,
            &board,
            key(KeyCode::Char('V'), KeyModifiers::SHIFT),
        )
        .unwrap();
        handle_key(&mut ui, &board, key(KeyCode::Char('v'), KeyModifiers::NONE)).unwrap();
        let cp = ui.copy.as_ref().expect("still in copy mode");
        assert!(!cp.linewise, "v drops to char-wise");
        assert!(cp.anchor.is_some(), "anchor kept");
    }

    #[test]
    fn enter_does_not_resurrect_a_closed_picker() {
        // The live bug: Enter set modal=None, then the arm's tail re-created
        // the picker. Enter here would touch the wire (set_model) — so pin the
        // shape instead: the picker must not be re-created when the handler
        // reported a close. Esc covers the same code path (closed flag).
        let mut ui = crate::ui::key_close_tests::bare_ui();
        let modal = Modal::ModelPicker(crate::model_picker::ModelPickerState {
            query: crate::text_editor::TextEditor::new("", false),
            typing: false,
            win: 0,
            agent: "local".into(),
            kind: AgentKind::Opencode,
            models: vec!["a/b".into()],
            current: None,
            cursor: 0,
            job: None,
        });
        ui.modal = Some(modal);
        let m = ui.modal.clone().unwrap();
        let board = drover_core::board::shared();
        let board = board.blocking_read().clone();
        modal_key(&mut ui, &board, m, &esc()).unwrap();
        assert!(ui.modal.is_none(), "picker came back after Esc");
    }

    #[test]
    fn ctrl_k_opens_the_palette_on_the_workflows_view() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.view = View::Workflows;
        let board = drover_core::board::shared();
        let board = board.blocking_read().clone();
        handle_key(
            &mut ui,
            &board,
            key(KeyCode::Char('k'), KeyModifiers::CONTROL),
        )
        .unwrap();
        match &ui.modal {
            Some(Modal::Palette {
                items,
                query,
                cursor,
            }) => {
                assert_eq!(items, &palette::workflow_cmds());
                assert!(query.is_empty());
                assert_eq!(*cursor, 0);
            }
            other => panic!("ctrl+k must open the palette, got {other:?}"),
        }
    }

    #[test]
    fn ctrl_k_still_means_kill_pane_on_the_screen_view() {
        // The palette is management-views-only: on the agent's terminal
        // ctrl+k must keep its live meaning (kill the pane), not open a menu.
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.view = View::Screen;
        ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
            target: "ra:1.0".into(),
            pane_id: "%1".into(),
            session: "ra".into(),
            window: "1".into(),
            command: "bash".into(),
            dead: false,
        }];
        let board = drover_core::board::shared();
        let board = board.blocking_read().clone();
        handle_key(
            &mut ui,
            &board,
            key(KeyCode::Char('k'), KeyModifiers::CONTROL),
        )
        .unwrap();
        assert!(
            matches!(ui.modal, Some(Modal::Confirm { .. })),
            "screen ctrl+k must keep killing the pane, got {:?}",
            ui.modal
        );
    }

    #[test]
    fn palette_typing_filters_and_enter_runs_the_action() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.view = View::Workflows;
        let board = drover_core::board::shared();
        let board = board.blocking_read().clone();
        handle_key(
            &mut ui,
            &board,
            key(KeyCode::Char('k'), KeyModifiers::CONTROL),
        )
        .unwrap();
        // Typing narrows the list ("arm" → arm workflow); it is NOT dispatched.
        for ch in ['a', 'r', 'm'] {
            handle_key(&mut ui, &board, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
            assert!(matches!(ui.modal, Some(Modal::Palette { .. })));
        }
        // ⏎ on the filtered item runs the underlying `a` shortcut → ArmForm.
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        assert!(
            matches!(ui.modal, Some(Modal::ArmForm(_))),
            "palette ⏎ on 'arm' must dispatch the a-shortcut → ArmForm, got {:?}",
            ui.modal
        );
    }

    #[test]
    fn palette_esc_closes_for_real() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.view = View::Workflows;
        let board = drover_core::board::shared();
        let board = board.blocking_read().clone();
        handle_key(
            &mut ui,
            &board,
            key(KeyCode::Char('k'), KeyModifiers::CONTROL),
        )
        .unwrap();
        assert!(ui.modal.is_some());
        handle_key(&mut ui, &board, esc()).unwrap();
        assert!(ui.modal.is_none(), "Esc must close the palette for real");
    }

    fn wf(fired: Option<String>) -> drover_core::Workflow {
        drover_core::Workflow {
            id: "w1".into(),
            name: "w".into(),
            sources: vec![],
            join: drover_core::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: "ended:done".into(),
            iterations: 1,
            fired_task: fired,
            note: None,
            created_at: 0,
            state_changed_at: 0,
            wake_at: None,
            fired_task_status: None,
        }
    }

    #[test]
    fn t_on_unfired_workflow_toasts_and_opens_nothing() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.view = View::Workflows;
        let board = drover_core::board::shared();
        {
            let mut b = board.blocking_write();
            b.workflows = vec![wf(None)];
        }
        let b = board.blocking_read().clone();
        handle_key(&mut ui, &b, key(KeyCode::Char('t'), KeyModifiers::NONE)).unwrap();
        assert!(ui.modal.is_none(), "nothing fired → no modal");
        assert!(ui.toasts.iter().any(|t| t.text.contains("no fired task")));
    }

    /// Wave 919 (live find): `x` on an ENDED row ran a full confirm for an
    /// action that cannot happen — asking a question whose answer is
    /// predetermined (two doomed confirms answered yes in one session).
    /// y refuses dead ends directly ("not parked at a gate"); x now
    /// matches: the verdict words at press time, no confirm. An ACTIVE
    /// row keeps the question — a real outcome exists there.
    #[test]
    fn x_speaks_an_ended_verdict_without_asking_and_an_active_row_still_confirms() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.view = View::Workflows;
        let board = drover_core::board::shared();
        {
            let mut b = board.blocking_write();
            let mut active = wf(None);
            active.id = "w-live".into();
            active.name = "w-live".into();
            active.state = "armed".into();
            let mut ended = wf(None);
            ended.id = "w-done".into();
            ended.name = "w-done".into();
            ended.state = "ended:failed".into();
            b.workflows = vec![active, ended];
        }
        let b = board.blocking_read().clone();
        // The cursor starts on the ACTIVE row: the confirm still asks.
        handle_key(&mut ui, &b, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
        match ui.modal {
            Some(Modal::Confirm { ref question, .. }) => assert!(
                question.contains("cancel workflow 'w-live'?"),
                "an active row has a real outcome — the question stays: {question}"
            ),
            other => panic!("x on an active row confirms, got {other:?}"),
        }
        handle_key(&mut ui, &b, esc()).unwrap();
        assert!(ui.modal.is_none(), "esc declines");
        // ↓ to the ENDED row: the verdict speaks, no question.
        handle_key(&mut ui, &b, key(KeyCode::Down, KeyModifiers::NONE)).unwrap();
        handle_key(&mut ui, &b, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
        assert!(ui.modal.is_none(), "an ended row is not worth a question");
        assert!(
            ui.toasts.iter().any(|t| t
                .text
                .contains("w-done already ended:failed — the verdict stands")),
            "the verdict words at press time: {:?}",
            ui.toasts
        );
    }

    /// The contract's own `x` twin (wave 919): an ended row in the detail
    /// speaks the verdict without a confirm — and the reading surface
    /// stays (the 800 rule: a reading surface never closes itself).
    #[test]
    fn the_details_x_speaks_an_ended_verdict_without_asking() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.view = View::Workflows;
        ui.detail = Some(Detail::Workflow("w-done".into()));
        {
            // The detail's x reads the UI's OWN board (the press-time
            // truth), not the handler's snapshot.
            let mut b = ui.board.blocking_write();
            let mut ended = wf(None);
            ended.id = "w-done".into();
            ended.name = "w-done".into();
            ended.state = "ended:failed".into();
            b.workflows = vec![ended];
        }
        let b = ui.board.blocking_read().clone();
        handle_key(&mut ui, &b, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
        assert!(ui.modal.is_none(), "no doomed confirm from the contract");
        assert!(ui.detail.is_some(), "the reading surface stays");
        assert!(
            ui.toasts.iter().any(|t| t
                .text
                .contains("w-done already ended:failed — the verdict stands")),
            "the verdict words: {:?}",
            ui.toasts
        );
    }

    /// Wave 860 (the 800 rule reaches the detail's own `x`): the confirm
    /// rides ON TOP of the reading surface — `x` from an open detail never
    /// closes it, and BOTH answers return to the contract (`y`'s cancelled
    /// state re-renders from the board; a declined cancel keeps the
    /// operator's place). Was: `ui.detail = None` before the confirm — a
    /// declined `x` threw the reader onto the bare board (the exact class
    /// wave 800 fixed for the journal: a reading surface never closes
    /// itself).
    #[test]
    fn the_x_confirm_rides_on_top_of_the_detail_and_both_answers_return_to_it() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.view = View::Workflows;
        ui.detail = Some(Detail::Workflow("w1".into()));
        let b = Board::default();

        // x opens the confirm WITHOUT dropping the reading surface.
        handle_key(&mut ui, &b, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
        assert!(ui.detail.is_some(), "the detail survives the x press");
        match ui.modal {
            Some(Modal::Confirm { ref question, .. }) => {
                assert!(
                    question.contains("cancel workflow 'w1'?"),
                    "the question names the workflow: {question}"
                );
            }
            other => panic!("x from the detail opens the cancel confirm, got {other:?}"),
        }

        // A DECLINED cancel keeps the detail (was: the bare board).
        handle_key(&mut ui, &b, key(KeyCode::Char('n'), KeyModifiers::NONE)).unwrap();
        assert!(ui.modal.is_none(), "n closes the confirm");
        assert!(
            ui.detail.is_some(),
            "n returns to the contract, not the board"
        );

        // The yes runs and returns to the detail too — the store has no
        // such row here, so the action speaks its honest no-op words while
        // the surface stays.
        handle_key(&mut ui, &b, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
        handle_key(&mut ui, &b, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
        assert!(ui.modal.is_none(), "y closes the confirm");
        assert!(ui.detail.is_some(), "y returns to the contract");
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("w1") || t.text.contains("cancelled")),
            "the yes speaks in words (the 840 rule): {:?}",
            ui.toasts
        );

        // Esc finally leaves the detail (the plain contract, unchanged).
        handle_key(&mut ui, &b, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
        assert!(ui.detail.is_none(), "esc backs out of the detail");
    }

    /// Wave 646 (live find): `t` on the FULL-SCREEN contract opened the task
    /// transcript with the detail overlay still up — and the detail painted
    /// the whole body OVER the modal. The transcript was invisible while its
    /// key handler ate every key: t/R/Esc all dead until a blind Esc closed
    /// the hidden modal (the historic "invisible modal eats keys" class, by
    /// paint order). The render now layers views → detail → modal → toasts;
    /// this pin renders BOTH and requires the modal's title in the frame.
    #[test]
    fn the_transcript_modal_paints_over_the_detail_overlay() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.view = View::Workflows;
        let board = drover_core::board::shared();
        {
            let mut b = board.blocking_write();
            b.workflows = vec![wf(Some("t-1".into()))];
        }
        ui.detail = Some(Detail::Workflow("w1".into()));
        ui.modal = Some(Modal::TaskTranscript {
            wf_name: "w".into(),
            agent: "local".into(),
            task: Some(drover_core::remote_agents_shared::AutonomousTask {
                id: "t-1".into(),
                initiator: None,
                prompt: "p".into(),
                status: drover_core::remote_agents_shared::TaskStatus::Done,
                result: Some("T646_OK".into()),
                error: None,
                created_at: 1,
                started_at: None,
                finished_at: None,
                exit_code: Some(0),
            }),
            scroll: 0,
            hx: 0,
            verify: vec![],
            wf_id: None,
            verify_ts: 0,
            receipt: None,
            job: None,
            restore: None,
        });
        let frame = form_frame(&mut ui);
        assert!(
            frame.contains(" task transcript — w "),
            "the modal renders OVER the detail (646: it painted under and ate the keys):\n{frame}"
        );
    }

    /// §5: toasts are the LAST layer of render — over the detail overlay
    /// AND over a modal; feedback is never invisible (wave 134). The pin
    /// makes both overlaps REAL, not coincidental: the detail Clear-wipes
    /// the whole body (any toast painted before it is gone entirely), and
    /// at 60×16 the journal popup (centered 92×70% of the 14-row body =
    /// rows 3–11) shares rows 9–11 with a wrapping toast — if the popup
    /// painted after the toast, its Clear would eat the marker's rows.
    #[test]
    fn toasts_paint_over_the_detail_and_the_modal() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.view = View::Workflows;
        let board = drover_core::board::shared();
        {
            let mut b = board.blocking_write();
            b.workflows = vec![wf(None)];
        }
        // Leg 1 — the detail overlay covers the whole body; the toast wins.
        ui.detail = Some(Detail::Workflow("w1".into()));
        toast(
            &mut ui,
            "TOAST_OVER_DETAIL the feedback rides last".into(),
            false,
        );
        let frame = form_frame_at(&mut ui, 60, 16);
        assert!(
            frame.contains("TOAST_OVER_DETAIL"),
            "the toast survives the whole-body detail overlay (§5, wave 134):\n{frame}"
        );
        assert!(
            frame.contains("y approve"),
            "the detail itself still painted: {frame}"
        );
        // Leg 2 — the journal popup at 60×16 shares rows with a wrapping
        // toast by construction; the marker rides ON the popup's rows.
        ui.detail = None;
        ui.modal = Some(Modal::Journal {
            entries: vec![drover_core::board::JournalLine {
                t: 1,
                agent: None,
                line: "connected".into(),
            }],
            query: crate::text_editor::TextEditor::default(),
            cursor: 0,
            can_stop: false,
            can_read: false,
            hx: 0,
        });
        toast(
            &mut ui,
            format!("TOAST_LAST_LAYER {}", "feedback stays visible ".repeat(12)),
            false,
        );
        let frame = form_frame_at(&mut ui, 60, 16);
        assert!(
            frame.contains("event journal"),
            "the popup itself painted (the overlap is real, not vacuous):\n{frame}"
        );
        assert!(
            frame.contains("TOAST_LAST_LAYER"),
            "the toast rides ON the popup's rows — its Clear must not eat it:\n{frame}"
        );
    }

    /// The toast stack CLEARS its rect (wave 954, live find at 60×16): two
    /// refusals alive together (x refused an ended row, y refused too — both
    /// toasts live for 5 s) stack the box to two rows, and the box's top
    /// line lands ON a live board row. Without the clear the toast's words
    /// painted glyph-by-glyph over the row and the row's tail survived
    /// beside them — the frame read `▸ not parked at a gate/1  → cancelled`,
    /// one line lying twice. With the clear the covered row is gone and the
    /// feedback stands alone.
    #[test]
    fn the_toast_stack_clears_its_rect_over_a_live_board_row() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.view = View::Workflows;
        let board = ui.board.clone();
        {
            let mut b = board.blocking_write();
            // 11 parked rows: the group header + 11 rows exactly fill the
            // visible list — the LAST row sits on the toast box's top line.
            b.workflows = (0..10)
                .map(|i| {
                    let mut w = wf(None);
                    w.id = format!("w954fill{i}");
                    w.name = format!("w954fill{i}");
                    w.state = "needs_human".into();
                    w
                })
                .collect();
            let mut last = wf(None);
            last.id = "w954bleed".into();
            last.name = "w954bleed".into();
            last.state = "needs_human".into();
            b.workflows.push(last);
        }
        toast(&mut ui, "REFUSAL-A the first refusal words".into(), true);
        toast(&mut ui, "REFUSAL-B the second refusal".into(), true);
        let frame = form_frame_at(&mut ui, 60, 16);
        assert!(
            frame.contains("REFUSAL-A") && frame.contains("REFUSAL-B"),
            "both toasts paint (§5: feedback is never invisible):\n{frame}"
        );
        assert!(
            frame.contains("w954fill0"),
            "the rows above the box still paint:\n{frame}"
        );
        // The discriminator: the NEWEST toast paints on the box's top line —
        // the covered row's own line. Without the clear the row's tail
        // survives beside the toast's words; with it the line carries the
        // words alone.
        let line = frame
            .lines()
            .find(|l| l.contains("REFUSAL-B"))
            .expect("the newest toast painted");
        assert!(
            !line.contains("you") && !line.contains("0/1"),
            "the toast box must clear the row it covers — no surviving row tail on the toast's line:\n{frame}"
        );
    }

    /// The Screen view's LAST body row is the operator's own line — the
    /// compose text, the direct keys, the copy `/` prompt. The toast box
    /// RESERVES it (wave 955, live at 60×16: a needs-you toast painted over
    /// `input ▏ …ast▍` and the operator typed blind for the toast's whole
    /// 5 s) — the box lands one row higher, and the words and the typing
    /// each keep a row of their own.
    #[test]
    fn the_toast_reserves_the_compose_row_on_the_screen_view() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.view = View::Screen;
        ui.input = crate::text_editor::TextEditor::from("w955compose");
        toast(&mut ui, "TOAST_RESERVES the needs-you banner".into(), true);
        let frame = form_frame_at(&mut ui, 60, 16);
        assert!(
            frame.contains("TOAST_RESERVES"),
            "the feedback still paints (§5):\n{frame}"
        );
        let input_line = frame
            .lines()
            .find(|l| l.contains("input ▏ "))
            .unwrap_or_else(|| {
                panic!(
                    "the compose prefix survives the toast window (the box reserved the row):\n{frame}"
                )
            });
        assert!(
            !input_line.contains("TOAST_RESERVES"),
            "the words and the typing live on different rows:\n{frame}"
        );
    }

    /// The walk-out contract the live session proved by accident: Esc with
    /// the transcript over the contract closes the MODAL and keeps the
    /// detail (back to the contract), a second Esc closes the detail. On
    /// the real `handle_key`.
    #[test]
    fn esc_over_detail_transcript_walks_modal_then_detail() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.view = View::Workflows;
        let board = drover_core::board::shared();
        {
            let mut b = board.blocking_write();
            b.workflows = vec![wf(Some("t-1".into()))];
        }
        ui.detail = Some(Detail::Workflow("w1".into()));
        ui.modal = Some(Modal::TaskTranscript {
            wf_name: "w".into(),
            agent: "local".into(),
            task: None,
            scroll: 0,
            hx: 0,
            verify: vec![],
            wf_id: None,
            verify_ts: 0,
            receipt: None,
            job: None,
            restore: None,
        });
        let b = board.blocking_read().clone();
        handle_key(&mut ui, &b, esc()).unwrap();
        assert!(ui.modal.is_none(), "Esc closes the modal");
        assert!(
            ui.detail.is_some(),
            "the detail survives (back to the contract)"
        );
        handle_key(&mut ui, &b, esc()).unwrap();
        assert!(ui.detail.is_none(), "the second Esc closes the detail");
    }

    /// Wave 862: the contract READS WHOLE (the transcript family's last
    /// missing surface) — j/k/↑↓/PgUp/PgDn/g/G move the reading window,
    /// ←/→ slice long lines, and the OVERLAY'S OWN verbs keep their
    /// meaning while scrolled: `y` approves from the tail as from the head,
    /// esc leaves (and resets the window — a next contract opens at its
    /// head). detail_h is the renderer's own window (the screen_h pattern):
    /// a page is what you SEE, not a constant.
    #[test]
    fn the_contract_reads_whole_and_the_verbs_keep_meaning_while_scrolled() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        // A PERSONAL board (the 799 lesson): detail_key bounds the scroll
        // against ui.board's own lines.
        ui.board = std::sync::Arc::new(tokio::sync::RwLock::new(Board::default()));
        let wf = drover_core::workflow::Workflow {
            id: "w-tall".into(),
            name: "tall".into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            // 60 prompt lines: the contract cannot fit the body — the tail
            // must be REACHABLE, not clipped.
            prompt: (0..60)
                .map(|i| format!("prompt line {i}"))
                .collect::<Vec<_>>()
                .join("\n"),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: "ended:done".into(),
            iterations: 1,
            fired_task: None,
            note: None,
            created_at: 0,
            state_changed_at: 0,
            wake_at: None,
            fired_task_status: None,
        };
        {
            let mut b = ui.board.blocking_write();
            b.workflows = vec![wf.clone()];
        }
        let board = ui.board.blocking_read().clone();
        ui.view = View::Workflows;
        ui.detail = Some(Detail::Workflow("w-tall".into()));
        ui.detail_h = 10; // the renderer's window (the screen_h pattern)
        let total = crate::detail::wf_detail(&wf, &board).lines.len();
        assert!(total > 20, "the fixture is tall: {total}");
        let max = total - 10;
        // PgDn pages by the SEEN window.
        handle_key(&mut ui, &board, key(KeyCode::PageDown, KeyModifiers::NONE)).unwrap();
        assert_eq!(ui.detail_scroll, 10, "a page is what you see");
        // G reaches the end (clamped to the last full page).
        handle_key(&mut ui, &board, key(KeyCode::Char('G'), KeyModifiers::NONE)).unwrap();
        assert_eq!(ui.detail_scroll, max, "G lands on the last full page");
        // The verbs keep their meaning while scrolled: y answers (the row
        // is ended:done — the honest refusal, not silence), esc leaves.
        handle_key(&mut ui, &board, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("not parked at a gate")),
            "y works from the tail: {:?}",
            ui.toasts
        );
        assert!(ui.detail.is_some(), "y does not close the contract");
        handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
        assert!(ui.detail.is_none(), "esc leaves the contract");
        assert_eq!(ui.detail_scroll, 0, "the window resets on exit");
        // A NEXT contract opens at its head — the walk-out reset, through
        // the REAL open path (⏎ on the board row after esc; a stale window
        // from a previous read must not leak into the fresh contract).
        ui.detail_scroll = max;
        ui.detail_hx = 5;
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        assert!(ui.detail.is_some(), "⏎ opens the contract");
        assert_eq!(ui.detail_scroll, 0, "a contract opens at its head");
        assert_eq!(ui.detail_hx, 0, "a contract opens at its left edge");
        handle_key(&mut ui, &board, key(KeyCode::Char('j'), KeyModifiers::NONE)).unwrap();
        handle_key(&mut ui, &board, key(KeyCode::Char('k'), KeyModifiers::NONE)).unwrap();
        assert_eq!(ui.detail_scroll, 0, "j/k walk from the head");
        // ←/→ slice long lines (the hscroll family).
        handle_key(&mut ui, &board, key(KeyCode::Right, KeyModifiers::NONE)).unwrap();
        assert_eq!(ui.detail_hx, 1);
        handle_key(&mut ui, &board, key(KeyCode::Left, KeyModifiers::NONE)).unwrap();
        assert_eq!(ui.detail_hx, 0);
    }

    /// The render side (TestBackend): at the head the tail is BELOW the
    /// fold and the title names the place; at G the tail renders; a
    /// fitting contract keeps the quiet title (the 773 rule — a hint only
    /// where it acts).
    #[test]
    fn the_tall_contract_scrolls_to_its_tail_and_the_title_names_the_place() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        ui.board = std::sync::Arc::new(tokio::sync::RwLock::new(Board::default()));
        let tall = drover_core::workflow::Workflow {
            id: "w-tall".into(),
            name: "tall".into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: (0..60)
                .map(|i| format!("prompt line {i}"))
                .collect::<Vec<_>>()
                .join("\n"),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: "ended:done".into(),
            iterations: 1,
            fired_task: None,
            note: None,
            created_at: 0,
            state_changed_at: 0,
            wake_at: None,
            fired_task_status: None,
        };
        let short = drover_core::workflow::Workflow {
            id: "w-short".into(),
            name: "short".into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: "bump and commit".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: "ended:done".into(),
            iterations: 1,
            fired_task: None,
            note: None,
            created_at: 0,
            state_changed_at: 0,
            wake_at: None,
            fired_task_status: None,
        };
        {
            let mut b = ui.board.blocking_write();
            b.workflows = vec![tall, short];
        }
        let board = ui.board.blocking_read().clone();
        ui.view = View::Workflows;
        ui.detail = Some(Detail::Workflow("w-tall".into()));
        let frame_of = |ui: &mut Ui| -> String {
            let mut term =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 44)).unwrap();
            term.draw(|f| render(f, &board, ui)).unwrap();
            let buf = term.backend().buffer();
            (0..44)
                .flat_map(|y| (0..150).map(move |x| buf[(x, y)].symbol()))
                .collect()
        };
        let frame = frame_of(&mut ui);
        assert!(
            frame.contains("↑↓ scroll 1/"),
            "the title names the place at the head: {frame}"
        );
        assert!(
            !frame.contains("prompt line 59"),
            "the tail is below the fold at scroll 0"
        );
        // G through the REAL key path → the tail renders, the place says
        // the end.
        handle_key(&mut ui, &board, key(KeyCode::Char('G'), KeyModifiers::NONE)).unwrap();
        let frame = frame_of(&mut ui);
        assert!(
            frame.contains("prompt line 59"),
            "the tail is reachable: {frame}"
        );
        assert!(frame.contains("/"), "the place rides the scrolled title");
        // The fitting contract keeps the quiet verb line (no fake place).
        ui.detail = Some(Detail::Workflow("w-short".into()));
        ui.detail_scroll = 0;
        ui.detail_hx = 0;
        let frame = frame_of(&mut ui);
        assert!(
            !frame.contains("↑↓ scroll"),
            "a hint that does not act is a lie (773): {frame}"
        );
        assert!(
            frame.contains("y approve"),
            "the quiet title still carries the verbs: {frame}"
        );
    }

    /// Wave 648 (the 647 tier lesson reaches the bottom footers): at the
    /// stand's real ~92×42 the FULL key lists clipped their tails — the
    /// exit contracts (`ctrl+q quit`, `esc screen`) were invisible. Every
    /// tier must FIT its budget with the exit riding last, and the widest
    /// budget earns the full list.
    #[test]
    fn bottom_footers_fit_their_budget_and_always_carry_the_exit() {
        for budget in [92, 100, 150] {
            for (view, direct) in [
                (View::Screen, false),
                (View::Screen, true),
                (View::Workflows, false),
                (View::Hosts, false),
            ] {
                let (keys, exit) = footer_keys(view, direct, budget, false);
                assert!(
                    keys.chars().count() + 3 + exit.chars().count() <= budget,
                    "{budget} cols, {view:?} direct={direct}: `{keys}   {exit}` clips"
                );
                assert!(!keys.is_empty(), "a tier never vanishes: {budget} {view:?}");
                // The same tiers hold with the contract open (wave 946): the
                // footer must FIT at every budget and never promise the
                // view's exit while the detail swallows esc.
                let (dkeys, dexit) = footer_keys(view, direct, budget, true);
                assert!(
                    dkeys.chars().count() + 3 + dexit.chars().count() <= budget,
                    "{budget} cols, {view:?} direct={direct} detail: `{dkeys}   {dexit}` clips"
                );
                if view == View::Workflows {
                    assert_eq!(
                        dexit, "esc back",
                        "the open contract's exit is the footer's exit: {budget} cols"
                    );
                }
            }
        }
        // The wide budget earns the full glossed list.
        let (keys, _) = footer_keys(View::Screen, false, 150, false);
        assert!(
            keys.contains("type + ⏎ → send into the pane"),
            "150 cols keeps the full screen footer: {keys}"
        );
        // The hosts full tier names EVERY verb (wave 853): the fleet search
        // rode only the selected row's card line — the footer skipped it.
        // Wave 858: the same class one sibling later — the tree got
        // PgUp/PgDn paging (wave 803), README and help say it, the footer
        // didn't.
        let (hosts, _) = footer_keys(View::Hosts, false, 150, false);
        assert!(
            hosts.contains("S fleet")
                && hosts.contains("/ search")
                && hosts.contains("PgUp/PgDn page"),
            "150 cols keeps the whole hosts verb set: {hosts}"
        );
        // The exits are the contracts.
        let (k1, e1) = footer_keys(View::Screen, false, 92, false);
        assert_eq!(e1, "ctrl+q quit");
        assert!(
            k1.contains("ctrl+k"),
            "the 92-col screen tier keeps kill: {k1}"
        );
        let (k2, e2) = footer_keys(View::Workflows, false, 92, false);
        assert_eq!(e2, "esc screen");
        assert!(
            k2.contains("y approve"),
            "the 92-col board tier keeps approve: {k2}"
        );
    }

    /// Wave 946 (live find at 60×16): while the full-screen contract holds
    /// the keyboard, the footer painted the VIEW's exit (`esc screen`) —
    /// the only exit word on the narrow frame, and a lie: esc returns to
    /// the board. The contract's own `esc back` rode the title tail, which
    /// the 741 priority lets clip — so the narrow frame carried NO true
    /// exit at all. The footer speaks the moment's surface instead: the
    /// contract's real verbs, exit `esc back` — and a verb it names is one
    /// the detail answers (the 890 rule: a hint only where it acts).
    #[test]
    fn the_open_contracts_footer_speaks_the_contract_not_the_view() {
        // Every tier ends in the contract's exit, never the view's.
        for budget in [60, 92, 150] {
            let (keys, exit) = footer_keys(View::Workflows, false, budget, true);
            assert_eq!(exit, "esc back", "{budget} cols: {keys}   {exit}");
            assert!(
                !keys.contains("a arm") && !keys.contains("s msg"),
                "verbs the contract does not answer stay out: {budget} `{keys}`"
            );
            assert!(
                keys.contains("y approve") && keys.contains("x cancel"),
                "the gate verbs survive every tier: {budget} `{keys}`"
            );
        }
        // The wide budget earns the contract's full verb set — the same
        // words the title carries at a width that fits them.
        let (full, _) = footer_keys(View::Workflows, false, 150, true);
        for verb in [
            "j/k",
            "PgUp/PgDn",
            "g/G ends",
            "←/→ slice",
            "t transcript",
            "J journal",
            "R re-arm",
        ] {
            assert!(
                full.contains(verb),
                "150 cols keeps the contract's `{verb}`: {full}"
            );
        }
        // The 60-col tier drops whole verbs, keeps the gate pair + exit.
        let (min, exit) = footer_keys(View::Workflows, false, 60, true);
        assert_eq!(
            (min, exit),
            ("y approve · x cancel", "esc back"),
            "the narrow tier is the moment's truth: `{min}   {exit}`"
        );
        // Without the contract the footer stays the board's own.
        let (_, view_exit) = footer_keys(View::Workflows, false, 92, false);
        assert_eq!(view_exit, "esc screen");
    }

    /// The live repro as a render pin (60×16): with the contract open the
    /// frame's footer names `esc back` — and never the view's `esc screen`
    /// underneath a surface that swallows it.
    #[test]
    fn the_frame_footer_names_the_contract_exit_while_the_detail_is_open() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        ui.view = View::Workflows;
        // No contract: the board's own exit.
        let frame = form_frame_at(&mut ui, 60, 16);
        assert!(
            frame.contains("esc screen"),
            "the bare board keeps its exit:\n{frame}"
        );
        // The contract open: the footer speaks the contract.
        ui.detail = Some(Detail::Workflow("w946".into()));
        let frame = form_frame_at(&mut ui, 60, 16);
        assert!(
            frame.contains("esc back"),
            "the open contract's exit is on the frame:\n{frame}"
        );
        assert!(
            !frame.contains("esc screen"),
            "the view's exit must not speak under the contract:\n{frame}"
        );
    }

    /// The header's hints tier by the space the STATE left (wave 648):
    /// a wide budget earns the full hint (with the palette on list views),
    /// a narrow one drops hints whole — never a mid-hint fragment like the
    /// old `…F1 help ·`.
    #[test]
    fn header_hints_tier_and_never_cut_a_fragment() {
        // Wide: everything fits — palette on list views, not on screen.
        assert_eq!(
            header_hints(View::Screen, 40, 150),
            "tab views · F1 help · F3 journal"
        );
        assert_eq!(
            header_hints(View::Workflows, 40, 150),
            "ctrl+k palette · tab views · F1 help · F3 journal"
        );
        // The stand's 92 cols with ~60 used: the full hint does not fit;
        // the middle tier does — whole, not clipped.
        assert_eq!(header_hints(View::Screen, 60, 92), "F1 help · F3 journal");
        // Starving: nothing paints (no fragment, no dangling `·`).
        assert_eq!(header_hints(View::Screen, 88, 92), "");
    }

    /// The live repro as a render pin: at 92×42 the header either carries
    /// whole hints or none — the old code painted `…F1 help ·` and ate
    /// `F3 journal` mid-word.
    #[test]
    fn the_header_paints_no_hint_fragments_at_the_stand_size() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        for view in [View::Screen, View::Workflows, View::Hosts] {
            ui.view = view;
            let frame = form_frame_at(&mut ui, 92, 42);
            let head = frame.lines().next().unwrap().trim_end();
            assert!(
                !head.ends_with('·') && !head.ends_with("help"),
                "no hint fragment at 92 cols ({view:?}): `{head}`"
            );
            assert!(
                head.contains("F1 help") || !head.contains("help"),
                "help is named whole or not at all ({view:?}): `{head}`"
            );
        }
    }

    /// The live repro as a render pin: at 92×42 (the stand's real size)
    /// every view's footer carries its exit — the old constant lists
    /// clipped them off the frame.
    #[test]
    fn the_bottom_footer_carries_the_exit_at_the_stand_size() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        ui.view = View::Screen;
        let frame = form_frame_at(&mut ui, 92, 42);
        assert!(
            frame.contains("ctrl+q quit"),
            "the screen footer carries its exit at 92 cols:\n{frame}"
        );
        ui.view = View::Workflows;
        let frame = form_frame_at(&mut ui, 92, 42);
        assert!(
            frame.contains("esc screen"),
            "the board footer carries its exit at 92 cols:\n{frame}"
        );
        ui.view = View::Hosts;
        let frame = form_frame_at(&mut ui, 92, 42);
        assert!(
            frame.contains("esc screen"),
            "the fleet footer carries its exit at 92 cols:\n{frame}"
        );
    }

    #[test]
    fn t_opens_task_transcript_and_esc_closes_it() {
        // A fake engine answering TaskGet on the UiRequest channel.
        let (wake, _wr) = mpsc::channel::<()>(1);
        let (req, mut rx) = mpsc::channel::<UiRequest>(8);
        let (job_tx, jobs) = std::sync::mpsc::channel::<JobDone>();
        let (send_tx, _send_rx) = std::sync::mpsc::sync_channel::<SendJob>(SEND_QUEUE_CAP);
        let (read_tx, _read_rx) = std::sync::mpsc::sync_channel::<ReadJob>(READ_QUEUE_CAP);
        let mut ui = Ui {
            own_session: None,
            board: drover_core::board::shared(),
            store: Arc::new(Store::load(std::env::temp_dir().join("drover-tkey.db"))),
            wake,
            locally_failed_mail: Vec::new(),
            locally_cancelled_wf: Vec::new(),
            req,
            job_tx,
            jobs,
            send_tx,
            read_tx,
            strip_host: None,
            view: View::Workflows,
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
            toasts: Vec::new(),
            notify_mode: crate::notify::NotifyMode::Off,
            term_caps: crate::notify::TermCaps::default(),
            notif_prev: None,
            cfg: drover_core::config::UiConfig::default(),
            scrollback: drover_core::config::DEFAULT_SCROLLBACK,
            poll_ticks: 1,
        };
        let engine = std::thread::spawn(move || {
            while let Some(msg) = rx.blocking_recv() {
                if let UiRequest::Cmd { reply, .. } = msg {
                    let task = sample_task();
                    let _ =
                        reply.send(Ok(drover_core::remote_agents_shared::CommandResult::Task {
                            task,
                        }));
                }
            }
        });
        let board = drover_core::board::shared();
        {
            let mut b = board.blocking_write();
            b.workflows = vec![wf(Some("t-1".into()))];
        }
        let b = board.blocking_read().clone();
        handle_key(&mut ui, &b, key(KeyCode::Char('t'), KeyModifiers::NONE)).unwrap();
        // BACKLOG #15: `t` opens the transcript IMMEDIATELY in the loading
        // state (the wire read parks a detached worker, not the console)…
        assert!(matches!(
            &ui.modal,
            Some(Modal::TaskTranscript {
                task: None,
                receipt: None,
                job: Some(_),
                ..
            })
        ));
        // …the worker lands the task, and the loop's drain (each frame, like
        // `app`) delivers it.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            ui.drain_jobs();
            if matches!(&ui.modal, Some(Modal::TaskTranscript { task: Some(_), .. })) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the detached worker must report back"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        ui.drain_jobs();
        match &ui.modal {
            Some(Modal::TaskTranscript { task, scroll, .. }) => {
                assert_eq!(task.as_ref().map(|t| t.id.as_str()), Some("t-1"));
                assert_eq!(*scroll, 0);
            }
            other => panic!("drain must fill the transcript, got {other:?}"),
        }
        // scrolling works on the real handler…
        let m = ui.modal.clone().unwrap();
        modal_key(&mut ui, &b, m, &key(KeyCode::PageDown, KeyModifiers::NONE)).unwrap();
        match &ui.modal {
            Some(Modal::TaskTranscript { scroll, .. }) => {
                assert_eq!(*scroll, crate::transcript::TRANSCRIPT_PAGE);
            }
            _ => panic!("still a transcript"),
        }
        // …and Esc closes for real.
        let m = ui.modal.clone().unwrap();
        modal_key(&mut ui, &b, m, &esc()).unwrap();
        assert!(ui.modal.is_none(), "Esc closes the transcript");
        drop(ui.req);
        let _ = engine.join();
    }

    /// Wave 798: the transcript LIVES — a task finishing while you read
    /// lands IN the open modal. The board `t` used to fill ONCE: opened on
    /// a running task, the modal froze at `running / (no output)` forever
    /// (the 639/797 snapshot class on the last snapshot surface).
    #[test]
    fn transcript_lives_a_finishing_task_lands_in_the_open_modal() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let (wake, _wr) = mpsc::channel::<()>(1);
        let (req, mut rx) = mpsc::channel::<UiRequest>(8);
        let (job_tx, jobs) = std::sync::mpsc::channel::<JobDone>();
        let (send_tx, _send_rx) = std::sync::mpsc::sync_channel::<SendJob>(SEND_QUEUE_CAP);
        let (read_tx, _read_rx) = std::sync::mpsc::sync_channel::<ReadJob>(READ_QUEUE_CAP);
        let mut ui = Ui {
            own_session: None,
            board: drover_core::board::shared(),
            store: Arc::new(Store::load(std::env::temp_dir().join("drover-tlive.db"))),
            wake,
            locally_failed_mail: Vec::new(),
            locally_cancelled_wf: Vec::new(),
            req,
            job_tx,
            jobs,
            send_tx,
            read_tx,
            strip_host: None,
            view: View::Workflows,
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
            toasts: Vec::new(),
            notify_mode: crate::notify::NotifyMode::Off,
            term_caps: crate::notify::TermCaps::default(),
            notif_prev: None,
            cfg: drover_core::config::UiConfig::default(),
            scrollback: drover_core::config::DEFAULT_SCROLLBACK,
            poll_ticks: 1,
        };
        // The engine: the FIRST TaskGet answers the running moment (no
        // output yet), every later one answers the finished task — the
        // completion arriving while the modal stays open.
        let asks = AtomicUsize::new(0);
        let engine = std::thread::spawn(move || {
            while let Some(msg) = rx.blocking_recv() {
                if let UiRequest::Cmd { reply, .. } = msg {
                    let n = asks.fetch_add(1, Ordering::SeqCst);
                    let mut t = sample_task();
                    if n == 0 {
                        t.status = drover_core::remote_agents_shared::TaskStatus::Running;
                        t.result = None;
                        t.exit_code = None;
                    } else {
                        t.status = drover_core::remote_agents_shared::TaskStatus::Done;
                        t.result = Some("w798-live-proof".into());
                    }
                    let _ =
                        reply.send(Ok(drover_core::remote_agents_shared::CommandResult::Task {
                            task: t,
                        }));
                }
            }
        });
        let board = drover_core::board::shared();
        {
            let mut b = board.blocking_write();
            b.workflows = vec![wf(Some("t-1".into()))];
        }
        let b = board.blocking_read().clone();
        handle_key(&mut ui, &b, key(KeyCode::Char('t'), KeyModifiers::NONE)).unwrap();
        // The initial fill lands the RUNNING moment.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            ui.drain_jobs();
            if matches!(
                &ui.modal,
                Some(Modal::TaskTranscript {
                    task: Some(t),
                    ..
                }) if t.status == drover_core::remote_agents_shared::TaskStatus::Running
            ) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the initial fill must land the running task"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        ui.drain_jobs();
        let job_after_fill = match &ui.modal {
            Some(Modal::TaskTranscript { job, .. }) => *job,
            other => panic!("the running fill: {other:?}"),
        };
        assert_eq!(job_after_fill, None, "fill consumes its job");
        // An off-cadence idle tick spends NO wire (job stays None).
        ui.refresh_transcript(1);
        assert!(
            matches!(&ui.modal, Some(Modal::TaskTranscript { job: None, .. })),
            "off-cadence ticks don't re-arm"
        );
        // The cadence tick re-arms the wire behind the OPEN modal — the
        // discriminator: the old code had no re-arm at all.
        ui.refresh_transcript(crate::transcript::REFRESH_TICKS);
        assert!(
            matches!(&ui.modal, Some(Modal::TaskTranscript { job: Some(_), .. })),
            "the cadence tick re-arms the refetch"
        );
        // The refreshed answer lands: DONE with the reply.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            ui.drain_jobs();
            if matches!(
                &ui.modal,
                Some(Modal::TaskTranscript {
                    task: Some(t),
                    ..
                }) if t.status == drover_core::remote_agents_shared::TaskStatus::Done
            ) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the refreshed completion must land in the open modal"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // ONE frame of the still-open modal carries the answer — the old
        // snapshot rendered `running / (no output)` until Esc.
        let frame = form_frame_at(&mut ui, 92, 42);
        assert!(
            frame.contains("w798-live-proof"),
            "the completion is IN the frame:\n{frame}"
        );
        assert!(
            frame.contains("status   done"),
            "the status flipped in place:\n{frame}"
        );
        // A terminal task stops the polling: no re-arm on cadence.
        ui.refresh_transcript(crate::transcript::REFRESH_TICKS);
        assert!(
            matches!(&ui.modal, Some(Modal::TaskTranscript { job: None, .. })),
            "a terminal task never re-arms"
        );
        // Esc closes for real; a refresh on a closed modal is a silent no-op.
        let m = ui.modal.clone().unwrap();
        modal_key(&mut ui, &b, m, &esc()).unwrap();
        assert!(ui.modal.is_none());
        ui.refresh_transcript(crate::transcript::REFRESH_TICKS);
        assert!(ui.modal.is_none(), "no modal — nothing re-arms");
        drop(ui.req);
        let _ = engine.join();
    }

    /// Wave 798's never-closes rule: a REFRESH that finds nothing (host
    /// forgot the task mid-read) keeps the held snapshot and stops the
    /// polling — only the INITIAL fill answers hard with the toast.
    #[test]
    fn transcript_refresh_not_found_keeps_the_snapshot() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        let mut held = sample_task();
        held.status = drover_core::remote_agents_shared::TaskStatus::Running;
        ui.modal = Some(Modal::TaskTranscript {
            wf_name: "w".into(),
            agent: "local".into(),
            task: Some(held.clone()),
            scroll: 3,
            hx: 1,
            verify: vec!["── verify journal ──".into()],
            wf_id: None,
            verify_ts: 0,
            receipt: None,
            job: Some(7),
            restore: None,
        });
        ui.fill_task(7, Ok(None));
        match &ui.modal {
            Some(Modal::TaskTranscript {
                task,
                job,
                scroll,
                hx,
                receipt,
                ..
            }) => {
                assert_eq!(task.as_ref().map(|t| t.status), Some(held.status));
                assert_eq!(*job, None, "polling stops");
                assert_eq!(*scroll, 3, "the reading position survives");
                assert_eq!(*hx, 1);
                assert_eq!(*receipt, None);
            }
            other => panic!("the reading surface never closes itself: {other:?}"),
        }
        assert!(ui.toasts.is_empty(), "a refresh failure is not a toast");
    }

    /// The refresh's wire error is equally non-fatal mid-read: the
    /// snapshot stays (the initial fill still answers hard).
    #[test]
    fn transcript_refresh_error_keeps_snapshot_initial_fill_still_closes() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        let mut held = sample_task();
        held.status = drover_core::remote_agents_shared::TaskStatus::Running;
        // Mid-read error: keep the snapshot, stop polling.
        ui.modal = Some(Modal::TaskTranscript {
            wf_name: "w".into(),
            agent: "local".into(),
            task: Some(held.clone()),
            scroll: 0,
            hx: 0,
            verify: Vec::new(),
            wf_id: None,
            verify_ts: 0,
            receipt: None,
            job: Some(7),
            restore: None,
        });
        ui.fill_task(7, Err("wire down".into()));
        assert!(matches!(
            &ui.modal,
            Some(Modal::TaskTranscript {
                task: Some(_),
                job: None,
                ..
            })
        ));
        assert!(ui.toasts.is_empty());
        // The initial fill (no snapshot yet) still closes with the toast.
        ui.modal = Some(Modal::TaskTranscript {
            wf_name: "w".into(),
            agent: "local".into(),
            task: None,
            scroll: 0,
            hx: 0,
            verify: Vec::new(),
            wf_id: None,
            verify_ts: 0,
            receipt: None,
            job: Some(9),
            restore: None,
        });
        ui.fill_task(9, Err("wire down".into()));
        assert!(ui.modal.is_none(), "the initial fill answers hard");
        assert!(!ui.toasts.is_empty(), "the error is spoken");
    }

    /// Wave 799: the verify journal follows the workflow's BOARD heartbeat
    /// while the transcript is open. 798 made the task body live; the pass
    /// recorded AFTER the open (the engine records verify before the board
    /// sees ended) used to stay invisible for the whole read.
    #[test]
    fn verify_journal_lands_in_the_open_transcript_when_the_board_moves() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.view = View::Workflows;
        let id = "w799-verify-heartbeat";
        // The store holds the pass (as the engine records it: command,
        // exit, output); the board row is NEWER than the modal's stamp —
        // the workflow ended while we read. A PRIVATE board (not the
        // global singleton) keeps the pin deterministic against parallel
        // tests that rewrite the shared board.
        ui.store
            .record(
                "verify",
                id,
                "$ echo verify-pass-799\nexit 0\nverify-pass-799",
            )
            .unwrap();
        let board: drover_core::SharedBoard =
            std::sync::Arc::new(tokio::sync::RwLock::new(drover_core::Board::default()));
        {
            let mut b = board.blocking_write();
            b.workflows = vec![wf(Some("t-1".into()))];
            b.workflows[0].id = id.into();
            b.workflows[0].state = "ended:done".into();
            b.workflows[0].state_changed_at = 200;
        }
        ui.board = board.clone();
        let mut held = sample_task();
        held.status = drover_core::remote_agents_shared::TaskStatus::Done;
        ui.modal = Some(Modal::TaskTranscript {
            wf_name: "w799".into(),
            agent: "local".into(),
            task: Some(held),
            scroll: 0,
            hx: 0,
            verify: Vec::new(),
            wf_id: Some(id.into()),
            verify_ts: 100,
            receipt: None,
            job: None,
            restore: None,
        });
        // ONE frame: the journal is read from the store and painted.
        let frame = form_frame_at(&mut ui, 92, 42);
        assert!(
            frame.contains("── verify journal ──"),
            "the WHY lands in the open modal:\n{frame}"
        );
        assert!(
            frame.contains("verify-pass-799"),
            "the pass's evidence is in the frame:\n{frame}"
        );
        // The stamp advanced with the read — the next quiet frame does not
        // re-read (and the modal keeps the journal).
        match &ui.modal {
            Some(Modal::TaskTranscript {
                verify_ts, verify, ..
            }) => {
                assert_eq!(*verify_ts, 200, "the heartbeat stamp moved");
                assert!(
                    verify.iter().any(|l| l == "── verify journal ──"),
                    "the journal stays in the modal"
                );
            }
            other => panic!("the transcript survives the refresh: {other:?}"),
        }
        // Quiet board → nothing re-reads, nothing changes.
        let frame = form_frame_at(&mut ui, 92, 42);
        assert!(frame.contains("── verify journal ──"));
        // A stale stamp on a RESUME transcript (wf_id: None) never reads,
        // even with the freshest possible row.
        ui.modal = Some(Modal::TaskTranscript {
            wf_name: "echo".into(),
            agent: "local".into(),
            task: None,
            scroll: 0,
            hx: 0,
            verify: Vec::new(),
            wf_id: None,
            verify_ts: 0,
            receipt: Some("receipt".into()),
            job: None,
            restore: None,
        });
        let frame = form_frame_at(&mut ui, 92, 42);
        assert!(
            !frame.contains("── verify journal ──"),
            "the resume path has no workflow to follow:\n{frame}"
        );
    }

    #[test]
    fn transcript_arrows_scroll_horizontally_and_esc_still_closes() {
        // P1.4 dobór on the real handler: ←/→ scroll the hx offset (so a
        // long output line's tail is readable), saturate at 0, and Esc still
        // closes — no regression to the esc guard.
        let (wake, _wr) = mpsc::channel::<()>(1);
        let (req, mut rx) = mpsc::channel::<UiRequest>(8);
        let (job_tx, jobs) = std::sync::mpsc::channel::<JobDone>();
        let (send_tx, _send_rx) = std::sync::mpsc::sync_channel::<SendJob>(SEND_QUEUE_CAP);
        let (read_tx, _read_rx) = std::sync::mpsc::sync_channel::<ReadJob>(READ_QUEUE_CAP);
        let mut ui = Ui {
            own_session: None,
            board: drover_core::board::shared(),
            store: Arc::new(Store::load(std::env::temp_dir().join("drover-thx.db"))),
            wake,
            locally_failed_mail: Vec::new(),
            locally_cancelled_wf: Vec::new(),
            req,
            job_tx,
            jobs,
            send_tx,
            read_tx,
            strip_host: None,
            view: View::Workflows,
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
            toasts: Vec::new(),
            notify_mode: crate::notify::NotifyMode::Off,
            term_caps: crate::notify::TermCaps::default(),
            notif_prev: None,
            cfg: drover_core::config::UiConfig::default(),
            scrollback: drover_core::config::DEFAULT_SCROLLBACK,
            poll_ticks: 1,
        };
        let engine = std::thread::spawn(move || {
            while let Some(msg) = rx.blocking_recv() {
                if let UiRequest::Cmd { reply, .. } = msg {
                    let task = sample_task();
                    let _ =
                        reply.send(Ok(drover_core::remote_agents_shared::CommandResult::Task {
                            task,
                        }));
                }
            }
        });
        let board = drover_core::board::shared();
        {
            let mut b = board.blocking_write();
            b.workflows = vec![wf(Some("t-1".into()))];
        }
        let b = board.blocking_read().clone();
        handle_key(&mut ui, &b, key(KeyCode::Char('t'), KeyModifiers::NONE)).unwrap();
        // Left at 0 saturates; Right advances hx (the offset is what renders a
        // long line's tail).
        handle_key(&mut ui, &b, key(KeyCode::Left, KeyModifiers::NONE)).unwrap();
        assert!(matches!(
            &ui.modal,
            Some(Modal::TaskTranscript { hx: 0, .. })
        ));
        handle_key(&mut ui, &b, key(KeyCode::Right, KeyModifiers::NONE)).unwrap();
        handle_key(&mut ui, &b, key(KeyCode::Right, KeyModifiers::NONE)).unwrap();
        assert!(matches!(
            &ui.modal,
            Some(Modal::TaskTranscript { hx: 2, .. })
        ));
        // vertical scroll still works while hx is set…
        handle_key(&mut ui, &b, key(KeyCode::Char('j'), KeyModifiers::NONE)).unwrap();
        assert!(matches!(
            &ui.modal,
            Some(Modal::TaskTranscript {
                hx: 2,
                scroll: 1,
                ..
            })
        ));
        // …and Esc closes for real.
        handle_key(&mut ui, &b, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
        assert!(
            ui.modal.is_none(),
            "Esc closes the transcript after hscroll"
        );
        drop(ui.req);
        let _ = engine.join();
    }

    #[test]
    fn f4_opens_the_settings_modal_on_the_real_handler() {
        // P3 #11: F4 must open (and Esc re-close) the settings modal from any
        // view — the "settings != nothing" guarantee. F1 stays help.
        let mut ui = crate::ui::key_close_tests::bare_ui();
        let board = drover_core::board::shared();
        let b = board.blocking_read().clone();
        handle_key(&mut ui, &b, key(KeyCode::F(4), KeyModifiers::NONE)).unwrap();
        match &ui.modal {
            Some(Modal::Settings { cfg }) => {
                assert_eq!(cfg.scrollback, drover_core::config::DEFAULT_SCROLLBACK);
                assert_eq!(cfg.poll_ms, drover_core::config::DEFAULT_POLL_MS);
                assert_eq!(cfg.notify, "osc9");
            }
            other => panic!("F4 must open Settings, got {other:?}"),
        }
        // Esc closes for real (guard: no invisible modal eating keys). The
        // Esc goes through handle_key — the real routing, not modal_key.
        let _m = ui.modal.clone().unwrap();
        handle_key(&mut ui, &b, esc()).unwrap();
        assert!(ui.modal.is_none(), "Esc closes the settings modal");
        // F1 still shows help, not settings — the two readonly modals do not
        // overlap.
        handle_key(&mut ui, &b, key(KeyCode::F(1), KeyModifiers::NONE)).unwrap();
        assert!(matches!(ui.modal, Some(Modal::Info { .. })));
    }

    #[test]
    fn f4_carries_the_resolved_config_into_the_modal() {
        // The modal must report the EFFECTIVE values: a configured scrollback
        // survives the trip through the real handler.
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.cfg = drover_core::config::UiConfig {
            scrollback: 1500,
            poll_ms: 500,
            ..drover_core::config::UiConfig::default()
        };
        let board = drover_core::board::shared();
        let b = board.blocking_read().clone();
        handle_key(&mut ui, &b, key(KeyCode::F(4), KeyModifiers::NONE)).unwrap();
        match &ui.modal {
            Some(Modal::Settings { cfg }) => {
                assert_eq!(cfg.scrollback, 1500);
                assert_eq!(cfg.poll_ms, 500);
            }
            other => panic!("F4 must open Settings, got {other:?}"),
        }
    }

    #[test]
    fn enter_on_a_show_more_row_reveals_every_pane() {
        // P2 #8: the "… N more" row is a door, not a leaf — Enter on it must
        // drop the whole pane list into the tree (via the more_key), or a host
        // with 30 panes is unusable.
        use drover_core::models::Detected;
        use drover_core::remote_agents_shared::PaneInfo;
        use drover_core::AgentKind;
        let mut b = drover_core::Board {
            agents: vec![drover_core::AgentInfo {
                id: "a1".into(),
                name: "kkk".into(),
                mode: drover_core::remote_agents_shared::AgentMode::Bypass,
                os: "linux".into(),
                arch: "x86_64".into(),
                hostname: "h".into(),
                tags: Vec::new(),
                platform: Default::default(),
                version: "0.1.52".into(),
                autonomous: true,
                accepts_commands: true,
                connected_at: 0,
                connections: None,
                session_id: None,
                update_available: None,
            }],
            ..Default::default()
        };
        b.detected.insert(
            "a1".into(),
            vec![Detected {
                kind: AgentKind::Opencode,
                home: "/home/kkk".into(),
                config_root: String::new(),
                data_root: String::new(),
            }],
        );
        let panes: Vec<PaneInfo> = (0..12)
            .map(|i| PaneInfo {
                target: format!("ra:op{i}.0"),
                pane_id: format!("%{i}"),
                session: "ra".into(),
                window: format!("op{i}"),
                command: "opencode".into(),
                dead: false,
            })
            .collect();
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.view = View::Hosts;
        ui.agent_idx = 0;
        ui.panes = panes;
        ui.expanded.insert("host:a1".into());
        ui.expanded.insert("cli:a1:opencode".into());
        let idx = hosts_tree(&b, &ui)
            .iter()
            .position(|r| r.kind == TreeKind::More)
            .expect("over-cap shows a More row");
        ui.tree_idx = idx;
        crate::hosts::host_keys(&mut ui, &b, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        assert!(
            ui.expanded.contains("more:a1:opencode"),
            "Enter on the More row must reveal all: {:?}",
            ui.expanded
        );
    }
}

#[cfg(test)]
pub(crate) mod direct_mode_tests {
    //! Wave 5: the agent's keyboard. Direct mode forwards EVERY key to the
    //! pane (Tab completion, arrows, ctrl+c, Esc), and `?` is typeable.

    use super::*;

    fn esc_key() -> KeyEvent {
        let mut k = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        k.kind = KeyEventKind::Press;
        k
    }

    fn press(code: KeyCode) -> KeyEvent {
        let mut k = KeyEvent::new(code, KeyModifiers::NONE);
        k.kind = KeyEventKind::Press;
        k
    }

    fn press_ctrl(c: char) -> KeyEvent {
        let mut k = KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
        k.kind = KeyEventKind::Press;
        k
    }

    pub(crate) fn agent(name: &str) -> drover_core::AgentInfo {
        drover_core::AgentInfo {
            id: format!("id-{name}"),
            name: name.into(),
            mode: drover_core::remote_agents_shared::AgentMode::Bypass,
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "h".into(),
            tags: Vec::new(),
            platform: Default::default(),
            version: "0.1.52".into(),
            autonomous: true,
            accepts_commands: true,
            connected_at: 0,
            connections: None,
            session_id: None,
            update_available: None,
        }
    }

    fn task(
        id: &str,
        prompt: &str,
        status: drover_core::remote_agents_shared::TaskStatus,
    ) -> drover_core::remote_agents_shared::AutonomousTask {
        drover_core::remote_agents_shared::AutonomousTask {
            id: id.into(),
            initiator: None,
            prompt: prompt.into(),
            status,
            result: None,
            error: None,
            created_at: 0,
            started_at: None,
            finished_at: None,
            exit_code: None,
        }
    }

    /// A Ui wired to a fake engine that records every `PaneSend` and answers.
    /// `pub(crate)` (cfg(test) only — ships nothing) so the moved modules'
    /// tests can drive their handlers on the real wiring: the src-picker
    /// `p` → `task_list` round trip, dialogs' esc/inbox rebuild, confirm's
    /// `do_action`.
    #[test]
    fn config_file_changed_tracks_mtime_once_per_change() {
        let dir = std::env::temp_dir().join(format!(
            "drover-cfg-chg-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(&path, "[ui]\npoll_ms = 1000\n").unwrap();
        let mut last = None;
        // First sight initializes the tracker AND reports the change.
        assert!(config_file_changed(&dir, &mut last));
        // Unchanged file: quiet.
        assert!(!config_file_changed(&dir, &mut last));
        // Rewrite (bump the mtime explicitly — some filesystems have 1s
        // granularity): changed again.
        std::fs::write(&path, "[ui]\npoll_ms = 250\n").unwrap();
        let bumped = std::time::SystemTime::now() + std::time::Duration::from_secs(2);
        filetime_set(&path, bumped);
        assert!(config_file_changed(&dir, &mut last), "the rewrite reports");
        assert!(
            !config_file_changed(&dir, &mut last),
            "quiet after the reload"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Set a file's mtime explicitly (mtime granularity workaround).
    #[cfg(test)]
    fn filetime_set(path: &std::path::Path, t: std::time::SystemTime) {
        let f = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        f.set_modified(t).unwrap();
    }

    #[test]
    fn apply_ui_config_updates_the_live_fields() {
        let (mut ui, _cap) = ui_with_engine();
        let fresh = drover_core::config::UiConfig {
            notify: "off".into(),
            scrollback: 1234,
            poll_ms: 500,
            ..Default::default()
        };
        ui.apply_ui_config(&fresh);
        assert_eq!(ui.cfg.notify, "off");
        assert_eq!(ui.cfg.poll_ms, 500);
        assert_eq!(ui.scrollback, 1234);
        assert_eq!(ui.poll_ticks, 2, "500 ms / 250 = 2 ticks");
        assert!(
            matches!(ui.notify_mode, crate::notify::NotifyMode::Off),
            "the notify mode re-derived"
        );
    }

    /// PaneKill targets the fake wire has seen (the kill confirm's guard
    /// test reads this — the fake answers Ok, so success is otherwise
    /// unobservable). Only kill-flow tests push here; filter by the
    /// test's target before asserting.
    pub(crate) static FAKE_WIRE_KILLS: std::sync::Mutex<Vec<String>> =
        std::sync::Mutex::new(Vec::new());

    /// Wave 770: TaskCancel ids the fake wire has seen (the journal
    /// stop-confirm's guard, the kill capture's sibling).
    pub(crate) static FAKE_WIRE_CANCELS: std::sync::Mutex<Vec<String>> =
        std::sync::Mutex::new(Vec::new());

    /// Wave 786: the search-family asks the fake wire has seen, as
    /// `(host, kind, tag)` — `search` carries the query, `get` the session
    /// id. The fleet fan-out's guard reads this: a hit from host X must
    /// ask host X for its context, and the fleet ask must reach every
    /// drivable host (the fake answers Ok, so success is otherwise
    /// unobservable). Statics are shared across parallel tests — assert
    /// through a per-test UNIQUE needle, never on the whole vec (the
    /// kill-capture's rule).
    pub(crate) static FAKE_WIRE_ASKS: std::sync::Mutex<Vec<(String, &'static str, String)>> =
        std::sync::Mutex::new(Vec::new());

    /// Wave 748: opt-in pane answers for the detached-read guards. A test
    /// sets them through [`FakePaneAnswers`] (Drop clears — even on a
    /// failed assert) and the fake wire answers PaneList/PaneRead from
    /// them; unset, the fake answers plain `Ok` as before.
    pub(crate) static FAKE_WIRE_PANES: std::sync::Mutex<
        Vec<drover_core::remote_agents_shared::PaneInfo>,
    > = std::sync::Mutex::new(Vec::new());
    pub(crate) static FAKE_WIRE_TEXT: std::sync::Mutex<Option<String>> =
        std::sync::Mutex::new(None);

    /// RAII guard: set the fake answers for the test's duration, always
    /// clear — a panicked assert must not leak its fixture into a later
    /// test. The guard holds a GLOBAL fixture lock: tests run in parallel
    /// and a static cleared mid-flight by another test's Drop once raced a
    /// read worker's round-trip (found as a flaky kill test) — holders
    /// serialize instead.
    pub(crate) static FAKE_WIRE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    pub(crate) struct FakePaneAnswers(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);
    impl FakePaneAnswers {
        /// A text-only fixture: pane lists keep the "no list" default.
        pub(crate) fn text_only(text: &str) -> Self {
            let guard = Self(FAKE_WIRE_LOCK.lock().unwrap());
            *FAKE_WIRE_TEXT.lock().unwrap() = Some(text.to_string());
            guard
        }
        pub(crate) fn panes(panes: Vec<drover_core::remote_agents_shared::PaneInfo>) -> Self {
            let guard = Self(FAKE_WIRE_LOCK.lock().unwrap());
            *FAKE_WIRE_PANES.lock().unwrap() = panes;
            guard
        }
        /// Chain AFTER `panes` — one guard per test (a second take would
        /// deadlock on the non-reentrant fixture lock).
        pub(crate) fn with_text(self, text: &str) -> Self {
            *FAKE_WIRE_TEXT.lock().unwrap() = Some(text.to_string());
            self
        }
    }
    impl Drop for FakePaneAnswers {
        fn drop(&mut self) {
            FAKE_WIRE_PANES.lock().unwrap().clear();
            *FAKE_WIRE_TEXT.lock().unwrap() = None;
        }
    }

    pub(crate) fn ui_with_engine() -> (
        Ui,
        std::sync::mpsc::Receiver<(String, bool, Option<String>)>,
    ) {
        let (wake, _wr) = mpsc::channel::<()>(1);
        let (req, mut rx) = mpsc::channel::<UiRequest>(16);
        let (cap_tx, cap_rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            while let Some(msg) = rx.blocking_recv() {
                match msg {
                    UiRequest::Cmd {
                        agent, cmd, reply, ..
                    } => {
                        // P3 #10: the arm form's src picker lists the dst
                        // host's live tasks — answer with two fake ones.
                        // (matches! binds nothing, so `cmd` stays usable below.)
                        let is_task_list =
                            matches!(cmd, drover_core::remote_agents_shared::Command::TaskList);
                        // Wave 748: opt-in pane answers for the
                        // detached-read guards. Empty statics keep the old
                        // plain-Ok default (a PaneList answer of `Ok` =
                        // "the wire answered no list"). Computed BEFORE the
                        // PaneSend destructure below moves `cmd`.
                        let answer = if is_task_list {
                            Ok(drover_core::remote_agents_shared::CommandResult::TaskList {
                                tasks: vec![
                                    task(
                                        "t-1",
                                        "build backend",
                                        drover_core::remote_agents_shared::TaskStatus::Running,
                                    ),
                                    task(
                                        "t-2",
                                        "audit deps",
                                        drover_core::remote_agents_shared::TaskStatus::Done,
                                    ),
                                ],
                            })
                        } else {
                            match &cmd {
                                drover_core::remote_agents_shared::Command::PaneList => {
                                    let fake = FAKE_WIRE_PANES.lock().unwrap().clone();
                                    if fake.is_empty() {
                                        Ok(drover_core::remote_agents_shared::CommandResult::Ok)
                                    } else {
                                        Ok(drover_core::remote_agents_shared::CommandResult::PaneList { panes: fake })
                                    }
                                }
                                drover_core::remote_agents_shared::Command::PaneRead { .. } => {
                                    match FAKE_WIRE_TEXT.lock().unwrap().clone() {
                                        Some(text) => Ok(
                                            drover_core::remote_agents_shared::CommandResult::PaneText { text },
                                        ),
                                        None => Ok(drover_core::remote_agents_shared::CommandResult::Ok),
                                    }
                                }
                                _ => Ok(drover_core::remote_agents_shared::CommandResult::Ok),
                            }
                        };
                        // The kill confirm's wire proof (wave 724): a
                        // PaneKill the fake receives is parked here for the
                        // test to read (the fake itself answers Ok). Borrow
                        // FIRST — the PaneSend destructure below moves cmd.
                        if let drover_core::remote_agents_shared::Command::PaneKill { target } =
                            &cmd
                        {
                            FAKE_WIRE_KILLS.lock().unwrap().push(target.clone());
                        }
                        if let drover_core::remote_agents_shared::Command::TaskCancel { id } = &cmd
                        {
                            FAKE_WIRE_CANCELS.lock().unwrap().push(id.clone());
                        }
                        if let drover_core::remote_agents_shared::Command::SessionSearch {
                            query,
                            ..
                        } = &cmd
                        {
                            FAKE_WIRE_ASKS.lock().unwrap().push((
                                agent.clone(),
                                "search",
                                query.clone(),
                            ));
                        }
                        if let drover_core::remote_agents_shared::Command::SessionGet {
                            id, ..
                        } = &cmd
                        {
                            FAKE_WIRE_ASKS
                                .lock()
                                .unwrap()
                                .push((agent.clone(), "get", id.clone()));
                        }
                        // The wave-912 address pins: WHERE each pane verb
                        // went (the id the spine addressed it with).
                        if let drover_core::remote_agents_shared::Command::PaneList = &cmd {
                            FAKE_WIRE_ASKS.lock().unwrap().push((
                                agent.clone(),
                                "pl",
                                String::new(),
                            ));
                        }
                        if let drover_core::remote_agents_shared::Command::PaneRead {
                            target, ..
                        } = &cmd
                        {
                            FAKE_WIRE_ASKS.lock().unwrap().push((
                                agent.clone(),
                                "pread",
                                target.clone(),
                            ));
                        }
                        if let drover_core::remote_agents_shared::Command::PaneSend {
                            text, ..
                        } = &cmd
                        {
                            FAKE_WIRE_ASKS.lock().unwrap().push((
                                agent.clone(),
                                "psend",
                                text.clone(),
                            ));
                        }
                        if let drover_core::remote_agents_shared::Command::PaneSend {
                            text,
                            enter,
                            keys,
                            ..
                        } = cmd
                        {
                            let _ = cap_tx.send((text, enter, keys));
                        }
                        let _ = reply.send(answer);
                    }
                    UiRequest::Rescan { reply, .. } => {
                        let _ = reply.send(Ok(()));
                    }
                }
            }
        });
        let board = drover_core::board::shared();
        {
            let mut b = board.blocking_write();
            b.agents = vec![agent("local")];
        }
        // A UNIQUE store per test: a fixed temp path leaked workflows between
        // test runs (and between tests), so `store.list().first()` could
        // return another run's row — the "typed src lost a source" failure
        // was exactly that, not a parser bug.
        let store = std::env::temp_dir().join(format!("drover-direct-{}.db", uuid::Uuid::new_v4()));
        let (job_tx, jobs) = std::sync::mpsc::channel::<JobDone>();
        let (send_tx, send_rx) = std::sync::mpsc::sync_channel::<SendJob>(SEND_QUEUE_CAP);
        // The REAL send worker: enqueued pane verbs reach this fake wire,
        // so the capture-based guards (direct typing, kill confirm) drive
        // the same FIFO path production does.
        spawn_send_worker(req.clone(), send_rx, job_tx.clone());
        // The REAL read worker (wave 748): switch fills and tick reads ride
        // the same FIFO path production does.
        let (read_tx, read_rx) = std::sync::mpsc::sync_channel::<ReadJob>(READ_QUEUE_CAP);
        spawn_read_worker(req.clone(), read_rx, job_tx.clone());
        let ui = Ui {
            own_session: None,
            board,
            store: Arc::new(Store::load(store)),
            wake,
            locally_failed_mail: Vec::new(),
            locally_cancelled_wf: Vec::new(),
            req,
            job_tx,
            jobs,
            send_tx,
            read_tx,
            strip_host: Some("id-local".into()), // the wave-912 keyspace: the fixture roster is agent("local")
            view: View::Screen,
            agent_idx: 0,
            sel_id: String::new(),
            sel_name: String::new(),
            panes: vec![drover_core::remote_agents_shared::PaneInfo {
                target: "ra:test.0".into(),
                pane_id: "%1".into(),
                session: "ra".into(),
                window: "test".into(),
                command: "bash".into(),
                dead: false,
            }],
            pane_idx: 0,
            pane_sel: None,
            pending_pane: None,
            fleet_search: None,
            screen: String::new(),
            scroll: 0,
            screen_h: 10,
            tree_h: 10,
            screen_w: 150,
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
            toasts: Vec::new(),
            notify_mode: crate::notify::NotifyMode::Off,
            term_caps: crate::notify::TermCaps::default(),
            notif_prev: None,
            cfg: drover_core::config::UiConfig::default(),
            scrollback: drover_core::config::DEFAULT_SCROLLBACK,
            poll_ticks: 1,
        };
        (ui, cap_rx)
    }

    #[test]
    fn ctrl_t_toggles_direct_mode() {
        let (mut ui, _cap) = ui_with_engine();
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press_ctrl('t')).unwrap();
        assert!(ui.direct, "ctrl+t enters direct mode when a pane exists");
        handle_key(&mut ui, &board, press_ctrl('t')).unwrap();
        assert!(!ui.direct, "ctrl+t again returns to compose");
    }

    #[test]
    fn direct_mode_forwards_text_then_tab_to_the_pane() {
        // Typing is coalesced; a special key flushes the text first, then
        // sends the key — exactly what a terminal does (bash sees "ls " then
        // Tab and completes in place).
        let (mut ui, cap) = ui_with_engine();
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press_ctrl('t')).unwrap();
        for ch in ['l', 's', ' '] {
            handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
        }
        assert!(
            ui.input.as_str().is_empty(),
            "direct mode never touches the compose line"
        );
        handle_key(&mut ui, &board, press(KeyCode::Tab)).unwrap();
        let first = cap.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
        assert_eq!(first, ("ls ".to_string(), false, None), "text first");
        let second = cap.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
        assert_eq!(
            second,
            (String::new(), false, Some("Tab".into())),
            "then Tab"
        );
    }

    #[test]
    fn direct_mode_sends_enter_escape_and_ctrl_c_as_keys() {
        let (mut ui, cap) = ui_with_engine();
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press_ctrl('t')).unwrap();
        // ctrl+c must go to the pane (interrupt the agent), not quit drover.
        handle_key(&mut ui, &board, press_ctrl('c')).unwrap();
        handle_key(&mut ui, &board, press(KeyCode::Esc)).unwrap();
        handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
        let mut keys: Vec<String> = Vec::new();
        while let Ok((_, _, k)) = cap.recv_timeout(std::time::Duration::from_millis(300)) {
            if let Some(k) = k {
                keys.push(k);
            }
        }
        assert_eq!(keys, vec!["C-c", "Escape", "Enter"]);
        assert!(ui.direct, "still in direct mode (ctrl+c is not a quit)");
    }

    #[test]
    fn question_mark_is_typeable_in_the_screen_view() {
        // Wave 2's live find: `?` opened help, so `Continue?` could never be
        // typed into a pane. Screen = the agent's keyboard.
        let (mut ui, _cap) = ui_with_engine();
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press(KeyCode::Char('?'))).unwrap();
        assert!(
            ui.modal.is_none(),
            "`?` must not open help in the screen view"
        );
        assert_eq!(ui.input.as_str(), "?", "`?` goes to the compose line");
    }

    #[test]
    fn question_mark_still_opens_help_in_the_list_views() {
        let (mut ui, _cap) = ui_with_engine();
        ui.view = View::Workflows;
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press(KeyCode::Char('?'))).unwrap();
        assert!(matches!(ui.modal, Some(Modal::Info { .. })));
    }

    #[test]
    fn direct_mode_requires_a_pane() {
        let (mut ui, _cap) = ui_with_engine();
        ui.panes.clear();
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press_ctrl('t')).unwrap();
        assert!(!ui.direct, "no pane → stays in compose mode");
        assert!(ui.toasts.iter().any(|t| t.text.contains("no pane")));
    }

    /// Wave 839 live find: compose ⏎ with text and NO pane returned
    /// silently — the footer advertises `⏎ send`, and a silent no-op is
    /// the 838 class (an advertised verb that swallows). The refusal
    /// speaks and KEEPS the draft: start a pane and the same ⏎ sends it.
    #[test]
    fn compose_send_without_a_pane_speaks_and_keeps_the_draft() {
        let (mut ui, cap) = ui_with_engine();
        ui.panes.clear();
        ui.view = View::Screen;
        ui.input.insert("hi there");
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("no pane to type into — ctrl+p starts one")),
            "the refusal speaks: {:?}",
            ui.toasts
        );
        assert_eq!(
            ui.input.as_str(),
            "hi there",
            "the draft stays — start a pane and the same ⏎ sends it"
        );
        assert!(
            cap.try_recv().is_err(),
            "nothing went out on the wire: {:?}",
            ui.toasts
        );
        // An EMPTY line has nothing to send — the no-op stays silent (an
        // idle ⏎ must not toast on every press).
        ui.toasts.clear();
        ui.input.clear();
        handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
        assert!(
            ui.toasts.is_empty(),
            "an empty ⏎ stays silent: {:?}",
            ui.toasts
        );
    }

    /// Wave 839: on a send-only host the no-pane refusal never advises
    /// `ctrl+p starts one` — ctrl+p refuses there (the pane can never
    /// exist). Both no-pane doors (compose ⏎ and ctrl+t direct) speak the
    /// ctrl+p guard's own words instead, and both keep the compose draft.
    #[test]
    fn the_no_pane_refusal_on_a_send_only_host_never_advises_ctrl_p() {
        let (mut ui, cap) = ui_with_engine();
        let mut so = agent("drover");
        so.autonomous = false;
        so.accepts_commands = false;
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![so];
        }
        ui.panes.clear();
        ui.view = View::Screen;
        ui.input.insert("hi there");
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
        assert!(
            ui.toasts.iter().any(|t| t
                .text
                .contains("drover is send-only — pick a host that runs things")),
            "the refusal names the send-only host: {:?}",
            ui.toasts
        );
        assert!(
            !ui.toasts
                .iter()
                .any(|t| t.text.contains("ctrl+p starts one")),
            "no dead advice: ctrl+p refuses on this host: {:?}",
            ui.toasts
        );
        assert_eq!(ui.input.as_str(), "hi there", "the draft stays");
        assert!(cap.try_recv().is_err(), "nothing went out on the wire");

        // The direct door says the same: the mode does not open and the
        // words are the send-only ones, not "ctrl+p starts one".
        ui.toasts.clear();
        handle_key(&mut ui, &board, press_ctrl('t')).unwrap();
        assert!(!ui.direct, "no pane → stays in compose mode");
        assert!(
            ui.toasts.iter().any(|t| t.text.contains("send-only")),
            "direct names the send-only host: {:?}",
            ui.toasts
        );
        assert!(
            !ui.toasts
                .iter()
                .any(|t| t.text.contains("ctrl+p starts one")),
            "no dead advice from the direct door: {:?}",
            ui.toasts
        );
    }

    /// Wave 841: `ctrl+k` without a pane aimed swallowed silently — the
    /// footer advertises `ctrl+k kill`, and an advertised verb has only
    /// two honest states: action or words (the 839 rule). The refusal
    /// forks by capability: a capable host names the key that acts, a
    /// send-only host never advises the ctrl+p that would refuse back.
    #[test]
    fn ctrl_k_without_a_pane_speaks_the_situations_words() {
        let (mut ui, cap) = ui_with_engine();
        ui.panes.clear();
        ui.view = View::Screen;
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press_ctrl('k')).unwrap();
        assert!(
            ui.modal.is_none(),
            "no pane — no kill question: {:?}",
            ui.modal
        );
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("no pane to kill — ctrl+p starts one")),
            "the refusal names the key that acts: {:?}",
            ui.toasts
        );
        assert!(
            cap.try_recv().is_err(),
            "nothing went out on the wire: {:?}",
            ui.toasts
        );

        // The send-only host: the pane can never exist — the words are the
        // ctrl+p guard's, never advice pointing at a pane it cannot have.
        ui.toasts.clear();
        let mut so = agent("drover");
        so.autonomous = false;
        so.accepts_commands = false;
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![so];
        }
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press_ctrl('k')).unwrap();
        assert!(
            ui.modal.is_none(),
            "a refusal never opens the question: {:?}",
            ui.modal
        );
        assert!(
            ui.toasts.iter().any(|t| t
                .text
                .contains("drover is send-only — pick a host that runs things")),
            "the refusal names the send-only host: {:?}",
            ui.toasts
        );
        assert!(
            !ui.toasts.iter().any(|t| t.text.contains("no pane to kill")),
            "no advice that points at a pane this host can never have: {:?}",
            ui.toasts
        );
    }

    #[test]
    fn esc_still_closes_modals_with_direct_mode_off() {
        // Regression pin for §5: the Esc contract must survive new routing.
        let (mut ui, _cap) = ui_with_engine();
        ui.modal = Some(Modal::Info {
            title: "h".into(),
            body: "b".into(),
            scroll: 0,
        });
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, esc_key()).unwrap();
        assert!(ui.modal.is_none());
    }
}

#[cfg(test)]
mod roster_reaim_tests {
    //! Wave 745 live find (#24): the roster is the engine's (sorted in
    //! publish, managed hosts first) — a peer leaving or a host joining
    //! shifts rows UNDER the bare index, and the strip/screen hung under
    //! another host's header (ctrl+k built "kill on drover" out of local's
    //! panes). The selection is keyed by ID (the wave-912 address truth,
    //! the wave-909 resolver's console edition): re-aim moves the index, a
    //! gone host resets the strip honestly, like an explicit switch — and
    //! a NAME-TWIN never captures the re-aim, because the name is display,
    //! the id is the address.

    use super::direct_mode_tests::{agent, ui_with_engine};
    use super::*;
    use drover_core::remote_agents_shared::PaneInfo;

    fn press(code: KeyCode) -> KeyEvent {
        let mut k = KeyEvent::new(code, KeyModifiers::NONE);
        k.kind = KeyEventKind::Press;
        k
    }

    /// Replace the roster in the SHARED board (what publish does) and return
    /// the snapshot clone (what the console loop passes to retarget).
    fn roster(ui: &mut Ui, names: &[&str]) -> Board {
        let mut b = ui.board.blocking_write();
        b.agents = names.iter().map(|n| agent(n)).collect();
        b.clone()
    }

    /// Two same-named hosts (two consoles, two companions named `local`)
    /// with DIFFERENT ids — the twin world the wave-909/911 family lives
    /// in. The ids are explicit so the fixtures read like the roster does.
    fn twin(id: &str) -> drover_core::AgentInfo {
        let mut a = agent("local");
        a.id = id.into();
        a
    }

    #[test]
    fn the_reaim_follows_the_id_never_the_first_name_twin() {
        let (mut ui, _cap) = ui_with_engine();
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![twin("twin-a"), twin("twin-b"), agent("kkk")];
        }
        // The operator aims at the SECOND twin (the tree row's click).
        ui.point_agent(1);
        assert_eq!(ui.agent_id(), "twin-b");
        assert_eq!(ui.sel_id, "twin-b", "the aim records the id");
        // A join sorts in FRONT of the twins: rows shift, the id stays.
        let board = {
            let mut b = ui.board.blocking_write();
            b.agents = vec![agent("kkk"), twin("twin-a"), twin("twin-b")];
            b.clone()
        };
        ui.retarget_agent(&board);
        assert_eq!(ui.agent_idx, 2, "the index moved with the rows");
        assert_eq!(
            ui.agent_id(),
            "twin-b",
            "the aim is still the SAME twin — not the first `local` in the roster"
        );
        // A NAME-keyed re-aim would land on twin-a here (first match) —
        // the exact silent mis-aim the wave-909 resolver refuses on the
        // wire; the console edition refuses it in the state.
    }

    #[test]
    fn the_name_survives_the_departure_for_the_words_only() {
        let (mut ui, _cap) = ui_with_engine();
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![twin("twin-a"), twin("twin-b")];
        }
        ui.point_agent(1); // watching twin-b, named `local`
        assert_eq!(ui.sel_name, "local", "the words' name rides along");
        // twin-b leaves: the roster can no longer resolve the id to a
        // name — the gone-toast still speaks the NAME (from the recorded
        // cache), not a bare id.
        let board = {
            let mut b = ui.board.blocking_write();
            b.agents = vec![twin("twin-a")];
            b.clone()
        };
        ui.retarget_agent(&board);
        assert_eq!(ui.agent_idx, 0, "the explicit-switch reset");
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("local left the roster")),
            "the words carry the departed NAME: {:?}",
            ui.toasts
        );
        // The reset landed on the roster's first row; the address records
        // THAT host (the words' name cache let go of twin-b's).
        assert_eq!(ui.agent_id(), "twin-a");
    }

    #[test]
    fn a_host_joining_in_front_moves_the_index_not_the_target() {
        let (mut ui, _cap) = ui_with_engine();
        ui.record_sel(0); // watching `local`, index 0
                          // A managed host joined and sorts in front: `local` is now index 1.
        let board = roster(&mut ui, &["kkk", "local"]);
        ui.retarget_agent(&board);
        assert_eq!(ui.agent_idx, 1, "the selection follows the NAME");
        assert_eq!(ui.agent_name(), "local");
        assert_eq!(ui.sel_name, "local");
    }

    #[test]
    fn reaim_moves_only_the_index_and_keeps_the_strip() {
        let (mut ui, _cap) = ui_with_engine();
        ui.record_sel(0);
        // The pane strip and the screen belong to `local` — a re-aim is a
        // pure index move, they must stay (no reset, no wire).
        ui.panes = vec![PaneInfo {
            target: "ra:keep.0".into(),
            pane_id: "%9".into(),
            session: "ra".into(),
            window: "keep".into(),
            command: "bash".into(),
            dead: false,
        }];
        let board = roster(&mut ui, &["kkk", "local", "ghost"]);
        ui.retarget_agent(&board);
        assert_eq!(ui.agent_idx, 1);
        assert_eq!(ui.panes.len(), 1, "the strip stays: same agent, new place");
        assert!(ui.toasts.is_empty(), "a silent re-aim makes no noise");
    }

    #[test]
    fn the_watched_host_leaving_resets_the_strip_and_speaks() {
        let (mut ui, _cap) = ui_with_engine();
        ui.record_sel(0); // watching `local`
        ui.panes = vec![PaneInfo {
            target: "ra:gone.0".into(),
            pane_id: "%8".into(),
            session: "ra".into(),
            window: "gone".into(),
            command: "bash".into(),
            dead: false,
        }];
        ui.screen = "stale screen".into();
        // `local` left the room: only `kkk` remains.
        let board = roster(&mut ui, &["kkk"]);
        ui.retarget_agent(&board);
        assert_eq!(ui.agent_idx, 0, "the selection lands on the survivor");
        assert_eq!(ui.sel_name, "kkk");
        assert!(ui.panes.is_empty(), "the stale strip is reset");
        assert!(ui.screen.is_empty(), "the stale screen is reset");
        assert!(
            ui.toasts.iter().any(|t| t.text.contains("local left")),
            "a roster-driven reset says what happened: {:?}",
            ui.toasts
        );
    }

    #[test]
    fn the_reset_is_quiet_on_the_second_tick_of_the_same_empty_roster() {
        let (mut ui, _cap) = ui_with_engine();
        ui.record_sel(0); // watching `local`
        let board = roster(&mut ui, &[]);
        ui.retarget_agent(&board);
        assert_eq!(ui.agent_idx, 0);
        assert_eq!(ui.sel_name, "");
        assert_eq!(ui.toasts.len(), 1, "the lost host spoke once");
        // A second tick on the still-empty roster stays quiet (idempotent).
        ui.retarget_agent(&board);
        assert_eq!(ui.toasts.len(), 1, "no repeated toast on a settled reset");
    }

    #[test]
    fn point_agent_records_the_name_so_wheel_moves_survive_a_roster_change() {
        let (mut ui, _cap) = ui_with_engine();
        let _ = roster(&mut ui, &["kkk", "local"]);
        ui.point_agent(1); // the send-only focus path (also the wheel
                           // onto a send-only tree row)
        assert_eq!(
            ui.sel_name, "local",
            "the aim is recorded, not just the index"
        );
        // The roster reshuffles: the wheel-moved selection still lands on local.
        let board = roster(&mut ui, &["local", "kkk"]);
        ui.retarget_agent(&board);
        assert_eq!(ui.agent_idx, 0);
        assert_eq!(ui.agent_name(), "local");
    }

    #[test]
    fn m_on_an_empty_board_opens_the_inbox_and_esc_closes_it() {
        // BACKLOG #25 resolution (wave 746, live-proven): the wave-745
        // "Tab/M dead on [2] until Esc" was a CAPTURE-SLICE artifact — the
        // inbox paints centered (rows 8+ of 44), the hunt sliced rows 1-6
        // and saw "nothing". The routing itself is correct: M opens the
        // inbox on the EMPTY board, the open inbox swallows Tab/F3/digits
        // (its keys own the keyboard), one Esc closes it and revives the
        // list views. This pin keeps that contract honest.
        let (mut ui, _cap) = ui_with_engine();
        ui.record_sel(0);
        ui.view = View::Screen;
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press(KeyCode::Tab)).unwrap(); // → [2]
        assert_eq!(ui.view, View::Workflows);
        handle_key(&mut ui, &board, press(KeyCode::Char('M'))).unwrap();
        assert!(
            matches!(ui.modal, Some(Modal::Inbox { .. })),
            "M opens the inbox on an empty board"
        );
        // While it is open, the list-view verbs are ITS keys.
        handle_key(&mut ui, &board, press(KeyCode::F(3))).unwrap();
        assert!(ui.modal.is_some(), "F3 does not cut through the open inbox");
        handle_key(&mut ui, &board, press(KeyCode::Char('3'))).unwrap();
        assert_eq!(ui.view, View::Workflows, "digits do not cut through");
        // One Esc closes it — silently and completely (never re-created).
        handle_key(&mut ui, &board, press(KeyCode::Esc)).unwrap();
        assert!(ui.modal.is_none(), "Esc closes the inbox");
        handle_key(&mut ui, &board, press(KeyCode::Char('3'))).unwrap();
        assert_eq!(ui.view, View::Hosts, "the keyboard is alive again");
    }

    #[test]
    fn tab_landing_keeps_the_owned_strip_and_clears_the_alien_one() {
        // Wave 748, the wave-745/#24 contract made precise: a plain Tab
        // cycle (same agent) keeps the strip — the frame on display is the
        // agent's own, real data, and the fresh read replaces it in place
        // (no flash). But the hosts-view wheel moves the selection WITHOUT
        // a refresh, so after a wheel move the strip belongs to the
        // PREVIOUS agent — landing on [1] must clear it AT PRESS: another
        // agent's panes never sit under the new header, even for the
        // reply bound.
        let (mut ui, _cap) = ui_with_engine();
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![agent("local"), agent("kkk")];
        }
        ui.record_sel(0);
        // The strip describes local (the harness preloaded it).
        ui.view = View::Screen;
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press(KeyCode::Tab)).unwrap(); // → [2]
        handle_key(&mut ui, &board, press(KeyCode::Tab)).unwrap(); // → [3]
        handle_key(&mut ui, &board, press(KeyCode::Tab)).unwrap(); // → [1]
        assert_eq!(ui.view, View::Screen);
        assert!(
            !ui.panes.is_empty(),
            "the agent's own strip survives its own landing (no flash)"
        );
        // The wheel moves the cursor to kkk without touching the strip:
        // local's panes are now ALIEN on this selection.
        ui.point_agent(1);
        handle_key(&mut ui, &board, press(KeyCode::Tab)).unwrap(); // → [2]
        handle_key(&mut ui, &board, press(KeyCode::Tab)).unwrap(); // → [3]
        handle_key(&mut ui, &board, press(KeyCode::Tab)).unwrap(); // → [1]
        assert_eq!(ui.agent_name(), "kkk");
        assert!(
            ui.panes.is_empty(),
            "the alien strip clears at press — local's panes never hang under kkk's header"
        );
        assert_eq!(
            ui.strip_host.as_deref(),
            Some("id-kkk"), // the strip speaks ids (wave 912)
            "ownership followed the wheel"
        );
    }
}

#[cfg(test)]
mod id_address_tests {
    //! Wave 912 — the console's spine addresses the fleet by ID: the
    //! switch's list ask, the typing, the canon of name-spawned jobs, the
    //! words' name. The wave-909 rule made state: two same-named hosts are
    //! two hosts, and every wire ask goes to the one the id names.

    use super::direct_mode_tests::{agent, ui_with_engine, FAKE_WIRE_ASKS};

    fn twin(id: &str) -> drover_core::AgentInfo {
        let mut a = agent("local");
        a.id = id.into();
        a
    }

    fn pane(target: &str, window: &str) -> drover_core::remote_agents_shared::PaneInfo {
        drover_core::remote_agents_shared::PaneInfo {
            target: target.into(),
            pane_id: format!("%{window}"),
            session: "ra".into(),
            window: window.into(),
            command: "bash".into(),
            dead: false,
        }
    }

    /// Wait (bounded) until the fake wire saw a pane ask of `kind` FROM
    /// `agent`, and return it. The spawned workers race the test — the
    /// poll is the capture discipline; the unique twin ids make the ask
    /// unmistakably ours (a name-addressed ask would carry `local` and
    /// never surface).
    fn wait_ask(kind: &str, agent: &str, from: std::time::Instant) -> (String, String) {
        let deadline = from + std::time::Duration::from_secs(5);
        loop {
            let asks = FAKE_WIRE_ASKS.lock().unwrap().clone();
            if let Some(hit) = asks
                .iter()
                .find(|(a, k, _)| a == agent && *k == kind)
                .map(|(a, _, t)| (a.clone(), t.clone()))
            {
                return hit;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the {kind} ask never reached the wire as {agent:?}: {asks:?}"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn the_switch_asks_the_aimed_id_not_the_shared_name() {
        let (mut ui, _cap) = ui_with_engine();
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![twin("twin-b-912"), twin("twin-a-912")];
        }
        // The operator aims at the SECOND row — a same-named twin.
        ui.select_agent(1);
        assert_eq!(ui.agent_id(), "twin-a-912");
        let t0 = std::time::Instant::now();
        ui.switch_refresh();
        let (addr, _) = wait_ask("pl", "twin-a-912", t0);
        assert_eq!(
            addr, "twin-a-912",
            "the list ask carries the aimed TWIN's id — a name would refuse ambiguous on the wire"
        );
    }

    #[test]
    fn typing_rides_the_aimed_id() {
        let (mut ui, _cap) = ui_with_engine();
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![twin("twin-a-912"), twin("twin-b-912")];
        }
        ui.select_agent(0); // the first row — still a twin, not "first local"
        ui.panes = vec![pane("ra:b.0", "0")];
        ui.pane_idx = 0;
        ui.direct_buf.push_str("hi twin");
        let t0 = std::time::Instant::now();
        ui.flush_direct();
        let (addr, text) = wait_ask("psend", "twin-a-912", t0);
        assert_eq!(text, "hi twin", "the typed text arrived whole");
        assert_eq!(
            addr, "twin-a-912",
            "the keys went to the aimed twin's id — never to a name"
        );
    }

    #[test]
    fn canon_normalizes_a_name_job_to_its_id() {
        let (ui, _cap) = ui_with_engine();
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![agent("local"), agent("kkk")];
        }
        assert_eq!(ui.canon("local"), "id-local", "a unique name resolves");
        assert_eq!(ui.canon("id-local"), "id-local", "an id passes through");
        assert_eq!(
            ui.canon("ghost"),
            "ghost",
            "an unknown rides (the relay names the miss)"
        );
        // Twins: the name is NOT an address — canon keeps the raw string
        // (the wire refuses it with the resolver's words; ambiguous jobs
        // never enter the caches because Err outcomes skip every drain's
        // cache write).
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![twin("twin-a"), twin("twin-b")];
        }
        assert_eq!(
            ui.canon("local"),
            "local",
            "an ambiguous name stays raw — the wire judges"
        );
    }

    #[test]
    fn display_name_prefers_the_roster_and_falls_back_to_the_id() {
        let (ui, _cap) = ui_with_engine();
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![agent("local"), agent("kkk")];
        }
        assert_eq!(ui.display_name("id-kkk"), "kkk", "the roster's name");
        assert_eq!(
            ui.display_name("gone-id"),
            "gone-id",
            "a departed id still speaks — honestly, as the id"
        );
    }
}

#[cfg(test)]
mod detached_verb_tests {
    //! Wave 747 — the wave-22/23/745 tail: the USER verbs stopped parking
    //! the console. Resume/search/picker/pane-start/rescan spawn a worker
    //! and return at once; the answer lands in the drain with the verb's
    //! own words; a closed or re-aimed surface is never resurrected.

    use super::direct_mode_tests::{ui_with_engine, FakePaneAnswers};
    use super::*;
    use drover_core::remote_agents_shared::{PaneInfo, SessionMessage, SessionSearchHit};

    fn press(code: KeyCode) -> KeyEvent {
        let mut k = KeyEvent::new(code, KeyModifiers::NONE);
        k.kind = KeyEventKind::Press;
        k
    }

    fn hit(i: usize) -> SessionSearchHit {
        SessionSearchHit {
            provider: "opencode".into(),
            session_id: format!("s{i}"),
            title: format!("dialog {i}"),
            role: "user".into(),
            snippet: format!("match {i}"),
            ts: None,
            seq: i as u32,
            score: 1.0,
            match_count: 1,
            cwd: None,
        }
    }

    fn pane(target: &str, window: &str) -> PaneInfo {
        PaneInfo {
            target: target.into(),
            pane_id: target.into(),
            session: "ra".into(),
            window: window.into(),
            command: "bash".into(),
            dead: false,
        }
    }

    /// The arm form with a prefilled spine (the picker tests' builder): the
    /// spine guard (wave 143) refuses an empty contract before the picker.
    fn arm_form(dst: &str) -> Modal {
        Modal::ArmForm(ArmFormData {
            join_any: false,
            field: 8,
            name: TextEditor::new("wf-spine", true),
            dst: TextEditor::from(dst),
            prompt: TextEditor::new("p", true),
            verify: TextEditor::new("", true),
            verify_on: TextEditor::new("", true),
            max_iter: TextEditor::new("", true),
            wake_in: TextEditor::new("", true),
            gate: false,
            src: TextEditor::new("", true),
        })
    }

    #[test]
    fn resume_enter_returns_at_once_and_the_answer_speaks_from_the_drain() {
        let (mut ui, _cap) = ui_with_engine();
        ui.record_sel(0);
        let board = ui.board.blocking_read().clone();
        ui.modal = Some(Modal::ResumeForm {
            agent: "local".into(),
            provider: "opencode".into(),
            id: "s9".into(),
            title: "fix the build".into(),
            prompt: crate::text_editor::TextEditor::new("go", true),
        });
        let t0 = std::time::Instant::now();
        handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
        assert!(
            t0.elapsed() < std::time::Duration::from_millis(300),
            "the resume ask must not park the console"
        );
        assert!(ui.modal.is_none(), "the form closes at submit");
        assert!(
            ui.toasts.is_empty(),
            "the answer is not in yet — no words invented at press"
        );
        // The fake wire answers Ok → the drain speaks the verb's words.
        ui.drain_until_toast("resume queued");
    }

    #[test]
    fn a_resume_failure_speaks_verbatim_from_the_drain() {
        let (mut ui, _cap) = ui_with_engine();
        ui.job_tx
            .send(JobDone::Resumed {
                agent: "local".into(),
                title: "fix".into(),
                outcome: Err("no reply within the bound".into()),
            })
            .unwrap();
        ui.drain_until_toast("resume: no reply within the bound");
    }

    #[test]
    fn a_queued_resume_leaves_a_tracked_row_for_the_engine_poll() {
        let (mut ui, _cap) = ui_with_engine();
        ui.job_tx
            .send(JobDone::Resumed {
                agent: "local".into(),
                title: "fix the build".into(),
                outcome: Ok(
                    drover_core::remote_agents_shared::CommandResult::TaskQueued {
                        id: "task-9".into(),
                    },
                ),
            })
            .unwrap();
        ui.drain_until_toast("resumed");
        // BACKLOG #29: the console's resume door tracks the queued task —
        // the engine's poll list carries it live and unannounced, so the
        // F3 journal will speak the start and the end after the toast.
        let live = ui.store.live_resume_tasks().expect("tracking read");
        assert_eq!(live.len(), 1, "one queued resume = one tracked row");
        assert_eq!(live[0].agent, "local");
        assert_eq!(live[0].dialog, "fix the build", "the TUI speaks the title");
        assert_eq!(live[0].task_id, "task-9");
        assert!(!live[0].announced, "the engine announces, not the door");
    }

    #[test]
    fn the_dialog_chain_speaks_the_hosts_name_not_its_uuid() {
        // Wave 766, live find: ⏎ on a host row built the DialogPicker with
        // the peer's UUID, and the UUID rode ResumeForm → the wire ask →
        // the only immediate feedback (`resumed "…" on 26acd364-… → task
        // …`); the search form's no-hits word did the same. The roster's
        // word is the NAME — every other verb speaks it.
        use drover_core::remote_agents_shared::SessionMeta;
        let (mut ui, _cap) = ui_with_engine();
        let uuid = "26acd364-642c-4ee7-b743-183252da57d7";
        {
            let mut b = ui.board.blocking_write();
            b.agents[0].id = uuid.into();
            b.agents[0].name = "local".into();
            b.agents[0].accepts_commands = true;
            b.sessions.insert(
                uuid.into(),
                drover_core::board::HostSessions {
                    list: vec![SessionMeta {
                        provider: "opencode".into(),
                        id: "s9".into(),
                        title: "fix the build".into(),
                        updated: 0,
                        cwd: None,
                        resumable: true,
                    }],
                    active: Vec::new(),
                },
            );
        }
        ui.view = View::Hosts;
        ui.tree_idx = 0;
        ui.agent_idx = 0;
        let board = ui.board.blocking_read().clone();
        crate::hosts::host_keys(&mut ui, &board, press(KeyCode::Enter)).unwrap();
        let picker = match ui.modal.clone() {
            Some(m @ Modal::DialogPicker { .. }) => m,
            other => panic!("⏎ on a host opens the dialogs picker, got {other:?}"),
        };
        // ⏎ inside the picker: the resume form rides the same word.
        match picker {
            Modal::DialogPicker {
                agent,
                agent_id,
                sessions,
                active,
                cursor,
                win,
                ..
            } => crate::dialogs::picker_key(
                &mut ui,
                agent,
                agent_id,
                sessions,
                active,
                cursor,
                crate::text_editor::TextEditor::new("", false),
                false,
                win,
                &press(KeyCode::Enter),
            )
            .unwrap(),
            _ => unreachable!(),
        }
        match &ui.modal {
            Some(Modal::ResumeForm { agent, .. }) => {
                assert_eq!(agent, "local", "the resume form speaks the name");
            }
            other => panic!("⏎ on a resumable row opens the resume form, got {other:?}"),
        }
    }

    #[test]
    fn search_enter_keeps_the_form_and_the_drain_fills_hits() {
        let (mut ui, _cap) = ui_with_engine();
        ui.record_sel(0);
        let board = ui.board.blocking_read().clone();
        ui.modal = Some(Modal::SearchForm {
            agent: "local".into(),
            query: crate::text_editor::TextEditor::new("needle", true),
        });
        let t0 = std::time::Instant::now();
        handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
        assert!(
            t0.elapsed() < std::time::Duration::from_millis(300),
            "the search ask must not park the console"
        );
        assert!(
            matches!(ui.modal, Some(Modal::SearchForm { .. })),
            "the form stays with the query on screen"
        );
        // The fake wire answers Ok (no list) → "no hits" Info.
        ui.drain_until(&|ui| matches!(ui.modal, Some(Modal::Info { .. })));
        let Some(Modal::Info { body, .. }) = &ui.modal else {
            unreachable!()
        };
        assert!(body.contains("no hits for"), "honest empty answer: {body}");
        assert!(body.contains("needle"), "the query names the search");
    }

    #[test]
    fn a_search_answer_for_a_closed_or_retyped_form_is_dropped() {
        // Retyped query: the answer belongs to an older search — the form
        // the operator is typing into must survive untouched.
        let (mut ui, _cap) = ui_with_engine();
        let board = ui.board.blocking_read().clone();
        ui.modal = Some(Modal::SearchForm {
            agent: "local".into(),
            query: crate::text_editor::TextEditor::new("needle", true),
        });
        handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
        handle_key(&mut ui, &board, press(KeyCode::Char('x'))).unwrap();
        ui.job_tx
            .send(JobDone::Searched {
                agent: "local".into(),
                query: "needle".into(),
                outcome: Ok(vec![hit(1)]),
            })
            .unwrap();
        ui.drain_jobs();
        assert!(
            matches!(ui.modal, Some(Modal::SearchForm { .. })),
            "a stale answer never replaces the form"
        );
        // Closed form: the hits are never resurrected out of nowhere.
        ui.modal = None;
        ui.job_tx
            .send(JobDone::Searched {
                agent: "local".into(),
                query: "needle".into(),
                outcome: Ok(vec![hit(1)]),
            })
            .unwrap();
        ui.drain_jobs();
        assert!(ui.modal.is_none(), "a closed surface is never resurrected");
    }

    #[test]
    fn rescan_press_returns_at_once_and_speaks_from_the_drain() {
        let (mut ui, _cap) = ui_with_engine();
        ui.record_sel(0);
        ui.view = View::Hosts;
        let host = ui.agent().expect("focused host");
        let t0 = std::time::Instant::now();
        rescan(&mut ui, &host);
        assert!(
            t0.elapsed() < std::time::Duration::from_millis(300),
            "the scan ask must not park the console for RESCAN_WAIT"
        );
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("scan of local started")),
            "the press says the scan is on its way: {:?}",
            ui.toasts
        );
        // The fake wire answers the scan Ok → the drain closes the loop.
        ui.drain_until_toast("re-scanned local");
        // The still-running note is the worker's honest timeout word.
        ui.job_tx
            .send(JobDone::Scanned {
                words: "scan of local still running — board updates when it lands".into(),
                err: false,
            })
            .unwrap();
        ui.drain_jobs();
        assert!(
            ui.toasts.iter().any(|t| t
                .text
                .contains("still running — board updates when it lands")),
            "the timeout keeps its words"
        );
    }

    #[test]
    fn pane_start_returns_at_once_and_the_strip_lands_from_the_drain() {
        let (mut ui, _cap) = ui_with_engine();
        ui.record_sel(0);
        let board = ui.board.blocking_read().clone();
        ui.modal = Some(Modal::PaneForm {
            field: 1,
            agent: crate::text_editor::TextEditor::new("local", true),
            name: crate::text_editor::TextEditor::new("", true),
            cli_idx: 0,
            clis: vec![0],
            job: None,
        });
        let t0 = std::time::Instant::now();
        handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
        assert!(
            t0.elapsed() < std::time::Duration::from_millis(300),
            "the pane-start ask must not park the console"
        );
        assert!(ui.modal.is_none(), "the form closes at submit");
        assert!(ui.toasts.is_empty(), "no words invented at press");
        // The fake wire answers Ok → the toast (the verb's words) + the aim.
        ui.drain_until_toast("pane 'shell'");
        assert_eq!(
            ui.pending_pane.as_ref().map(|p| p.name.as_str()),
            Some("shell"),
            "wave 703: the started pane is aimed at"
        );
        // The detached pane list lands it (same host only) — the pending
        // ask resolves onto the started pane.
        ui.job_tx
            .send(JobDone::Read {
                kind: ReadKind::List,
                agent: "local".into(),
                outcome: Ok(drover_core::remote_agents_shared::CommandResult::PaneList {
                    panes: vec![pane("ra:shell.0", "shell")],
                }),
            })
            .unwrap();
        ui.drain_jobs();
        assert!(ui.panes.iter().any(|p| p.target == "ra:shell.0"));
        assert_eq!(ui.pane_idx, 0, "the started pane is selected");
        assert_eq!(ui.pending_pane, None, "the ask resolved");
        // A pane list for ANOTHER host lands nowhere.
        ui.job_tx
            .send(JobDone::Read {
                kind: ReadKind::List,
                agent: "kkk".into(),
                outcome: Ok(drover_core::remote_agents_shared::CommandResult::PaneList {
                    panes: vec![pane("ra:other.0", "other")],
                }),
            })
            .unwrap();
        ui.drain_jobs();
        assert!(!ui.panes.iter().any(|p| p.target == "ra:other.0"));
    }

    #[test]
    fn a_pane_start_failure_speaks_verbatim_from_the_drain() {
        let (mut ui, _cap) = ui_with_engine();
        ui.job_tx
            .send(JobDone::PaneStarted {
                agent: "local".into(),
                name: "shell".into(),
                cli: 0,
                outcome: Err("the host is gone".into()),
            })
            .unwrap();
        ui.drain_until_toast("start pane: the host is gone");
        assert_eq!(ui.pending_pane, None, "a failed start aims nowhere");
    }

    /// Wave 782 live find (BACKLOG #31): the peer answers Ok to a pane
    /// start with a DUPLICATE window name and starts nothing — the
    /// acceptance toast lied forever. Wave 783: the pane list is the
    /// judge — a name that was already listed AT the ask aims at the
    /// existing pane and corrects the toast (no new window appeared).
    #[test]
    fn a_duplicate_pane_name_gets_the_honest_correction_from_the_list() {
        let (mut ui, _cap) = ui_with_engine();
        // An empty fixture (default `Ok` answers) under the global lock:
        // the detached list fired by the drain must not race a foreign
        // fixture into the verdict.
        let _guard = FakePaneAnswers::panes(vec![]);
        // The operator sits on the host: the strip holds local's list with
        // `shell` ALREADY there (the duplicate the peer will refuse).
        ui.strip_host = Some("id-local".into()); // the strip speaks ids (wave 912)
        ui.panes = vec![pane("ra:shell.0", "shell"), pane("ra:bash.0", "bash")];
        ui.job_tx
            .send(JobDone::PaneStarted {
                agent: "local".into(),
                name: "shell".into(),
                cli: 0,
                outcome: Ok(drover_core::remote_agents_shared::CommandResult::Ok),
            })
            .unwrap();
        ui.drain_until_toast("pane 'shell'");
        assert!(
            ui.pending_pane.as_ref().is_some_and(|p| p.was_listed),
            "the before-state says the name was already listed"
        );
        // The fresh list shows the SAME panes: nothing new appeared.
        ui.job_tx
            .send(JobDone::Read {
                kind: ReadKind::List,
                agent: "local".into(),
                outcome: Ok(drover_core::remote_agents_shared::CommandResult::PaneList {
                    panes: vec![pane("ra:shell.0", "shell"), pane("ra:bash.0", "bash")],
                }),
            })
            .unwrap();
        ui.drain_until_toast("was already listed");
        assert_eq!(ui.pending_pane, None, "the ask is spent on the verdict");
        assert_eq!(
            ui.pane_sel.as_deref(),
            Some("ra:shell.0"),
            "the existing pane is aimed at (the closest truth to the ask)"
        );
    }

    /// THE 895 pin: the pane was started via the form's editable
    /// `on agent` field — the ask lives on kkk while the operator aims at
    /// local. The AIMED host's silent lists must NOT judge the ask (the
    /// old rule declared the pane "never appeared" while it lived on
    /// kkk's own tmux); only kkk's own list spends it — honestly, and
    /// without jumping the strip off the aimed host.
    #[test]
    fn a_pane_started_on_another_host_is_judged_by_its_own_hosts_lists() {
        let (mut ui, _cap) = ui_with_engine();
        let _guard = FakePaneAnswers::panes(vec![]);
        ui.strip_host = Some("id-local".into()); // the strip speaks ids (wave 912)
        ui.panes = vec![pane("ra:bash.0", "bash")];
        ui.job_tx
            .send(JobDone::PaneStarted {
                agent: "kkk".into(),
                name: "shell".into(),
                cli: 0,
                outcome: Ok(drover_core::remote_agents_shared::CommandResult::Ok),
            })
            .unwrap();
        ui.drain_until_toast("pane 'shell' (shell) on kkk");
        let ask = ui.pending_pane.clone().expect("the ask rides");
        assert_eq!(ask.agent, "kkk", "the ask carries the pane's own host");
        // Two silent lists from the AIMED host: under the old rule these
        // declared the pane "never appeared". They are not the judge.
        let silent = Ok(drover_core::remote_agents_shared::CommandResult::PaneList {
            panes: vec![pane("ra:bash.0", "bash")],
        });
        ui.job_tx
            .send(JobDone::Read {
                kind: ReadKind::List,
                agent: "local".into(),
                outcome: silent.clone(),
            })
            .unwrap();
        ui.drain_jobs();
        ui.job_tx
            .send(JobDone::Read {
                kind: ReadKind::List,
                agent: "local".into(),
                outcome: silent,
            })
            .unwrap();
        ui.drain_jobs();
        assert!(
            ui.pending_pane
                .as_ref()
                .is_some_and(|p| p.agent == "kkk" && p.polls == 0),
            "the aimed host's lists cannot judge a kkk pane: {:?}",
            ui.pending_pane
        );
        assert!(
            !ui.toasts.iter().any(|t| t.text.contains("never appeared")),
            "no verdict words from the wrong host's lists"
        );
        // The pane's OWN host answers with the pane: the ask is spent,
        // honestly and silently (the acceptance toast already spoke; the
        // strip stays on the aimed host).
        ui.job_tx
            .send(JobDone::Read {
                kind: ReadKind::List,
                agent: "kkk".into(),
                outcome: Ok(drover_core::remote_agents_shared::CommandResult::PaneList {
                    panes: vec![pane("ra:shell.0", "shell")],
                }),
            })
            .unwrap();
        ui.drain_jobs();
        assert_eq!(
            ui.pending_pane, None,
            "the pane's own host's list spent the ask"
        );
        assert!(
            !ui.toasts.iter().any(|t| t.text.contains("never appeared")),
            "the pane appeared — no lie after the fact"
        );
        assert!(
            ui.pane_sel.is_none(),
            "the strip keeps the aimed host's panes: no cross-host jump"
        );
    }

    /// The patience branch of the verdict: a start the lists never confirm
    /// speaks after two silent checks instead of riding forever (the
    /// backlog-31 mitigator's "never appeared").
    #[test]
    fn a_start_that_never_appears_speaks_after_two_silent_lists() {
        let (mut ui, _cap) = ui_with_engine();
        let _guard = FakePaneAnswers::panes(vec![]);
        ui.strip_host = Some("id-local".into()); // the strip speaks ids (wave 912)
        ui.panes = vec![pane("ra:bash.0", "bash")];
        ui.job_tx
            .send(JobDone::PaneStarted {
                agent: "local".into(),
                name: "shell".into(),
                cli: 0,
                outcome: Ok(drover_core::remote_agents_shared::CommandResult::Ok),
            })
            .unwrap();
        ui.drain_until_toast("pane 'shell'");
        let ask = ui.pending_pane.clone().expect("the ask rides");
        assert!(!ask.was_listed, "the name was not listed at the ask");
        // First silent list: patience, no verdict words yet.
        let list = Ok(drover_core::remote_agents_shared::CommandResult::PaneList {
            panes: vec![pane("ra:bash.0", "bash")],
        });
        ui.job_tx
            .send(JobDone::Read {
                kind: ReadKind::List,
                agent: "local".into(),
                outcome: list.clone(),
            })
            .unwrap();
        ui.drain_jobs();
        assert_eq!(
            ui.pending_pane.as_ref().map(|p| p.polls),
            Some(1),
            "one silent check counted, the ask still rides"
        );
        assert!(
            !ui.toasts.iter().any(|t| t.text.contains("never appeared")),
            "no verdict words after the first silent check"
        );
        // Second silent list: the ask speaks its honest word and is spent.
        ui.job_tx
            .send(JobDone::Read {
                kind: ReadKind::List,
                agent: "local".into(),
                outcome: list,
            })
            .unwrap();
        ui.drain_until_toast("never appeared");
        assert_eq!(ui.pending_pane, None, "the ask is spent");
        assert_eq!(ui.pane_sel, None, "nothing to aim at: the selection stands");
    }

    #[test]
    fn cited_jump_lands_only_while_the_cursor_is_on_the_cited_hit() {
        let (mut ui, _cap) = ui_with_engine();
        ui.record_sel(0);
        let board = ui.board.blocking_read().clone();
        ui.modal = Some(Modal::SearchHits {
            agent: "local".into(),
            hits: vec![hit(1), hit(2)],
            cursor: 0,
            win: 0,
        });
        let t0 = std::time::Instant::now();
        handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
        assert!(
            t0.elapsed() < std::time::Duration::from_millis(300),
            "the cited-context ask must not park the console"
        );
        assert!(
            matches!(ui.modal, Some(Modal::SearchHits { .. })),
            "the hits view stays while the answer is in flight"
        );
        ui.job_tx
            .send(JobDone::Cited {
                agent: "local".into(),
                session_id: "s1".into(),
                seq: 1,
                outcome: Ok(Some(vec![SessionMessage {
                    role: "user".into(),
                    text: "the cited line".into(),
                    ts: None,
                    waiting: None,
                }])),
            })
            .unwrap();
        ui.drain_jobs();
        assert!(
            matches!(ui.modal, Some(Modal::TranscriptView { .. })),
            "the transcript opens over the hits"
        );
        // The operator moved on (another hit, another host): the answer
        // must not yank them back.
        ui.modal = Some(Modal::SearchHits {
            agent: "local".into(),
            hits: vec![hit(1), hit(2)],
            cursor: 1,
            win: 0,
        });
        ui.job_tx
            .send(JobDone::Cited {
                agent: "local".into(),
                session_id: "s1".into(),
                seq: 1,
                outcome: Ok(Some(vec![SessionMessage {
                    role: "user".into(),
                    text: "late".into(),
                    ts: None,
                    waiting: None,
                }])),
            })
            .unwrap();
        ui.drain_jobs();
        assert!(
            matches!(ui.modal, Some(Modal::SearchHits { .. })),
            "a stale citation never yanks the cursor's row"
        );
        // No transcript in the answer: the hits stay, silently.
        ui.job_tx
            .send(JobDone::Cited {
                agent: "local".into(),
                session_id: "s2".into(),
                seq: 2,
                outcome: Ok(None),
            })
            .unwrap();
        ui.drain_jobs();
        assert!(matches!(ui.modal, Some(Modal::SearchHits { .. })));
        // A wire error speaks and restores the hits.
        ui.job_tx
            .send(JobDone::Cited {
                agent: "local".into(),
                session_id: "s2".into(),
                seq: 2,
                outcome: Err("peer silent".into()),
            })
            .unwrap();
        ui.drain_until_toast("transcript: peer silent");
        assert!(matches!(ui.modal, Some(Modal::SearchHits { .. })));
    }

    #[test]
    fn host_tasks_open_lands_the_picker_and_drops_when_the_form_is_gone() {
        // The REAL path: the arm form's `p` press spawns, the fake wire
        // answers TaskList with two tasks, the drain opens the picker over
        // the carried form.
        let (mut ui, _cap) = ui_with_engine();
        ui.record_sel(0);
        let board = ui.board.blocking_read().clone();
        ui.modal = Some(arm_form("local"));
        handle_key(&mut ui, &board, press(KeyCode::Char('p'))).unwrap();
        ui.drain_until(&|ui| matches!(ui.modal, Some(Modal::SrcPicker(_))));
        let Some(Modal::SrcPicker(p)) = &ui.modal else {
            unreachable!()
        };
        assert_eq!(p.agent, "local");
        assert_eq!(p.tasks.len(), 2, "the fake's TaskList landed");
        // The form is gone (the operator submitted it away): the answer is
        // dropped — a picker is never resurrected over nothing.
        let (mut ui, _cap) = ui_with_engine();
        ui.modal = Some(arm_form("local"));
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press(KeyCode::Char('p'))).unwrap();
        ui.modal = None;
        std::thread::sleep(std::time::Duration::from_millis(150));
        ui.drain_jobs();
        assert!(ui.modal.is_none(), "a closed form gains no picker");
        assert!(
            !ui.toasts.iter().any(|t| t.text.contains("no tasks")),
            "no words for an answer that had nowhere to land"
        );
    }

    // === wave 913: the strip verbs address the aimed host's id =============

    use super::direct_mode_tests::agent;

    fn press_ctrl(c: char) -> KeyEvent {
        let mut k = KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
        k.kind = KeyEventKind::Press;
        k
    }

    fn twins_ui() -> (
        Ui,
        std::sync::mpsc::Receiver<(String, bool, Option<String>)>,
    ) {
        // Two command-capable hosts sharing the NAME (`local`), distinct
        // ids — the roster the whole wave-913 family speaks against.
        let (mut ui, cap) = ui_with_engine();
        let mut twin_b = agent("local");
        twin_b.id = "twin-b".into();
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![agent("local"), twin_b];
        }
        ui.agent_idx = 1; // the SECOND twin is aimed
        (ui, cap)
    }

    /// ctrl+p's prefill is the aimed twin's ID (the wave-913 keyspace): the
    /// shared name would ride into the resolver's honest ambiguity refusal
    /// and the pane would never start on either twin. Neutralize the
    /// prefill back to `agent_name()` and this reads "local" — the defect.
    #[test]
    fn ctrl_p_prefills_the_aimed_twins_id_not_the_shared_name() {
        let (mut ui, _cap) = twins_ui();
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press_ctrl('p')).unwrap();
        match &ui.modal {
            Some(Modal::PaneForm { agent, .. }) => {
                assert_eq!(
                    agent.as_str(),
                    "twin-b",
                    "the prefill is the aimed twin's id, not the shared name"
                );
            }
            other => panic!("the form opened, got {other:?}"),
        }
    }

    /// ctrl+k's confirm: the question speaks the name (the words), the
    /// action rides the id (the wire) — on twins the kill lands on the
    /// aimed host, never on a first name match. Neutralize the action's
    /// address back to `agent_name()` and this reads "local" — the defect.
    #[test]
    fn ctrl_k_confirms_a_kill_that_rides_the_aimed_twins_id() {
        let (mut ui, _cap) = twins_ui();
        ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
            target: "ra:shell.0".into(),
            pane_id: "%1".into(),
            session: "ra".into(),
            window: "shell".into(),
            command: "bash".into(),
            dead: false,
        }];
        ui.pane_idx = 0;
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press_ctrl('k')).unwrap();
        let Some(Modal::Confirm {
            question, then_do, ..
        }) = &ui.modal
        else {
            panic!("the kill confirm opened");
        };
        assert!(
            question.contains("kill pane ra:shell.0 on local?"),
            "the words keep the name: {question}"
        );
        match then_do.as_ref() {
            Action::KillPane { agent, target } => {
                assert_eq!(agent, "twin-b", "the wire rides the aimed twin's id");
                assert_eq!(target, "ra:shell.0");
            }
            other => panic!("the kill action, got {other:?}"),
        }
    }

    /// Wave 914: on a UNIQUE roster the prefill speaks the NAME again —
    /// the resolver takes the name to exactly this host, so the human word
    /// rides the wire (the wave-913 uuid-in-field was honest but hostile
    /// on the common path). The 913 twins pin above keeps the id where the
    /// name is ambiguous. Neutralize aim_prefill to the id and this reads
    /// "id-local" — the regression returns.
    #[test]
    fn ctrl_p_prefills_the_name_when_the_name_is_the_address() {
        let (mut ui, _cap) = ui_with_engine(); // roster: one `local`
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press_ctrl('p')).unwrap();
        match &ui.modal {
            Some(Modal::PaneForm { agent, .. }) => {
                assert_eq!(
                    agent.as_str(),
                    "local",
                    "a unique name IS the address — the words return"
                );
            }
            other => panic!("the form opened, got {other:?}"),
        }
    }

    /// The host-row forms address the ROW (the 913/914 family's last
    /// surfaces): `/` (the host's history search) and `K` (the provider
    /// key) open with the aimed twin's ID — the bare NAME would collect
    /// the query and the secret into forms that could never send (the
    /// resolver refuses "names 2 hosts" at the submit). Neutralize the
    /// open-sites back to `a.name` and both read "local" — the defect.
    #[test]
    fn the_host_row_forms_address_the_aimed_twins_id() {
        let (mut ui, _cap) = twins_ui();
        {
            let mut b = ui.board.blocking_write();
            for id in ["id-local", "twin-b"] {
                b.detected.insert(
                    id.into(),
                    vec![drover_core::models::Detected {
                        kind: drover_core::AgentKind::Opencode,
                        home: "/home/kkk".into(),
                        config_root: String::new(),
                        data_root: String::new(),
                    }],
                );
            }
        }
        ui.view = View::Hosts;
        ui.tree_idx = 1; // the SECOND twin is the row
        let board = ui.board.blocking_read().clone();
        crate::hosts::host_keys(&mut ui, &board, press(KeyCode::Char('/'))).unwrap();
        match &ui.modal {
            Some(Modal::SearchForm { agent, .. }) => {
                assert_eq!(
                    agent, "twin-b",
                    "the search addresses the aimed twin, not the shared name"
                );
            }
            other => panic!("the search form opened, got {other:?}"),
        }
        ui.modal = None;
        crate::hosts::host_keys(&mut ui, &board, press(KeyCode::Char('K'))).unwrap();
        match &ui.modal {
            Some(Modal::KeyForm { agent, .. }) => {
                assert_eq!(
                    agent,
                    "twin-b",
                    "the key write addresses the aimed twin — the secret never lands in a doomed form"
                );
            }
            other => panic!("the key form opened, got {other:?}"),
        }
    }

    /// The same open-sites on a UNIQUE roster speak the clean name (the
    /// aim_prefill hybrid): the name IS the address, so the words stay
    /// human. Neutralize the hybrid back to the raw id and this reads
    /// "id-local" — the 914 regression on the common path.
    #[test]
    fn the_host_row_forms_speak_the_clean_name_when_it_is_the_address() {
        let (mut ui, _cap) = ui_with_engine(); // roster: one `local`
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![agent("kkk")];
        }
        ui.view = View::Hosts;
        ui.tree_idx = 0;
        let board = ui.board.blocking_read().clone();
        crate::hosts::host_keys(&mut ui, &board, press(KeyCode::Char('/'))).unwrap();
        match &ui.modal {
            Some(Modal::SearchForm { agent, .. }) => {
                assert_eq!(
                    agent, "kkk",
                    "a unique name IS the address — the words stay human"
                );
            }
            other => panic!("the search form opened, got {other:?}"),
        }
    }

    // === wave 822: the last keys that waited on the wire ====================

    /// The ctrl+p form opens INSTANTLY with shell offered — the CLI probe
    /// is a worker's job now; the old code ran the probe ON the keypress
    /// (a full reply bound on a silent host before the form appeared), and
    /// again on every key inside the form.
    #[test]
    fn the_pane_form_opens_instantly_and_the_cli_list_lands_from_the_drain() {
        let (mut ui, _cap) = ui_with_engine();
        ui.view = View::Screen;
        let board = ui.board.blocking_read().clone();
        let mut k = KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL);
        k.kind = KeyEventKind::Press;
        let t0 = std::time::Instant::now();
        handle_key(&mut ui, &board, k).unwrap();
        assert!(
            t0.elapsed() < std::time::Duration::from_millis(300),
            "ctrl+p must not park on the CLI probe"
        );
        let (job_id, form_agent) = match &ui.modal {
            Some(Modal::PaneForm {
                clis, job, agent, ..
            }) => {
                assert_eq!(clis, &[0], "shell offered while the probe flies");
                (
                    job.expect("the probe job is in flight"),
                    agent.as_str().to_string(),
                )
            }
            other => panic!("the form opened, got {other:?}"),
        };
        // The probe lands: the open form's carried list patches (identity:
        // the job id + the agent word). Echo the form's own word — the
        // patch matches what the form carries.
        ui.job_tx
            .send(JobDone::Clis {
                job: job_id,
                agent: form_agent.clone(),
                clis: vec![0, 2],
                err: None,
            })
            .unwrap();
        ui.drain_jobs();
        match &ui.modal {
            Some(Modal::PaneForm { clis, job, .. }) => {
                assert_eq!(clis, &[0, 2], "the probe patched the carried list");
                assert!(job.is_none(), "the probe is done");
            }
            other => panic!("the form survives the patch, got {other:?}"),
        }
        // Identity: a foreign job (or a foreign agent word) never patches.
        ui.job_tx
            .send(JobDone::Clis {
                job: job_id + 100,
                agent: form_agent.clone(),
                clis: vec![0, 1, 2, 3],
                err: None,
            })
            .unwrap();
        ui.job_tx
            .send(JobDone::Clis {
                job: job_id,
                agent: format!("{form_agent}x"),
                clis: vec![0, 1],
                err: None,
            })
            .unwrap();
        ui.drain_jobs();
        match &ui.modal {
            Some(Modal::PaneForm { clis, .. }) => {
                assert_eq!(clis, &[0, 2], "foreign jobs/agents are dropped");
            }
            other => panic!("still open, got {other:?}"),
        }
    }

    /// A failed probe keeps the shell-only snapshot and says so once —
    /// the form works (shell is always offered), the words are honest.
    #[test]
    fn a_failed_cli_probe_keeps_shell_and_speaks_once() {
        let (mut ui, _cap) = ui_with_engine();
        ui.modal = Some(Modal::PaneForm {
            field: 0,
            agent: TextEditor::from("local"),
            name: TextEditor::new("", true),
            cli_idx: 0,
            clis: vec![0],
            job: Some(7),
        });
        ui.job_tx
            .send(JobDone::Clis {
                job: 7,
                agent: "local".into(),
                clis: vec![0],
                err: Some("no reply within the bound".into()),
            })
            .unwrap();
        ui.drain_until_toast("clis: no reply within the bound — shell offered");
        match &ui.modal {
            Some(Modal::PaneForm { clis, job, .. }) => {
                assert_eq!(clis, &[0], "the snapshot kept");
                assert!(job.is_none(), "the probe is spent");
            }
            other => panic!("the form survives, got {other:?}"),
        }
    }

    /// The form's keys cycle the CARRIED list — the old code re-probed the
    /// host ON EVERY KEYPRESS (a reply bound each). The carried [0, 2]
    /// against the fake's wire answer discriminates: cycling to 2 is
    /// possible only from the carried list.
    #[test]
    fn the_pane_form_keys_cycle_the_carried_list_without_wire() {
        let (mut ui, _cap) = ui_with_engine();
        let board = ui.board.blocking_read().clone();
        ui.modal = Some(Modal::PaneForm {
            field: 2,
            agent: TextEditor::from("local"),
            name: TextEditor::new("", true),
            cli_idx: 0,
            clis: vec![0, 2],
            job: None,
        });
        let t0 = std::time::Instant::now();
        handle_key(&mut ui, &board, press(KeyCode::Char(' '))).unwrap();
        assert!(
            t0.elapsed() < std::time::Duration::from_millis(300),
            "a keypress in the form must not probe the host"
        );
        match &ui.modal {
            Some(Modal::PaneForm { cli_idx, .. }) => {
                assert_eq!(*cli_idx, 2, "cycled from the CARRIED list");
            }
            other => panic!("the form stays, got {other:?}"),
        }
    }

    /// The model set is a wire read+write — the ⏎ used to park the console
    /// up to two reply bounds before its toast. Now: the form closes at
    /// once, NO words at press (the sync code toasted within the key when
    /// the wire answered fast — this pin discriminates), the drain speaks
    /// the verb's words.
    #[test]
    fn model_set_enter_returns_at_once_and_the_words_land_from_the_drain() {
        let (mut ui, _cap) = ui_with_engine();
        let board = ui.board.blocking_read().clone();
        ui.modal = Some(Modal::ModelForm {
            agent: "local".into(),
            kind: drover_core::models::AgentKind::Opencode,
            value: TextEditor::new("gpt-x", true),
        });
        let t0 = std::time::Instant::now();
        handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
        assert!(
            t0.elapsed() < std::time::Duration::from_millis(300),
            "the model write must not park the console"
        );
        assert!(ui.modal.is_none(), "the form closes at submit");
        assert!(
            ui.toasts.is_empty(),
            "the write is in flight — no words invented at press"
        );
        // The fake engine answers → the drain speaks the verb's words.
        ui.drain_until_toast("opencode model → gpt-x");
    }

    /// A failed model write speaks verbatim from the drain.
    #[test]
    fn a_failed_model_set_speaks_verbatim_from_the_drain() {
        let (mut ui, _cap) = ui_with_engine();
        ui.job_tx
            .send(JobDone::ModelSet {
                kind: drover_core::models::AgentKind::Opencode,
                model: "gpt-x".into(),
                outcome: Err("no reply within the bound".into()),
            })
            .unwrap();
        ui.drain_until_toast("set model: no reply within the bound");
    }

    /// The key set speaks the MASKED key — the secret never leaves the
    /// worker, it rides neither the job payload nor any surface.
    #[test]
    fn the_key_set_speaks_the_mask_and_never_the_secret() {
        let (mut ui, _cap) = ui_with_engine();
        ui.job_tx
            .send(JobDone::KeySet {
                kind: drover_core::models::AgentKind::Claude,
                provider: "openrouter".into(),
                masked: "sk-…abc4".into(),
                outcome: Ok(()),
            })
            .unwrap();
        ui.drain_until_toast("claude openrouter key → sk-…abc4");
        assert!(
            !ui.toasts.iter().any(|t| t.text.contains("verysecret")),
            "the secret rides no surface"
        );
        // A failed write speaks verbatim.
        ui.job_tx
            .send(JobDone::KeySet {
                kind: drover_core::models::AgentKind::Claude,
                provider: "openrouter".into(),
                masked: "sk-…abc4".into(),
                outcome: Err("no reply within the bound".into()),
            })
            .unwrap();
        ui.drain_until_toast("set key: no reply within the bound");
    }
}

#[cfg(test)]
mod detached_read_tests {
    //! Wave 748 — the last pane reads leave the console thread: the switch
    //! fill clears at press and lands from the read worker; a screen read
    //! only lands while the operator is on that pane and never under copy
    //! mode's pin; a silent switch parks nothing and resurrects nothing.

    use super::direct_mode_tests::{agent, ui_with_engine, FakePaneAnswers};
    use super::freeze_tests::{pane_of, ui_on_engine};
    use super::*;
    use drover_core::remote_agents_shared::PaneInfo;

    fn pane(target: &str, window: &str) -> PaneInfo {
        PaneInfo {
            target: target.into(),
            pane_id: target.into(),
            session: "ra".into(),
            window: window.into(),
            command: "bash".into(),
            dead: false,
        }
    }

    /// The switch clears at press (no alien frame under the new header)
    /// and never parks; the fresh strip lands from the read worker.
    #[test]
    fn select_agent_clears_at_press_and_fills_from_the_drain() {
        let (mut ui, _cap) = ui_with_engine();
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![agent("local"), agent("kkk")];
        }
        ui.record_sel(0);
        let _answers = FakePaneAnswers::panes(vec![pane("ra:build.0", "build")]);
        let t0 = std::time::Instant::now();
        ui.select_agent(1);
        assert!(
            t0.elapsed() < std::time::Duration::from_millis(300),
            "the agent switch must not park on the wire"
        );
        assert_eq!(ui.agent_name(), "kkk", "the switch happened");
        assert!(
            ui.panes.is_empty() && ui.screen.is_empty(),
            "local's strip/screen cleared at press, not at reply"
        );
        // The strip lands from the read worker — owned by kkk now.
        ui.drain_until(&|ui| !ui.panes.is_empty());
        assert_eq!(
            ui.panes
                .iter()
                .map(|p| p.target.as_str())
                .collect::<Vec<_>>(),
            ["ra:build.0"],
            "the fresh strip is kkk's, not local's"
        );
        assert_eq!(
            ui.strip_host.as_deref(),
            Some("id-kkk"), // the strip speaks ids (wave 912)
            "ownership moved"
        );
    }

    /// A silent host: the switch parks nothing, the cleared surface holds
    /// (no resurrection when the read finally fails), and the next tick
    /// re-asks.
    #[test]
    fn a_silent_switch_never_parks_and_holds_no_alien_frame() {
        let panes = vec![pane_of("ra:0.0"), pane_of("ra:1.0")];
        let (mut ui, _seen, _targets) = ui_on_engine(panes, true); // stall
        ui.screen = "the last screen we had".into();
        let t0 = std::time::Instant::now();
        ui.select_agent(0);
        assert!(
            t0.elapsed() < std::time::Duration::from_millis(300),
            "the switch cleared instead of parking on the stalled read"
        );
        assert!(
            ui.panes.is_empty() && ui.screen.is_empty(),
            "the alien frame went at press — the empty strip IS the honest state"
        );
        std::thread::sleep(std::time::Duration::from_millis(80));
        ui.drain_jobs();
        assert!(
            ui.panes.is_empty() && ui.screen.is_empty(),
            "a failed read brings nothing back — no news, no resurrection"
        );
    }

    /// A screen read lands only while the operator is still on that pane:
    /// a late answer for a pane the operator left drops — another pane's
    /// text never hangs under this header. Driven by drain injections so
    /// the landing order is deterministic.
    #[test]
    fn a_screen_read_lands_only_while_the_operator_is_on_the_pane() {
        let (mut ui, _cap) = ui_with_engine();
        let mut second = pane("ra:second.0", "second");
        second.window = "second".into();
        ui.apply_pane_list(vec![pane("ra:test.0", "test"), second.clone()]);
        ui.select_pane(0); // the operator sits on ra:test.0; screen cleared
                           // The operator moves to the second pane BEFORE the first read lands.
        ui.select_pane(1);
        ui.job_tx
            .send(JobDone::Read {
                kind: ReadKind::Screen {
                    target: "ra:test.0".into(),
                    history: 0,
                },
                agent: "local".into(),
                outcome: Ok(drover_core::remote_agents_shared::CommandResult::PaneText {
                    text: "late text for the first pane".into(),
                }),
            })
            .unwrap();
        ui.drain_jobs();
        assert!(
            ui.screen.is_empty(),
            "late text for a pane the operator left lands nowhere"
        );
        // The read for the pane the operator IS on fills the screen.
        ui.job_tx
            .send(JobDone::Read {
                kind: ReadKind::Screen {
                    target: "ra:second.0".into(),
                    history: 0,
                },
                agent: "local".into(),
                outcome: Ok(drover_core::remote_agents_shared::CommandResult::PaneText {
                    text: "the second pane's screen".into(),
                }),
            })
            .unwrap();
        ui.drain_jobs();
        assert_eq!(ui.screen, "the second pane's screen");
    }

    /// Copy mode pins its snapshot: a read already in flight when the mode
    /// was entered must not swap the text under the cursor. The activity
    /// marks still take the fresh text (per-pane data, not the surface).
    #[test]
    fn copy_mode_pin_survives_an_in_flight_screen_read() {
        let (mut ui, _cap) = ui_with_engine();
        ui.select_pane(0); // the screen cleared; a read is in flight
        ui.copy = Some(CopyState {
            cursor: crate::copy_mode::Pos { row: 0, col: 0 },
            anchor: None,
            linewise: false,
        });
        // The in-flight read lands while the mode is pinned.
        ui.job_tx
            .send(JobDone::Read {
                kind: ReadKind::Screen {
                    target: "ra:test.0".into(),
                    history: 0,
                },
                agent: "local".into(),
                outcome: Ok(drover_core::remote_agents_shared::CommandResult::PaneText {
                    text: "late text".into(),
                }),
            })
            .unwrap();
        ui.drain_jobs();
        assert_eq!(
            ui.pane_activity
                // the activity map keys ids (wave 912): canon("local") = id-local
                .get("id-local\u{0}ra:test.0")
                .map(|a| a.last_text.as_str()),
            Some("late text"),
            "the marks still take the fresh text"
        );
        assert!(
            ui.screen.is_empty(),
            "the pinned copy surface did not swap under the cursor"
        );
    }

    /// The kill ack speaks from the drain and the strip follows from the
    /// read worker — the old inline refresh parked the drain 2×2 s on a
    /// silent host.
    #[test]
    fn the_kill_ack_kicks_the_list_and_never_parks_the_drain() {
        let (mut ui, _cap) = ui_with_engine();
        let _answers =
            FakePaneAnswers::panes(vec![pane("ra:rest.0", "rest")]).with_text("rest's screen");
        ui.apply_pane_list(vec![pane("ra:shell.0", "shell"), pane("ra:rest.0", "rest")]);
        ui.pane_idx = 0;
        ui.job_tx
            .send(JobDone::Sent {
                kind: SendKind::KillPane {
                    agent: "local".into(),
                    target: "ra:shell.0".into(),
                },
                agent: "local".into(),
                result: Ok(drover_core::remote_agents_shared::CommandResult::Ok),
                screen: None,
            })
            .unwrap();
        let t0 = std::time::Instant::now();
        ui.drain_until_toast("killed ra:shell.0 on local");
        assert!(
            t0.elapsed() < std::time::Duration::from_millis(300),
            "the drain speaks at once — no wire bound inside drain_jobs"
        );
        // The follow-up list lands: the killed pane is gone, the selection
        // clamped, the screen follows with the fresh pane's text.
        ui.drain_until(&|ui| !ui.screen.is_empty());
        assert_eq!(ui.panes[0].target, "ra:rest.0", "the killed pane dropped");
        assert_eq!(ui.pane_idx, 0, "the selection clamped into the fresh list");
        assert_eq!(ui.screen, "rest's screen", "the screen followed the strip");
    }

    /// Wave 857, live find: the kill ack drops the pane LOCALLY. The last
    /// pane's kill exits the host's tmux server — every later pane-list
    /// errs — and the poll's keep-on-error rule (725) would keep the ghost
    /// and its aim alive forever. The ack is our own action's fact; the
    /// wire's list that follows merely confirms and cannot resurrect.
    #[test]
    fn the_kill_ack_drops_the_pane_locally_a_dead_pane_list_cannot_keep_the_ghost() {
        let (mut ui, _cap) = ui_with_engine();
        // The fixture GUARD, not just the statics: the wire answers are
        // process-global and parallel tests bleed into each other. An
        // empty fixture = the dead-tmux answer (plain Ok = "no list") for
        // every PaneList, faithfully, and the neighbours are locked out.
        let _wire = FakePaneAnswers::panes(vec![]);
        ui.apply_pane_list(vec![pane("ra:shell.0", "shell")]);
        assert_eq!(ui.panes.len(), 1);
        ui.screen = "dead pane's last words".to_string();
        ui.job_tx
            .send(JobDone::Sent {
                kind: SendKind::KillPane {
                    agent: "local".into(),
                    target: "ra:shell.0".into(),
                },
                agent: "local".into(),
                result: Ok(drover_core::remote_agents_shared::CommandResult::Ok),
                screen: None,
            })
            .unwrap();
        ui.drain_until_toast("killed ra:shell.0 on local");
        assert!(
            ui.panes.is_empty(),
            "the ghost must drop at ack, not on the wire"
        );
        assert!(ui.pane_sel.is_none(), "the aim let go of the dead pane");
        assert!(
            ui.screen.is_empty(),
            "the dead pane's text may not hang under the header"
        );
        // The failing refresh lands — and cannot resurrect the ghost.
        std::thread::sleep(std::time::Duration::from_millis(150));
        ui.drain_jobs();
        assert!(
            ui.panes.is_empty(),
            "the keep-on-error rule must not bring the killed pane back"
        );
    }

    /// The tick's pane-list poll on a stalled host: enqueue and return.
    #[test]
    fn the_tick_poll_enqueues_and_returns_at_once_on_a_stalling_host() {
        let panes = vec![pane_of("ra:0.0")];
        let (mut ui, _seen, _targets) = ui_on_engine(panes, true); // stall
        let t0 = std::time::Instant::now();
        ui.poll_panes();
        assert!(
            t0.elapsed() < std::time::Duration::from_millis(300),
            "the ~10 s tick poll must not park the loop on the wire"
        );
    }

    /// Wave 749 — the LAST keypress that still waited on the wire: PPage
    /// crossing into history re-read with scrollback, and the old inline
    /// read parked the key for the 2-s bg bound on a silent host. Now the
    /// crossing enqueues; the honest frame on display stands.
    #[test]
    fn page_into_history_never_parks_and_the_frame_stands() {
        let panes = vec![pane_of("ra:0.0")];
        let (mut ui, _seen, _targets) = ui_on_engine(panes, true); // stall
        ui.screen = (0..25)
            .map(|i| format!("live line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let t0 = std::time::Instant::now();
        ui.scroll_by(10); // 0 -> 10: crosses the live boundary
        assert!(
            t0.elapsed() < std::time::Duration::from_millis(300),
            "the scroll boundary re-read must not park the keypress"
        );
        assert_eq!(ui.scroll, 10, "the scroll happened");
        assert!(
            ui.screen.starts_with("live line 0"),
            "the frame on display stands until the fresh text lands"
        );
        std::thread::sleep(std::time::Duration::from_millis(80));
        ui.drain_jobs();
        assert!(
            ui.screen.starts_with("live line 0"),
            "a failed read brings nothing back — no news, no swap"
        );
    }

    /// On an alive host the scrolled read lands and the screen grows into
    /// the history text.
    #[test]
    fn the_scrolled_read_lands_and_the_screen_grows() {
        let (mut ui, _cap) = ui_with_engine();
        let history = (0..30)
            .map(|i| format!("history line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let _answers = FakePaneAnswers::text_only(&history);
        ui.screen = (0..25)
            .map(|i| format!("live line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        ui.scroll_by(5); // crosses into history
        ui.drain_until(&|ui| ui.screen.starts_with("history line 0"));
        assert_eq!(ui.history, drover_core::config::DEFAULT_SCROLLBACK);
        assert_eq!(ui.scroll, 5, "the view position survived the landing");
    }

    /// The history-window guard: a Screen read lands only when its history
    /// request still matches what the surface wants NOW — a scrolled read
    /// landing after the operator snapped back to live drops (else history
    /// text would hang under the live cursor). Driven by injections, so
    /// the mid-flight world change is deterministic.
    #[test]
    fn a_screen_read_lands_only_while_its_history_window_still_matches() {
        let (mut ui, _cap) = ui_with_engine();
        ui.screen = "live frame".into();
        // Scrolled in flight, live on landing: dropped.
        ui.job_tx
            .send(JobDone::Read {
                kind: ReadKind::Screen {
                    target: "ra:test.0".into(),
                    history: drover_core::config::DEFAULT_SCROLLBACK,
                },
                agent: "local".into(),
                outcome: Ok(drover_core::remote_agents_shared::CommandResult::PaneText {
                    text: "stale history".into(),
                }),
            })
            .unwrap();
        ui.drain_jobs();
        assert_eq!(
            ui.screen, "live frame",
            "history text never hangs under live"
        );
        // Matching window: lands.
        ui.job_tx
            .send(JobDone::Read {
                kind: ReadKind::Screen {
                    target: "ra:test.0".into(),
                    history: 0,
                },
                agent: "local".into(),
                outcome: Ok(drover_core::remote_agents_shared::CommandResult::PaneText {
                    text: "fresh live frame".into(),
                }),
            })
            .unwrap();
        ui.drain_jobs();
        assert_eq!(ui.screen, "fresh live frame");
        assert_eq!(ui.history, 0);
        // Live in flight, scrolled on landing: dropped (the mirror case).
        ui.scroll = 5;
        ui.job_tx
            .send(JobDone::Read {
                kind: ReadKind::Screen {
                    target: "ra:test.0".into(),
                    history: 0,
                },
                agent: "local".into(),
                outcome: Ok(drover_core::remote_agents_shared::CommandResult::PaneText {
                    text: "stale live".into(),
                }),
            })
            .unwrap();
        ui.drain_jobs();
        assert_eq!(
            ui.screen, "fresh live frame",
            "live text never hangs under scrolled"
        );
    }
}

#[cfg(test)]
mod workflow_filter_tests {
    //! P2 #6: `/` starts a live filter on the workflows board, printable +
    //! Backspace type it, Enter keeps it applied, Esc clears + exits. Pins the
    //! routing on the REAL handler so a new layer can't regrow the "dead key"
    //! class: the filter owns letters while typing, and board actions (`y`,
    //! `x`, `t`, `a`) are frozen until it closes.
    use super::*;

    fn press(code: KeyCode) -> KeyEvent {
        let mut k = KeyEvent::new(code, KeyModifiers::NONE);
        k.kind = KeyEventKind::Press;
        k
    }

    fn press_ctrl_u() -> KeyEvent {
        let mut k = KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL);
        k.kind = KeyEventKind::Press;
        k
    }

    fn bare_ui() -> Ui {
        let (wake, _wr) = mpsc::channel::<()>(1);
        let (req, _rr) = mpsc::channel::<UiRequest>(1);
        let (job_tx, jobs) = std::sync::mpsc::channel::<JobDone>();
        let (send_tx, _send_rx) = std::sync::mpsc::sync_channel::<SendJob>(SEND_QUEUE_CAP);
        let (read_tx, _read_rx) = std::sync::mpsc::sync_channel::<ReadJob>(READ_QUEUE_CAP);
        Ui {
            own_session: None,
            board: drover_core::board::shared(),
            store: Arc::new(Store::load(std::env::temp_dir().join("drover-wffilter.db"))),
            wake,
            locally_failed_mail: Vec::new(),
            locally_cancelled_wf: Vec::new(),
            req,
            job_tx,
            jobs,
            send_tx,
            read_tx,
            strip_host: None,
            view: View::Workflows,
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
            toasts: Vec::new(),
            notify_mode: crate::notify::NotifyMode::Off,
            term_caps: crate::notify::TermCaps::default(),
            notif_prev: None,
            cfg: drover_core::config::UiConfig::default(),
            scrollback: drover_core::config::DEFAULT_SCROLLBACK,
            poll_ticks: 1,
        }
    }

    #[test]
    fn slash_starts_typing_and_scans_a_real_query() {
        let mut ui = bare_ui();
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press(KeyCode::Char('/'))).unwrap();
        assert!(ui.wf_filter.typing, "`/` enters filter-typing");
        // Board actions are frozen while typing: `y` must go INTO the query.
        handle_key(&mut ui, &board, press(KeyCode::Char('y'))).unwrap();
        handle_key(&mut ui, &board, press(KeyCode::Char('a'))).unwrap();
        assert_eq!(ui.wf_filter.text(), "ya");
        assert!(ui.detail.is_none(), "no action fired while typing");
    }

    #[test]
    fn backspace_edits_and_esc_clears_for_real() {
        let mut ui = bare_ui();
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press(KeyCode::Char('/'))).unwrap();
        handle_key(&mut ui, &board, press(KeyCode::Char('f'))).unwrap();
        handle_key(&mut ui, &board, press(KeyCode::Char('a'))).unwrap();
        handle_key(&mut ui, &board, press(KeyCode::Backspace)).unwrap();
        assert_eq!(ui.wf_filter.text(), "f");
        handle_key(&mut ui, &board, esc()).unwrap();
        assert_eq!(ui.wf_filter.text(), "", "Esc empties the query");
        assert!(!ui.wf_filter.typing, "Esc exits typing");
    }

    #[test]
    fn enter_keeps_the_filter_applied() {
        let mut ui = bare_ui();
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press(KeyCode::Char('/'))).unwrap();
        handle_key(&mut ui, &board, press(KeyCode::Char('l'))).unwrap();
        handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
        assert!(!ui.wf_filter.typing, "Enter closes typing");
        assert_eq!(ui.wf_filter.text(), "l", "but the filter stays applied");
    }

    #[test]
    fn the_board_row_verbs_freeze_mid_word_and_cannot_cancel() {
        // The freeze contract as a guard (the arm comment, now pinned):
        // mid-word, a stray verb is a LETTER — the dangerous direction is
        // the destructive one. `x` mid-word must not cancel the row the
        // cursor sits on (with the board owning the keys it opens a
        // confirm); y cannot approve, R/s/n cannot act.
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let w = drover_core::workflow::Workflow {
            id: "w-one".into(),
            name: "one".into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: true,
            state: "needs_human:no sources — the join is vacuously met".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: 0,
            state_changed_at: 0,
            wake_at: None,
            fired_task_status: None,
        };
        let _ = ui.store.insert(&w);
        {
            let mut board = ui.board.blocking_write();
            board.workflows = vec![w.clone()];
        }
        ui.view = View::Workflows;
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press(KeyCode::Char('/'))).unwrap();
        for c in "w8".chars() {
            handle_key(&mut ui, &board, press(KeyCode::Char(c))).unwrap();
        }
        handle_key(&mut ui, &board, press(KeyCode::Char('x'))).unwrap();
        assert_eq!(ui.wf_filter.text(), "w8x", "x typed into the query");
        assert!(ui.modal.is_none(), "no confirm opened mid-word");
        let stored = ui
            .store
            .get(&w.id)
            .unwrap()
            .expect("the row is still there");
        assert!(
            stored.state.starts_with("needs_human"),
            "x did not cancel the gated row"
        );
        // The whole verb family freezes: y, R, s, n are letters too.
        for c in ['y', 'R', 's', 'n'] {
            handle_key(&mut ui, &board, press(KeyCode::Char(c))).unwrap();
        }
        assert_eq!(ui.wf_filter.text(), "w8xyRsn", "every verb typed");
        let stored = ui.store.get(&w.id).unwrap().expect("row");
        assert!(
            stored.state.starts_with("needs_human"),
            "nothing acted mid-word"
        );
        assert!(ui.modal.is_none(), "no verb opened its surface");
    }

    #[test]
    fn enter_releases_the_freeze_and_y_acts_on_the_shown_row() {
        // The designed road from typing to verbs: Enter KEEPS the query and
        // hands the board back — the freeze releases exactly there, and `y`
        // approves the row the narrowed board shows (the store row moves).
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let w = drover_core::workflow::Workflow {
            id: "w-one".into(),
            name: "one".into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: true,
            state: "needs_human:no sources — the join is vacuously met".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: 0,
            state_changed_at: 0,
            wake_at: None,
            fired_task_status: None,
        };
        let _ = ui.store.insert(&w);
        {
            let mut board = ui.board.blocking_write();
            board.workflows = vec![w.clone()];
        }
        ui.view = View::Workflows;
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press(KeyCode::Char('/'))).unwrap();
        for c in "one".chars() {
            handle_key(&mut ui, &board, press(KeyCode::Char(c))).unwrap();
        }
        handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
        assert!(!ui.wf_filter.typing, "the freeze is off");
        assert_eq!(ui.wf_filter.text(), "one", "the filter stays applied");
        handle_key(&mut ui, &board, press(KeyCode::Char('y'))).unwrap();
        let stored = ui.store.get(&w.id).unwrap().expect("row");
        assert_eq!(stored.state, "approved", "y approved the shown row");
        assert!(ui.toasts.iter().any(|t| t.text.contains("approved one")));
    }

    #[test]
    fn esc_while_typing_returns_query_to_board_hands() {
        // After Esc, letters belong to the board again (`a` arms a workflow).
        let mut ui = bare_ui();
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press(KeyCode::Char('/'))).unwrap();
        handle_key(&mut ui, &board, esc()).unwrap();
        handle_key(&mut ui, &board, press(KeyCode::Char('a'))).unwrap();
        assert!(
            matches!(ui.modal, Some(Modal::ArmForm(_))),
            "`a` arms again"
        );
        assert!(!ui.wf_filter.typing && ui.wf_filter.text().is_empty());
    }

    #[test]
    fn the_board_filter_edits_mid_line_like_every_typed_line() {
        // Wave 794 (the 792/793 class): the query is a real editor —
        // arrows move the caret once the query has text, the insert lands
        // AT the caret, ctrl+u kills back to its start. Fixing one missed
        // letter no longer means retyping the whole query.
        let mut ui = bare_ui();
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press(KeyCode::Char('/'))).unwrap();
        for c in "flter".chars() {
            handle_key(&mut ui, &board, press(KeyCode::Char(c))).unwrap();
        }
        // ← ← ← parks the caret between `l` and `t`; the missing `i` lands
        // exactly there — mid-line, not appended.
        handle_key(&mut ui, &board, press(KeyCode::Left)).unwrap();
        handle_key(&mut ui, &board, press(KeyCode::Left)).unwrap();
        handle_key(&mut ui, &board, press(KeyCode::Left)).unwrap();
        handle_key(&mut ui, &board, press(KeyCode::Char('i'))).unwrap();
        assert_eq!(
            ui.wf_filter.text(),
            "fliter",
            "the insert lands at the caret"
        );
        assert_eq!(
            ui.wf_filter.edit.cursor(),
            3,
            "the caret rides past the insert"
        );
        handle_key(&mut ui, &board, press_ctrl_u()).unwrap();
        assert_eq!(
            ui.wf_filter.text(),
            "ter",
            "ctrl+u kills from the CARET back and lands the caret at the kill point"
        );
        handle_key(&mut ui, &board, press(KeyCode::End)).unwrap();
        handle_key(&mut ui, &board, press_ctrl_u()).unwrap();
        assert_eq!(
            ui.wf_filter.text(),
            "",
            "caret to the end, kill again: empty"
        );
        assert!(ui.wf_filter.typing, "editing keys never close the filter");
        // An empty query has no caret to move: the arrows stay inert, the
        // board keeps its frozen contract (nothing arms, nothing jumps).
        handle_key(&mut ui, &board, press(KeyCode::Left)).unwrap();
        handle_key(&mut ui, &board, press(KeyCode::Right)).unwrap();
        assert!(ui.wf_filter.typing && ui.wf_filter.text().is_empty());
        assert!(ui.detail.is_none(), "no board action fired while typing");
        // The globals that carry board actions (`r` rescan-wake, `M`
        // inbox) yield to the typing context — wave 726's digit guard,
        // family complete. Found by THIS pin: the `r` in "flter" used to
        // fire the rescan path and silently drop from the query.
        handle_key(&mut ui, &board, press(KeyCode::Char('r'))).unwrap();
        handle_key(&mut ui, &board, press(KeyCode::Char('M'))).unwrap();
        assert_eq!(ui.wf_filter.text(), "rM", "r and M type into the filter");
        assert!(ui.modal.is_none(), "no inbox opened mid-filter");
        assert!(ui.wf_filter.typing, "still typing");
    }

    #[test]
    fn the_board_filter_takes_the_letters_j_and_k() {
        // Wave 884 (the inbox's 795 rule, found live in the journal): a
        // board query naming a workflow with a j or a k was untypeable —
        // the letters moved the shown rows instead. While typing, j/k
        // type; the rows move with the arrows.
        let mut ui = bare_ui();
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press(KeyCode::Char('/'))).unwrap();
        for c in "job".chars() {
            handle_key(&mut ui, &board, press(KeyCode::Char(c))).unwrap();
        }
        assert_eq!(ui.wf_filter.text(), "job", "every letter lands");
        assert!(
            ui.detail.is_none() && ui.modal.is_none(),
            "typing opens nothing, moves nothing"
        );
        // The arrows keep walking the SHOWN rows mid-filter.
        handle_key(&mut ui, &board, press(KeyCode::Down)).unwrap();
        assert!(ui.wf_filter.typing, "the arrows keep the editor open");
        // Esc hands the letters back to the board (the 726 contract).
        handle_key(&mut ui, &board, esc()).unwrap();
        assert!(!ui.wf_filter.typing && ui.wf_filter.text().is_empty());
    }

    fn board_with_wfs(names: &[String]) -> Board {
        let workflows = names
            .iter()
            .enumerate()
            .map(|(i, n)| drover_core::workflow::Workflow {
                id: format!("{i}"),
                name: n.clone(),
                sources: Vec::new(),
                join: drover_core::workflow::Join::All,
                dst_agent: "local".into(),
                prompt: String::new(),
                verify: None,
                max_iterations: 1,
                require_gate: false,
                state: "ended:ok".into(),
                iterations: 0,
                fired_task: None,
                note: None,
                created_at: 0,
                state_changed_at: 0,
                wake_at: None,
                fired_task_status: None,
            })
            .collect();
        Board {
            workflows,
            ..Default::default()
        }
    }

    // --- the header's width tiers (BACKLOG #23) ---------------------------

    fn parked_board(name: &str) -> Board {
        let mut b = board_with_wfs(&[name.to_string()]);
        b.workflows[0].state = "needs_human".into();
        b.room = "drover".into();
        b.session = "abcd1234-ef90-4c2f-9b1a-555555555555".into();
        b
    }

    fn spans_text(spans: &[Span]) -> String {
        spans.iter().map(|s| s.content.to_string()).collect()
    }

    #[test]
    fn verbs_line_yields_whole_segments_from_the_tail_and_keeps_the_last() {
        // Wave 773: the hint-line rule (the 741 header rule's sibling) —
        // whole segments give way, the kept tail survives the narrowest
        // frame, nothing is ever clipped mid-segment.
        let segs = ["a first", "b second", "c third", "d fourth", "e kept"];
        let wide = crate::ui::verbs_line(200, &segs, 1);
        assert_eq!(wide, "a first · b second · c third · d fourth · e kept");
        let mid = crate::ui::verbs_line(40, &segs, 1);
        assert!(
            mid.chars().count() <= 40 && mid.ends_with("e kept"),
            "yields from the tail, keeps the last: {mid}"
        );
        assert!(!mid.contains("d fourth"), "whole segments only: {mid}");
        let narrow = crate::ui::verbs_line(12, &segs, 1);
        assert_eq!(narrow, "e kept", "the kept tail survives: {narrow}");
    }

    #[test]
    fn header_at_full_width_keeps_brand_room_counts_view_and_hints() {
        let b = parked_board("w740");
        let spans = header_spans(&b, View::Screen, 200);
        let text = spans_text(&spans);
        assert!(text.contains("drover"), "brand: {text}");
        assert!(
            text.contains("room drover session abcd1234"),
            "title: {text}"
        );
        assert!(
            text.contains("0 hosts"),
            "counts ride the wide header: {text}"
        );
        assert!(text.contains("[screen]"), "the place: {text}");
        assert!(text.contains("!! 1 needs you"), "the alarm: {text}");
        assert!(
            text.contains("tab views"),
            "the hints still ride at 200: {text}"
        );
    }

    /// The find: at 60 columns the flat header clipped from the right — the
    /// view marker and the NEEDS YOU alarm died FIRST while the static
    /// session identity survived. The tiers invert that: the identity
    /// yields whole segments, the loud words survive.
    #[test]
    fn at_60_columns_the_alarm_and_view_survive_the_session_id_dies() {
        let b = parked_board("w740");
        let spans = header_spans(&b, View::Hosts, 60);
        let text = spans_text(&spans);
        let total: usize = spans.iter().map(Span::width).sum();
        assert!(total <= 60, "the header fits: {total} — {text}");
        assert!(text.contains("[hosts]"), "the place survives: {text}");
        assert!(
            text.contains("!! 1 needs you"),
            "the alarm survives: {text}"
        );
        assert!(
            !text.contains("abcd1234"),
            "the static session id yields first: {text}"
        );
    }

    #[test]
    fn identity_yields_whole_segments_before_the_loud_tail() {
        // 70 columns: the full identity does not fit next to the alarm, so
        // the room/session segment yields WHOLE — counts stay, nothing
        // fragments. The link is offline (`○ offline`, 9 wide), so after
        // brand+link+counts+tail (66) even the shortest hint does not fit
        // (66+1+7 > 70) — the hint tiers honestly to NOTHING, no fragment.
        let b = parked_board("w740");
        let spans = header_spans(&b, View::Screen, 70);
        let text = spans_text(&spans);
        let total: usize = spans.iter().map(Span::width).sum();
        assert!(total <= 70, "the header fits: {total} — {text}");
        assert!(
            !text.contains("room drover"),
            "the title yields before the tail: {text}"
        );
        assert!(text.contains("0 hosts"), "counts outrank hints: {text}");
        assert!(text.contains("!! 1 needs you"), "the alarm: {text}");
        assert!(!text.contains("F1 h"), "no half-cut hint fragment: {text}");
    }

    #[test]
    fn at_sliver_width_the_alarm_outlives_the_view_marker() {
        let b = parked_board("w740");
        let spans = header_spans(&b, View::Hosts, 24);
        let text = spans_text(&spans);
        assert!(text.contains("drover"), "the brand stays: {text}");
        assert!(
            text.contains("!! 1 needs you"),
            "the alarm is the last word to die: {text}"
        );
        assert!(
            !text.contains("[hosts]"),
            "the place name yields at sliver width: {text}"
        );
    }

    #[test]
    fn without_parked_workflows_the_view_marker_is_the_loud_state() {
        let mut b = board_with_wfs(&["w740".to_string()]);
        b.room = "drover".into();
        let spans = header_spans(&b, View::Screen, 24);
        let text = spans_text(&spans);
        assert!(
            text.contains("[screen]"),
            "no alarm: the place name is the loud state: {text}"
        );
        assert!(!text.contains("!!"), "no parked run, no alarm: {text}");
    }

    #[test]
    fn page_down_jumps_a_page_on_the_real_handler() {
        let mut ui = bare_ui();
        let names: Vec<String> = (0..25).map(|i| format!("w{i}")).collect();
        let board = board_with_wfs(&names);
        handle_key(&mut ui, &board, press(KeyCode::PageDown)).unwrap();
        assert_eq!(ui.wf_idx, crate::wf_filter::WF_PAGE, "PgDn moves a page");
        handle_key(&mut ui, &board, press(KeyCode::PageDown)).unwrap();
        assert_eq!(ui.wf_idx, 2 * crate::wf_filter::WF_PAGE, "again");
        // clamping at the end: keep paging stays on the last row
        for _ in 0..3 {
            handle_key(&mut ui, &board, press(KeyCode::PageDown)).unwrap();
        }
        assert_eq!(ui.wf_idx, 24, "clamps to the last row");
    }

    #[test]
    fn page_up_retreats_a_page_and_stops_at_zero() {
        let mut ui = bare_ui();
        let names: Vec<String> = (0..25).map(|i| format!("w{i}")).collect();
        let board = board_with_wfs(&names);
        ui.wf_idx = 24;
        handle_key(&mut ui, &board, press(KeyCode::PageUp)).unwrap();
        assert_eq!(ui.wf_idx, 24 - crate::wf_filter::WF_PAGE);
        handle_key(&mut ui, &board, press(KeyCode::PageUp)).unwrap();
        assert_eq!(ui.wf_idx, 24 - 2 * crate::wf_filter::WF_PAGE);
        handle_key(&mut ui, &board, press(KeyCode::PageUp)).unwrap();
        assert_eq!(ui.wf_idx, 0, "stops at the top");
    }

    #[test]
    fn page_pages_the_filtered_list_on_the_real_handler() {
        // The Добор exists for a LONG *filtered* board: PgDn must page within
        // the shown matches, not the whole board.
        let mut ui = bare_ui();
        let mut names: Vec<String> = (0..30).map(|i| format!("alpha-{i:02}")).collect();
        for i in 0..2 {
            names.push(format!("beta-{i:02}"));
        }
        let board = board_with_wfs(&names);
        ui.wf_filter.set_text("alpha");
        handle_key(&mut ui, &board, press(KeyCode::PageDown)).unwrap();
        assert_eq!(ui.wf_idx, crate::wf_filter::WF_PAGE, "pages within matches");
        handle_key(&mut ui, &board, press(KeyCode::PageDown)).unwrap();
        assert_eq!(ui.wf_idx, 2 * crate::wf_filter::WF_PAGE);
        // 30 alpha matches: from row 20, PgDn clamps to 29 (the last match),
        // never into the beta rows beyond the filtered set.
        handle_key(&mut ui, &board, press(KeyCode::PageDown)).unwrap();
        assert_eq!(ui.wf_idx, 29, "clamps inside the filtered matches");
        handle_key(&mut ui, &board, press(KeyCode::PageUp)).unwrap();
        assert_eq!(ui.wf_idx, 19);
    }

    fn esc() -> KeyEvent {
        let mut k = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        k.kind = KeyEventKind::Press;
        k
    }
}

#[cfg(test)]
mod journal_tests {
    //! P2 #9: F3 opens the orchestrator event journal, type filters by
    //! host/text on the REAL handler (`modal_key`), j/k + PgUp/PgDn + g/G move
    //! the cursor, Esc closes for real. Guards the "journal swallows the
    //! keyboard after Esc" class of bug.
    use super::*;

    fn press(code: KeyCode) -> KeyEvent {
        let mut k = KeyEvent::new(code, KeyModifiers::NONE);
        k.kind = KeyEventKind::Press;
        k
    }

    fn esc() -> KeyEvent {
        let mut k = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        k.kind = KeyEventKind::Press;
        k
    }

    fn ev(agent: Option<&str>, line: &str) -> drover_core::board::JournalLine {
        drover_core::board::JournalLine {
            t: 1_700_000_000_000,
            agent: agent.map(String::from),
            line: line.into(),
        }
    }

    fn board_with_journal() -> (Ui, drover_core::board::Board) {
        let ui = Ui {
            own_session: None,
            board: drover_core::board::shared(),
            store: Arc::new(Store::load(std::env::temp_dir().join("drover-journal.db"))),
            wake: mpsc::channel::<()>(1).0,
            locally_failed_mail: Vec::new(),
            locally_cancelled_wf: Vec::new(),
            req: mpsc::channel::<UiRequest>(1).0,
            job_tx: std::sync::mpsc::channel::<JobDone>().0,
            jobs: std::sync::mpsc::channel::<JobDone>().1,
            send_tx: std::sync::mpsc::sync_channel::<SendJob>(SEND_QUEUE_CAP).0,
            read_tx: std::sync::mpsc::sync_channel::<ReadJob>(READ_QUEUE_CAP).0,
            strip_host: None,
            view: View::Workflows,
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
            toasts: Vec::new(),
            notify_mode: crate::notify::NotifyMode::Off,
            term_caps: crate::notify::TermCaps::default(),
            notif_prev: None,
            cfg: drover_core::config::UiConfig::default(),
            scrollback: drover_core::config::DEFAULT_SCROLLBACK,
            poll_ticks: 1,
        };
        {
            let mut b = ui.board.blocking_write();
            b.journal = vec![
                ev(Some("kkk"), "host joined"),
                ev(Some("kkk"), "scanned · 3 clis"),
                ev(None, "connected · session ab12"),
                ev(Some("beta"), "task t-9 → Failed"),
            ];
        }
        let board = ui.board.blocking_read().clone();
        (ui, board)
    }

    #[test]
    fn f3_opens_the_journal_tail_from_a_list_view() {
        let (mut ui, board) = board_with_journal();
        handle_key(&mut ui, &board, press(KeyCode::F(3))).unwrap();
        match &ui.modal {
            Some(Modal::Journal {
                entries,
                query,
                cursor,
                hx,
                ..
            }) => {
                assert_eq!(entries.len(), 4, "the board tail is snapshotted");
                assert_eq!(query.as_str(), "", "fresh filter");
                assert_eq!(*cursor, 0);
                assert_eq!(*hx, 0, "fresh journal starts un-scrolled");
            }
            other => panic!("F3 must open the journal, got {other:?}"),
        }
    }

    #[test]
    fn f3_on_the_open_journal_closes_it_for_real() {
        // The 890 live trap: the operator reads the journal and presses F3
        // again to leave — the header's "F3 journal" reads as a toggle, and
        // the whole F-family behaves that way (F1/F4 close theirs on any
        // key, ctrl+k closes the palette — the 759 family). The key landed
        // NOWHERE: the fall-through editor arm ate it, the journal stayed,
        // and the next typing went into the filter. The repeated opener
        // closes — and the close arm RETURNS (no re-creation: the
        // invisible-modal class).
        let (mut ui, board) = board_with_journal();
        handle_key(&mut ui, &board, press(KeyCode::F(3))).unwrap();
        assert!(
            matches!(&ui.modal, Some(Modal::Journal { .. })),
            "the journal is open"
        );
        handle_key(&mut ui, &board, press(KeyCode::F(3))).unwrap();
        assert!(ui.modal.is_none(), "F3 again closes — no invisible modal");
        // The keys are free: the next F3 re-opens (a toggle, not a dead
        // state).
        handle_key(&mut ui, &board, press(KeyCode::F(3))).unwrap();
        assert!(
            matches!(&ui.modal, Some(Modal::Journal { .. })),
            "F3 re-opens after its own close"
        );
        // Mid-filter too: F-keys are not letters (the 884 rule is about
        // LETTERS) — the toggle answers on a typed query the same way.
        handle_key(&mut ui, &board, press(KeyCode::Char('e'))).unwrap();
        match &ui.modal {
            Some(Modal::Journal { query, .. }) => {
                assert_eq!(query.as_str(), "e", "the letter types first");
            }
            _ => panic!("modal stays open for the letter"),
        }
        handle_key(&mut ui, &board, press(KeyCode::F(3))).unwrap();
        assert!(ui.modal.is_none(), "F3 closes mid-filter as well");
    }

    #[test]
    fn typing_filters_and_arrows_move_for_real() {
        let (mut ui, board) = board_with_journal();
        handle_key(&mut ui, &board, press(KeyCode::F(3))).unwrap();
        // Type `e` — only the beta host's line matches ("beta", "Failed");
        // a, d, l, t would also type.
        handle_key(&mut ui, &board, press(KeyCode::Char('e'))).unwrap();
        match &ui.modal {
            Some(Modal::Journal { query, cursor, .. }) => {
                assert_eq!(query.as_str(), "e");
                assert_eq!(*cursor, 0);
            }
            _ => panic!("modal stays open"),
        }
        // Wave 884 (the live find: "w884-blocked" landed as
        // "w884-bloced"): with a typed query the letters are the
        // filter's — `j` TYPES; the shown rows move with the ARROWS.
        handle_key(&mut ui, &board, press(KeyCode::Char('j'))).unwrap();
        match &ui.modal {
            Some(Modal::Journal { query, cursor, .. }) => {
                assert_eq!(query.as_str(), "ej", "j types into the query");
                assert_eq!(*cursor, 0, "typing does not move the cursor");
            }
            _ => panic!("modal stays open"),
        }
        handle_key(&mut ui, &board, press(KeyCode::Backspace)).unwrap();
        handle_key(&mut ui, &board, press(KeyCode::Down)).unwrap();
        match &ui.modal {
            Some(Modal::Journal { query, cursor, .. }) => {
                assert_eq!(query.as_str(), "e", "backspace edits, the arrow moves");
                assert_eq!(*cursor, 1, "↓ walks the shown rows mid-filter");
            }
            _ => panic!("modal stays open"),
        }
        // Backspace clears the filter; the full tail is visible again and
        // j/k browse once more (the empty line keeps the browse grammar).
        handle_key(&mut ui, &board, press(KeyCode::Backspace)).unwrap();
        handle_key(&mut ui, &board, press(KeyCode::Char('j'))).unwrap();
        match &ui.modal {
            Some(Modal::Journal { query, cursor, .. }) => {
                assert_eq!(query.as_str(), "");
                assert_eq!(*cursor, 2, "j walks the visible rows");
            }
            _ => panic!("modal stays open"),
        }
        handle_key(&mut ui, &board, press(KeyCode::Char('k'))).unwrap();
        match &ui.modal {
            Some(Modal::Journal { cursor, .. }) => {
                assert_eq!(*cursor, 1, "k walks back up");
            }
            _ => panic!("modal stays open"),
        }
        // A nonsense query empties the visible set and clamps to 0.
        handle_key(&mut ui, &board, press(KeyCode::Char('z'))).unwrap();
        handle_key(&mut ui, &board, press(KeyCode::Char('z'))).unwrap();
        match &ui.modal {
            Some(Modal::Journal { query, cursor, .. }) => {
                assert_eq!(query.as_str(), "zz");
                assert_eq!(*cursor, 0, "clamped when nothing matches");
            }
            _ => panic!("modal stays open"),
        }
        handle_key(&mut ui, &board, esc()).unwrap();
        assert!(ui.modal.is_none(), "Esc must close the journal");
    }

    #[test]
    fn page_home_end_and_esc_for_real() {
        let mut ui = Ui {
            own_session: None,
            board: drover_core::board::shared(),
            store: Arc::new(Store::load(std::env::temp_dir().join("drover-journal2.db"))),
            wake: mpsc::channel::<()>(1).0,
            locally_failed_mail: Vec::new(),
            locally_cancelled_wf: Vec::new(),
            req: mpsc::channel::<UiRequest>(1).0,
            job_tx: std::sync::mpsc::channel::<JobDone>().0,
            jobs: std::sync::mpsc::channel::<JobDone>().1,
            send_tx: std::sync::mpsc::sync_channel::<SendJob>(SEND_QUEUE_CAP).0,
            read_tx: std::sync::mpsc::sync_channel::<ReadJob>(READ_QUEUE_CAP).0,
            strip_host: None,
            view: View::Workflows,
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
            toasts: Vec::new(),
            notify_mode: crate::notify::NotifyMode::Off,
            term_caps: crate::notify::TermCaps::default(),
            notif_prev: None,
            cfg: drover_core::config::UiConfig::default(),
            scrollback: drover_core::config::DEFAULT_SCROLLBACK,
            poll_ticks: 1,
        };
        {
            let mut b = ui.board.blocking_write();
            b.journal = (0..25)
                .map(|i| ev(Some("kkk"), &format!("event {i}")))
                .collect();
        }
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press(KeyCode::F(3))).unwrap();
        // PgDn steps by a page; PgUp back; Home/End jump.
        handle_key(&mut ui, &board, press(KeyCode::PageDown)).unwrap();
        assert!(matches!(&ui.modal, Some(Modal::Journal { cursor: 10, .. })));
        handle_key(&mut ui, &board, press(KeyCode::PageDown)).unwrap();
        assert!(matches!(&ui.modal, Some(Modal::Journal { cursor: 20, .. })));
        handle_key(&mut ui, &board, press(KeyCode::End)).unwrap();
        assert!(matches!(&ui.modal, Some(Modal::Journal { cursor: 24, .. })));
        handle_key(&mut ui, &board, press(KeyCode::Home)).unwrap();
        assert!(matches!(&ui.modal, Some(Modal::Journal { cursor: 0, .. })));
        // g/G too.
        handle_key(&mut ui, &board, press(KeyCode::Char('G'))).unwrap();
        assert!(matches!(&ui.modal, Some(Modal::Journal { cursor: 24, .. })));
        handle_key(&mut ui, &board, press(KeyCode::Char('g'))).unwrap();
        assert!(matches!(&ui.modal, Some(Modal::Journal { cursor: 0, .. })));
        // Esc closes for real — the guard class (see key_close_tests).
        handle_key(&mut ui, &board, esc()).unwrap();
        assert!(ui.modal.is_none(), "Esc must close the journal");
    }

    #[test]
    fn f3_journal_refreshes_live_against_a_growing_board() {
        let (mut ui, board) = board_with_journal();
        handle_key(&mut ui, &board, press(KeyCode::F(3))).unwrap();
        assert!(matches!(&ui.modal, Some(Modal::Journal { cursor: 0, .. })));
        // A peer event lands after the snapshot was taken.
        let mut live = board.journal.clone();
        live.insert(0, ev(None, "host beta left"));
        if let Some(Modal::Journal {
            entries, cursor, ..
        }) = &mut ui.modal
        {
            crate::journal::refresh(entries, &live, cursor); // render() each frame
            assert_eq!(entries.len(), 5, "new events are picked up live");
            assert_eq!(entries[0].line, "host beta left", "newest on top");
            assert_eq!(*cursor, 0, "pinned at the newest end auto-follows");
        }
    }

    #[test]
    fn journal_arrows_scroll_long_lines_and_esc_still_closes() {
        // P2 #9 dobór on the real handler: ←/→ must scroll the hx offset
        // (so a long event line's tail is readable), saturate at 0, survive a
        // filter, and Esc must still close — no regression to the esc guard.
        let (mut ui, board) = board_with_journal();
        handle_key(&mut ui, &board, press(KeyCode::F(3))).unwrap();
        // Left at 0 saturates; Right advances.
        handle_key(&mut ui, &board, press(KeyCode::Left)).unwrap();
        assert!(matches!(&ui.modal, Some(Modal::Journal { hx: 0, .. })));
        handle_key(&mut ui, &board, press(KeyCode::Right)).unwrap();
        handle_key(&mut ui, &board, press(KeyCode::Right)).unwrap();
        assert!(matches!(&ui.modal, Some(Modal::Journal { hx: 2, .. })));
        // hx survives a filter narrowing; with text the letters type
        // (wave 884) and the shown rows move with the ARROWS.
        handle_key(&mut ui, &board, press(KeyCode::Char('e'))).unwrap();
        assert!(matches!(&ui.modal, Some(Modal::Journal { hx: 2, .. })));
        handle_key(&mut ui, &board, press(KeyCode::Char('j'))).unwrap();
        assert!(matches!(&ui.modal, Some(Modal::Journal { hx: 2, .. })));
        let typed = match &ui.modal {
            Some(Modal::Journal { query, .. }) => query.as_str().to_string(),
            _ => String::new(),
        };
        assert_eq!(typed, "ej", "j types mid-filter");
        handle_key(&mut ui, &board, press(KeyCode::Backspace)).unwrap();
        handle_key(&mut ui, &board, press(KeyCode::Down)).unwrap();
        assert!(matches!(
            &ui.modal,
            Some(Modal::Journal {
                hx: 2,
                cursor: 1,
                ..
            })
        ));
        // Esc still closes for real (the invisible-modal guard).
        handle_key(&mut ui, &board, press(KeyCode::Esc)).unwrap();
        assert!(ui.modal.is_none(), "Esc closes the journal after hscroll");
    }
}

#[cfg(test)]
mod src_picker_tests {
    //! P3 #10/37: the arm form's src row → live tasks on any command-capable
    //! host (starts on dst, Tab cycles). `p` opens
    //! the picker (`task_list` over the wire), ⏎ toggles, `g` merges into the
    //! form, Esc returns unchanged. The form is CARRIED — a closed picker can
    //! never eat keys (the invisible-modal bug class).

    use super::*;

    fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        let mut k = KeyEvent::new(code, mods);
        k.kind = KeyEventKind::Press;
        k
    }

    fn arm_form(dst: &str) -> Modal {
        // The spine (name/prompt) is prefilled: these tests concern the
        // picker/verify/wake behaviors, and the form now refuses an empty
        // contract (the wave-143 spine guard) before any of that runs.
        Modal::ArmForm(ArmFormData {
            join_any: false,
            field: 8,
            name: TextEditor::new("wf-spine", true),
            dst: TextEditor::from(dst),
            prompt: TextEditor::new("p", true),
            verify: TextEditor::new("", true),
            verify_on: TextEditor::new("", true),
            max_iter: TextEditor::new("", true),
            wake_in: TextEditor::new("", true),
            gate: false,
            src: TextEditor::new("", true),
        })
    }

    /// `R` on an ENDED workflow pre-fills the arm form from its contract
    /// (name, dst, prompt, verify, gate, sources as `agent:task`); `R` on an
    /// ACTIVE workflow toasts and opens nothing. On the real handler.
    #[test]
    fn capital_r_rearms_an_ended_workflow_into_the_form() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let mut wf = drover_core::workflow::Workflow {
            id: "w-ended".into(),
            name: "nightly".into(),
            sources: vec![
                drover_core::SourceRef {
                    agent: "local".into(),
                    task: "t-1".into(),
                },
                drover_core::SourceRef {
                    agent: "kkk".into(),
                    task: "t-2".into(),
                },
            ],
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: "run the nightly".into(),
            verify: Some(drover_core::workflow::VerifyStep {
                agent: "local".into(),
                command: "cargo test".into(),
            }),
            max_iterations: 3,
            require_gate: true,
            state: "ended:exhausted".into(),
            iterations: 3,
            fired_task: None,
            note: None,
            created_at: 0,
            state_changed_at: 0,
            wake_at: None,
            fired_task_status: None,
        };
        {
            let mut b = ui.board.blocking_write();
            b.workflows = vec![wf.clone()];
        }
        let board = ui.board.blocking_read().clone();
        ui.view = View::Workflows;
        handle_key(
            &mut ui,
            &board,
            key(KeyCode::Char('R'), KeyModifiers::SHIFT),
        )
        .unwrap();
        match &ui.modal {
            Some(Modal::ArmForm(f)) => {
                assert_eq!(f.name.to_string(), "nightly");
                assert_eq!(f.dst.to_string(), "local");
                assert_eq!(f.prompt.to_string(), "run the nightly");
                assert_eq!(f.verify.to_string(), "cargo test");
                assert_eq!(f.verify_on.to_string(), "local", "the verify host carried");
                assert!(f.gate, "gate carried");
                assert_eq!(
                    f.src.to_string(),
                    "local:t-1 kkk:t-2",
                    "sources as agent:task text"
                );
            }
            other => panic!("expected the pre-filled arm form, got {other:?}"),
        }
        // ctrl+n on a fully pre-filled form: every field is filled → the
        // GATE row in one press (wave 52's counting friction, closed).
        ui.detail = None;
        ui.modal = None;
        {
            let mut b = ui.board.blocking_write();
            b.workflows = vec![wf.clone()]; // ended:exhausted — re-armable
        }
        let board = ui.board.blocking_read().clone();
        handle_key(
            &mut ui,
            &board,
            key(KeyCode::Char('R'), KeyModifiers::SHIFT),
        )
        .unwrap();
        assert!(matches!(ui.modal, Some(Modal::ArmForm(_))), "R re-arms");
        handle_key(
            &mut ui,
            &board,
            key(KeyCode::Char('n'), KeyModifiers::CONTROL),
        )
        .unwrap();
        match &ui.modal {
            Some(Modal::ArmForm(f)) => assert_eq!(f.field, 9, "ctrl+n lands on the gate"),
            other => panic!("expected the form, got {other:?}"),
        }
        ui.modal = None; // the first phase left the form open — close it
        wf.state = "fired".into(); // an ACTIVE workflow must refuse re-arm
        {
            let mut b = ui.board.blocking_write();
            b.workflows = vec![wf];
        }
        let board = ui.board.blocking_read().clone();
        handle_key(
            &mut ui,
            &board,
            key(KeyCode::Char('R'), KeyModifiers::SHIFT),
        )
        .unwrap();
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("ended workflows only")),
            "an active workflow refuses re-arm: {:?}",
            ui.toasts
        );
        assert!(
            !matches!(ui.modal, Some(Modal::ArmForm(_))),
            "no form opened for an active workflow"
        );
    }

    #[test]
    fn s_on_a_workflow_row_prefills_the_rows_dst_the_aim_is_only_the_fallback() {
        // The inbox's `s` prefills the selected envelope's host (wave 838):
        // the board's `s` must lead with its own row too — the workflow's
        // dst is the agent this row ran on. The aimed agent (the roster's
        // first host) is only the fallback when no row is selected.
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let wf = drover_core::workflow::Workflow {
            id: "w-s".into(),
            name: "nightly".into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: "run the nightly".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: "ended:failed".into(),
            iterations: 1,
            fired_task: None,
            note: None,
            created_at: 0,
            state_changed_at: 0,
            wake_at: None,
            fired_task_status: None,
        };
        {
            let mut b = ui.board.blocking_write();
            b.workflows = vec![wf];
            b.agents = vec![crate::ui::direct_mode_tests::agent("kkk")]; // the aim — NOT the row's dst
        }
        let board = ui.board.blocking_read().clone();
        ui.view = View::Workflows;
        handle_key(&mut ui, &board, key(KeyCode::Char('s'), KeyModifiers::NONE)).unwrap();
        match &ui.modal {
            Some(Modal::SendForm { to, .. }) => {
                assert_eq!(
                    to.to_string(),
                    "local",
                    "the row's dst leads the prefill (the aim is kkk)"
                );
            }
            other => panic!("expected the send form, got {other:?}"),
        }
        // No row (empty board): the aimed agent is the only word left.
        ui.modal = None;
        {
            let mut b = ui.board.blocking_write();
            b.workflows.clear();
        }
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, key(KeyCode::Char('s'), KeyModifiers::NONE)).unwrap();
        match &ui.modal {
            Some(Modal::SendForm { to, .. }) => {
                assert_eq!(to.to_string(), "kkk", "no row → the aimed agent");
            }
            other => panic!("expected the send form, got {other:?}"),
        }
    }

    #[test]
    fn row_verbs_speak_when_their_row_is_missing() {
        // The 841 rule, row-verb edition: `y approve · x cancel · ⏎ details
        // · t transcript · R re-arm` are advertised by the footer, and on
        // an empty board (or a filter that hides every row) each used to
        // swallow silently. The words teach the affordance that fits the
        // situation: an empty board teaches `a` (the row-independent arm
        // verb), a hiding filter teaches esc — which clears it (the
        // board's own esc contract, BACKLOG #6).
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        {
            let mut b = ui.board.blocking_write();
            b.workflows.clear();
        }
        let board = ui.board.blocking_read().clone();
        ui.view = View::Workflows;
        for verb in ['y', 'x', 't', 'R'] {
            handle_key(
                &mut ui,
                &board,
                key(KeyCode::Char(verb), KeyModifiers::NONE),
            )
            .unwrap();
            assert!(
                ui.toasts
                    .iter()
                    .any(|t| t.text.contains(crate::workflows::BOARD_EMPTY_WORDS)),
                "{verb} on an empty board speaks the situation's words: {:?}",
                ui.toasts
            );
        }
        // ⏎ too — and no detail opens for a row that does not exist.
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains(crate::workflows::BOARD_EMPTY_WORDS)),
            "⏎ on an empty board speaks: {:?}",
            ui.toasts
        );
        assert!(ui.detail.is_none(), "no row — no detail");
        // The filter hides every row: the words name esc (which clears).
        let wf = drover_core::workflow::Workflow {
            id: "w-words".into(),
            name: "nightly".into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: "run the nightly".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: "ended:failed".into(),
            iterations: 1,
            fired_task: None,
            note: None,
            created_at: 0,
            state_changed_at: 0,
            wake_at: None,
            fired_task_status: None,
        };
        {
            let mut b = ui.board.blocking_write();
            b.workflows = vec![wf];
        }
        // handle_key consults the board PARAMETER: re-read it, or the
        // filter phase presses keys against the empty snapshot (the words
        // would say "no workflows" while the filter is the real situation).
        let board = ui.board.blocking_read().clone();
        ui.toasts.clear();
        handle_key(&mut ui, &board, key(KeyCode::Char('/'), KeyModifiers::NONE)).unwrap();
        for c in ['z', 'z', 'z'] {
            handle_key(&mut ui, &board, key(KeyCode::Char(c), KeyModifiers::NONE)).unwrap();
        }
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        handle_key(&mut ui, &board, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
        assert!(
            ui.toasts.iter().any(|t| t
                .text
                .contains("the filter hides every row — esc clears it")),
            "x under a hiding filter teaches esc: {:?}",
            ui.toasts
        );
        assert!(
            !matches!(ui.modal, Some(Modal::Confirm { .. })),
            "no row — no cancel question"
        );
    }

    #[test]
    fn the_board_body_says_which_list_is_empty_under_a_hiding_filter() {
        // The render side of the row-missing words (live find, the 153/154
        // honesty class): with one workflow in the store and `zzz` typed,
        // the header said `filter · 0 of 1` while the body claimed
        // "no workflows — a to arm one" — rows existed, the filter hid
        // them. The body now says WHICH list is empty, in the same words
        // the row verbs speak (FILTER_HIDES_EVERY_ROW).
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let wf = drover_core::workflow::Workflow {
            id: "w-body".into(),
            name: "nightly".into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: "run the nightly".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: "ended:failed".into(),
            iterations: 1,
            fired_task: None,
            note: None,
            created_at: 0,
            state_changed_at: 0,
            wake_at: None,
            fired_task_status: None,
        };
        {
            let mut b = ui.board.blocking_write();
            b.workflows = vec![wf];
        }
        let board = ui.board.blocking_read().clone();
        ui.view = View::Workflows;
        ui.wf_filter.edit = crate::text_editor::TextEditor::new("zzz", true);
        ui.wf_filter.typing = false; // merely applied — no caret glyph
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 44)).unwrap();
        term.draw(|f| render(f, &board, &mut ui)).unwrap();
        let buf = term.backend().buffer();
        let body: String = (0..44)
            .flat_map(|y| (0..150).map(move |x| buf[(x, y)].symbol()))
            .collect();
        assert!(
            body.contains(crate::workflows::FILTER_HIDES_EVERY_ROW),
            "the body names the hiding filter: {body}"
        );
        assert!(
            !body.contains("no workflows — a to arm one"),
            "a hiding filter is not an empty board"
        );
        // The truly empty board keeps its own words — the same dictionary the
        // row verbs' toasts speak (BOARD_EMPTY_WORDS, one sentence).
        {
            let mut b = ui.board.blocking_write();
            b.workflows.clear();
        }
        let board = ui.board.blocking_read().clone();
        ui.wf_filter = crate::wf_filter::WfFilter::default();
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 44)).unwrap();
        term.draw(|f| render(f, &board, &mut ui)).unwrap();
        let buf = term.backend().buffer();
        let body: String = (0..44)
            .flat_map(|y| (0..150).map(move |x| buf[(x, y)].symbol()))
            .collect();
        assert!(
            body.contains("no workflows — a to arm one"),
            "the empty board keeps its own words: {body}"
        );
    }

    #[test]
    fn rearm_prefills_a_multiline_prompt_collapsed_the_form_arms_what_it_shows() {
        // The editor is single-line: a multi-line prompt enters COLLAPSED
        // (the 716 class — a raw \n in the buffer is not a row break). The
        // verbatim text stays on the contract; the form arms what it shows.
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let wf = drover_core::workflow::Workflow {
            id: "w-ml".into(),
            name: "ml".into(),
            sources: vec![],
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: "first line\nsecond line".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: "ended:exhausted".into(),
            iterations: 1,
            fired_task: None,
            note: None,
            created_at: 0,
            state_changed_at: 0,
            wake_at: None,
            fired_task_status: None,
        };
        {
            let mut b = ui.board.blocking_write();
            b.workflows = vec![wf];
        }
        let board = ui.board.blocking_read().clone();
        ui.view = View::Workflows;
        handle_key(
            &mut ui,
            &board,
            key(KeyCode::Char('R'), KeyModifiers::SHIFT),
        )
        .unwrap();
        match &ui.modal {
            Some(Modal::ArmForm(f)) => {
                let p = f.prompt.to_string();
                assert!(!p.contains('\n'), "one line in the editor: {p}");
                assert_eq!(p, "first line second line", "collapsed, words kept");
            }
            other => panic!("expected the arm form, got {other:?}"),
        }
    }

    fn picker(ui: &mut Ui) -> &SrcPickerState {
        match &ui.modal {
            Some(Modal::SrcPicker(p)) => p,
            other => panic!("expected SrcPicker, got {other:?}"),
        }
    }

    #[test]
    fn p_on_src_field_opens_the_picker_for_the_dst_host() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let board = ui.board.blocking_read().clone();
        ui.modal = Some(arm_form("local"));
        handle_key(&mut ui, &board, key(KeyCode::Char('p'), KeyModifiers::NONE)).unwrap();
        // The wire read is detached (wave 747): the answer lands in the drain.
        ui.drain_until(&|ui| matches!(ui.modal, Some(Modal::SrcPicker(_))));
        let p = picker(&mut ui);
        assert_eq!(p.agent, "local", "picker lists the dst host");
        assert_eq!(p.tasks.len(), 2, "task_list answers with the host's tasks");
        assert_eq!(p.tasks[0].id, "t-1");
        assert!(p.picked.is_empty());
        assert_eq!(p.cursor, 0);
        // The form is carried, typed fields survive the round trip.
        assert_eq!(p.form.dst.trim(), "local");
    }

    /// P3 #10-добор: Tab cycles the picker to the next command-capable host
    /// and lists ITS tasks; picks made on other hosts survive the switch
    /// (agent:task pairs, so cross-host picks never collide).
    #[test]
    fn tab_in_the_picker_cycles_hosts_and_keeps_picks() {
        use drover_core::remote_agents_shared::AgentInfo;
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        // The roster: kkk + local accept commands, drover is send-only.
        {
            let mut b = ui.board.blocking_write();
            let mk = |id: &str, name: &str, cmds: bool| AgentInfo {
                id: id.into(),
                name: name.into(),
                mode: drover_core::remote_agents_shared::AgentMode::Bypass,
                os: "linux".into(),
                arch: "x86_64".into(),
                hostname: "h".into(),
                tags: Vec::new(),
                platform: Default::default(),
                version: "0.3.1".into(),
                autonomous: false,
                accepts_commands: cmds,
                connected_at: 0,
                connections: None,
                session_id: None,
                update_available: None,
            };
            b.agents = vec![
                mk("d1", "drover", false),
                mk("k1", "kkk", true),
                mk("l1", "local", true),
            ];
        }
        ui.modal = Some(arm_form("local"));
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, key(KeyCode::Char('p'), KeyModifiers::NONE)).unwrap();
        ui.drain_until(&|ui| matches!(ui.modal, Some(Modal::SrcPicker(_))));
        {
            let p = picker(&mut ui);
            assert_eq!(p.agent, "local");
            assert_eq!(p.hosts, vec!["kkk", "local"], "send-only drover is out");
        }
        // Pick one local task, then Tab → kkk: picks survive, tasks refresh
        // (the Tab's wire read is detached — the drain lands it).
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        handle_key(&mut ui, &board, key(KeyCode::Tab, KeyModifiers::NONE)).unwrap();
        ui.drain_until(&|ui| matches!(&ui.modal, Some(Modal::SrcPicker(p)) if p.agent == "kkk"));
        let p = picker(&mut ui);
        assert_eq!(p.agent, "kkk", "Tab cycles to the next host");
        assert_eq!(p.host_idx, 0, "kkk is index 0 in the sorted list");
        assert_eq!(p.tasks.len(), 2, "kkk's tasks replaced local's list");
        assert_eq!(p.cursor, 0);
        assert_eq!(
            p.picked,
            vec![drover_core::SourceRef {
                agent: "local".into(),
                task: "t-1".into()
            }],
            "cross-host picks survive the switch"
        );
        // Tab again wraps back to local; g merges both into the form text.
        handle_key(&mut ui, &board, key(KeyCode::Tab, KeyModifiers::NONE)).unwrap();
        ui.drain_until(&|ui| matches!(&ui.modal, Some(Modal::SrcPicker(p)) if p.agent == "local"));
        assert_eq!(picker(&mut ui).agent, "local", "wrap-around");
        handle_key(&mut ui, &board, key(KeyCode::Char('g'), KeyModifiers::NONE)).unwrap();
        assert!(
            matches!(ui.modal, Some(Modal::ArmForm(_))),
            "g returns to the form"
        );
    }

    #[test]
    fn p_on_src_without_dst_opens_on_the_first_command_capable_host() {
        // Wave 807: sources may live on ANY command-capable host (Tab
        // cycles them) — an empty dst no longer refuses the picker, it
        // simply starts on the fleet's first command-capable peer (the
        // header names it). The submit's spine check still refuses an
        // empty contract with words.
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![super::direct_mode_tests::agent("local")];
        }
        let board = ui.board.blocking_read().clone();
        ui.modal = Some(arm_form(""));
        handle_key(&mut ui, &board, key(KeyCode::Char('p'), KeyModifiers::NONE)).unwrap();
        // The wire read is detached: the answer lands in the drain.
        ui.drain_until(&|ui| matches!(ui.modal, Some(Modal::SrcPicker(_))));
        let p = picker(&mut ui);
        assert_eq!(
            p.agent, "local",
            "the picker started on the roster's first command-capable host"
        );
        assert_eq!(p.tasks.len(), 2, "its task list landed");
    }

    #[test]
    fn p_in_other_fields_types_normally() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let board = ui.board.blocking_read().clone();
        let mut f = match arm_form("local") {
            Modal::ArmForm(f) => f,
            _ => unreachable!(),
        };
        f.field = 0; // name — `p` is a normal letter here
        ui.modal = Some(Modal::ArmForm(f));
        handle_key(&mut ui, &board, key(KeyCode::Char('p'), KeyModifiers::NONE)).unwrap();
        assert!(matches!(ui.modal, Some(Modal::ArmForm(_))));
        let Modal::ArmForm(f) = ui.modal.clone().unwrap() else {
            unreachable!()
        };
        assert_eq!(
            f.name.trim(),
            "p",
            "`p` in the name field must type, not pick"
        );
    }

    #[test]
    fn enter_toggles_and_g_merges_for_real() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let board = ui.board.blocking_read().clone();
        ui.modal = Some(arm_form("local"));
        // Open the picker, toggle two tasks (⏎ / ⏎ with j between).
        handle_key(&mut ui, &board, key(KeyCode::Char('p'), KeyModifiers::NONE)).unwrap();
        ui.drain_until(&|ui| matches!(ui.modal, Some(Modal::SrcPicker(_))));
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        handle_key(&mut ui, &board, key(KeyCode::Char('j'), KeyModifiers::NONE)).unwrap();
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        assert_eq!(picker(&mut ui).picked.len(), 2, "two tasks toggled on");
        // `g` merges them into the form's src buffer, back on the form.
        handle_key(&mut ui, &board, key(KeyCode::Char('g'), KeyModifiers::NONE)).unwrap();
        let Modal::ArmForm(f) = ui.modal.clone().unwrap() else {
            panic!("`g` must return to the form, got {:?}", ui.modal)
        };
        assert_eq!(
            f.src.to_string(),
            "local:t-1 local:t-2",
            "`g` merges the picks into the form's src buffer"
        );
        assert_eq!(
            crate::src_picker::parse_sources_text(&f.src.to_string()),
            vec![
                drover_core::SourceRef {
                    agent: "local".into(),
                    task: "t-1".into()
                },
                drover_core::SourceRef {
                    agent: "local".into(),
                    task: "t-2".into()
                },
            ],
            "the src buffer parses into the submitted Workflow.sources"
        );
    }

    #[test]
    fn toggling_the_same_task_twice_removes_it() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let board = ui.board.blocking_read().clone();
        ui.modal = Some(arm_form("local"));
        handle_key(&mut ui, &board, key(KeyCode::Char('p'), KeyModifiers::NONE)).unwrap();
        ui.drain_until(&|ui| matches!(ui.modal, Some(Modal::SrcPicker(_))));
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        assert!(
            picker(&mut ui).picked.is_empty(),
            "⏎ twice on the same task must un-toggle it"
        );
    }

    #[test]
    fn esc_on_src_picker_returns_to_the_arm_form() {
        // The guard for the invisible-modal class: Esc on the picker must put
        // the VISIBLE form back (typed fields intact), not drop to the board
        // and not leave a picker eating keys.
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let board = ui.board.blocking_read().clone();
        let mut f = match arm_form("") {
            Modal::ArmForm(f) => f,
            _ => unreachable!(),
        };
        f.field = 0;
        ui.modal = Some(Modal::ArmForm(f));
        for ch in ['h', 'e', 'l', 'l', 'o'] {
            handle_key(&mut ui, &board, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
        }
        // name → dst, type the host, then prompt → verify → verify-on →
        // max-iter → wake-in → join → src (7 more Tabs — verify-on,
        // max-iter, wake-in and join joined the form).
        handle_key(&mut ui, &board, key(KeyCode::Tab, KeyModifiers::NONE)).unwrap();
        for ch in ['l', 'o', 'c', 'a', 'l'] {
            handle_key(&mut ui, &board, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
        }
        for _ in 0..7 {
            handle_key(&mut ui, &board, key(KeyCode::Tab, KeyModifiers::NONE)).unwrap();
        }
        handle_key(&mut ui, &board, key(KeyCode::Char('p'), KeyModifiers::NONE)).unwrap();
        ui.drain_until(&|ui| matches!(ui.modal, Some(Modal::SrcPicker(_))));
        assert!(
            matches!(ui.modal, Some(Modal::SrcPicker(_))),
            "picker must be open before Esc"
        );
        handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
        let Modal::ArmForm(back) = ui.modal.clone().unwrap() else {
            panic!("Esc must return to the form, got {:?}", ui.modal)
        };
        assert_eq!(back.name.trim(), "hello", "typed name survives the picker");
        assert_eq!(back.dst.trim(), "local", "typed dst survives the picker");
        assert!(
            back.src.to_string().is_empty(),
            "Esc cancels, does not merge into the src buffer"
        );
        // And the keyboard belongs to the form again — typing goes to name.
        assert_eq!(back.field, 8, "returns to the src row you left");
        handle_key(&mut ui, &board, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
        let Modal::ArmForm(after) = ui.modal.clone().unwrap() else {
            unreachable!()
        };
        assert_eq!(after.name.trim(), "hello", "keys are not eaten after Esc");
        assert!(
            matches!(ui.modal, Some(Modal::ArmForm(_))),
            "no invisible picker survives Esc"
        );
    }

    #[test]
    fn typed_src_text_feeds_the_submitted_workflow_sources() {
        // P3 #10-dobor: the src row is free text now — type `agent:task`
        // pairs (the CLI's `--src a:t` form) and Enter arms with them.
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let board = ui.board.blocking_read().clone();
        let mut f = match arm_form("local") {
            Modal::ArmForm(f) => f,
            _ => unreachable!(),
        };
        f.field = 8; // the src row
        ui.modal = Some(Modal::ArmForm(f));
        for ch in "web-1:a1 web-2:a2".chars() {
            handle_key(&mut ui, &board, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
        }
        assert!(
            matches!(ui.modal, Some(Modal::ArmForm(_))),
            "typing stays in the form; src is typeable, not a dead row"
        );
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        let wfs = ui.store.list().unwrap();
        let wf = wfs
            .first()
            .unwrap_or_else(|| panic!("Enter must insert a workflow"));
        assert_eq!(
            wf.sources,
            vec![
                drover_core::SourceRef {
                    agent: "web-1".into(),
                    task: "a1".into()
                },
                drover_core::SourceRef {
                    agent: "web-2".into(),
                    task: "a2".into()
                },
            ],
            "typed --src text becomes the submitted Workflow.sources"
        );
        assert!(ui.modal.is_none(), "Enter submits the arm form");
    }

    /// CLI parity (`--wake-in`): a numeric wake-in lands in the stored
    /// `wake_at` (now + seconds); garbage stays in the form with an honest
    /// toast — the arm must not silently drop the timer.
    /// A HUGE wake-in saturates: the deadline is "effectively never" —
    /// the arm succeeds and the workflow does NOT fire instantly (the old
    /// arithmetic wrapped into a past time).
    #[test]
    fn huge_wake_in_saturates_instead_of_firing_instantly() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let board = ui.board.blocking_read().clone();
        let mut f = match arm_form("local") {
            Modal::ArmForm(f) => f,
            _ => unreachable!(),
        };
        f.field = 6; // the wake-in row
        f.wake_in = TextEditor::from(u64::MAX.to_string().as_str());
        ui.modal = Some(Modal::ArmForm(f));
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        let wfs = ui.store.list().unwrap();
        let wf = wfs.first().unwrap_or_else(|| panic!("armed"));
        let wake_at = wf.wake_at.expect("the deadline recorded");
        // The store saturates u64 deadlines at i64::MAX (year 292M) —
        // "effectively never", NOT a wrapped past time.
        assert_eq!(wake_at, i64::MAX as u64, "saturated, not wrapped");
        assert!(
            wake_at > drover_core::now_ms(),
            "a future deadline, not a past one"
        );
    }

    #[test]
    fn wake_in_becomes_wake_at_and_garbage_stays_in_the_form() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let board = ui.board.blocking_read().clone();
        let mut f = match arm_form("local") {
            Modal::ArmForm(f) => f,
            _ => unreachable!(),
        };
        f.field = 6; // the wake-in row
        ui.modal = Some(Modal::ArmForm(f));
        for ch in "120".chars() {
            handle_key(&mut ui, &board, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
        }
        let before = drover_core::now_ms();
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        let wfs = ui.store.list().unwrap();
        let wf = wfs
            .first()
            .unwrap_or_else(|| panic!("Enter must insert a workflow"));
        let wake_at = wf.wake_at.expect("the deadline recorded");
        assert!(
            wake_at >= before + 120_000 && wake_at <= before + 125_000,
            "wake_at = now + ~120s, got {wake_at} (before {before})"
        );
        // Garbage: the form stays open, the store untouched. (The row is
        // pre-filled directly — no field navigation to drift.)
        let mut f = match arm_form("local") {
            Modal::ArmForm(f) => f,
            _ => unreachable!(),
        };
        f.field = 6; // the wake-in row
        f.wake_in = TextEditor::from("soon");
        ui.modal = Some(Modal::ArmForm(f));
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        assert!(
            matches!(ui.modal, Some(Modal::ArmForm(_))),
            "garbage wake-in keeps the form open"
        );
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("wake in: seconds")),
            "says what the row wants: {:?}",
            ui.toasts
        );
        assert!(
            ui.store.list().unwrap().len() == 1,
            "the garbage arm was not inserted"
        );
    }

    /// CLI parity: the `verify on` row names the host the verify command
    /// runs on (empty = dst — the CLI's `--verify-on` default). Enter
    /// submits from any row; the stored contract must carry the host.
    /// Wave 47's live trap closed: the workflow detail answers its verbs —
    /// `y` approves the gate WITHOUT leaving the detail, `x` hands over to
    /// the cancel confirm (the detail closes). Esc/⏎ still go back.
    /// An accidental Enter in the message form must not queue garbage:
    /// an empty payload would hand the agent an empty prompt (a wasted
    /// run); an empty `to` would queue an undeliverable envelope. Both
    /// toast honestly and the form STAYS (nothing queued).
    #[test]
    fn arm_form_refuses_empty_name_dst_prompt() {
        // Wave 143's live find: the store carried a NAMELESS parked
        // workflow — the arm form submitted an empty contract. The spine
        // (name/dst/prompt) is now refused per-field, SendForm's voice.
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let board = ui.board.blocking_read().clone();
        ui.view = View::Workflows;
        let empty = || ArmFormData {
            field: 0,
            name: TextEditor::new("", true),
            dst: TextEditor::new("", true),
            prompt: TextEditor::new("", true),
            verify: TextEditor::new("", true),
            verify_on: TextEditor::new("", true),
            max_iter: TextEditor::new("", true),
            wake_in: TextEditor::new("", true),
            join_any: false,
            gate: false,
            src: TextEditor::new("", true),
        };
        // Empty everything: the name fires first — and the caret JUMPS to
        // the name row (wave 808), even from the gate row (the ctrl+n
        // story: ⏎ on the gate refused about the NAME, blind).
        ui.modal = Some(Modal::ArmForm({
            let mut f = empty();
            f.field = 9; // standing on the gate row
            f
        }));
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        assert!(
            ui.toasts.iter().any(|t| t.text.contains("name is empty")),
            "the empty name is called out: {:?}",
            ui.toasts
        );
        assert!(
            matches!(ui.modal, Some(Modal::ArmForm { .. })),
            "the form stays"
        );
        let Some(Modal::ArmForm(f)) = &ui.modal else {
            unreachable!()
        };
        assert_eq!(f.field, 0, "the caret jumped to the name row that refused");
        // Name + dst but no prompt: the prompt fires — and the caret lands
        // on the prompt row.
        ui.toasts.clear();
        let mut f = empty();
        f.name = TextEditor::from("w");
        f.dst = TextEditor::from("local");
        f.field = 9;
        ui.modal = Some(Modal::ArmForm(f));
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        assert!(
            ui.toasts.iter().any(|t| t.text.contains("prompt is empty")),
            "the empty prompt is called out: {:?}",
            ui.toasts
        );
        let Some(Modal::ArmForm(f)) = &ui.modal else {
            unreachable!()
        };
        assert_eq!(f.field, 2, "the caret jumped to the prompt row");
        // CLI parity refusals lead too: garbage max-iter lands on its row,
        // garbage wake-in on its own.
        ui.toasts.clear();
        let mut f = empty();
        f.name = TextEditor::from("w");
        f.dst = TextEditor::from("local");
        f.prompt = TextEditor::from("p");
        f.max_iter = TextEditor::from("zero");
        f.field = 9;
        ui.modal = Some(Modal::ArmForm(f));
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        assert!(
            ui.toasts.iter().any(|t| t.text.contains("max iter:")),
            "the garbage max-iter is called out: {:?}",
            ui.toasts
        );
        let Some(Modal::ArmForm(f)) = &ui.modal else {
            unreachable!()
        };
        assert_eq!(f.field, 5, "the caret jumped to the max-iter row");
        ui.toasts.clear();
        let mut f = empty();
        f.name = TextEditor::from("w");
        f.dst = TextEditor::from("local");
        f.prompt = TextEditor::from("p");
        f.wake_in = TextEditor::from("soon");
        f.field = 9;
        ui.modal = Some(Modal::ArmForm(f));
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        assert!(
            ui.toasts.iter().any(|t| t.text.contains("wake in:")),
            "the garbage wake-in is called out: {:?}",
            ui.toasts
        );
        let Some(Modal::ArmForm(f)) = &ui.modal else {
            unreachable!()
        };
        assert_eq!(f.field, 6, "the caret jumped to the wake-in row");
        // The full spine submits: the form closes, the store takes the row.
        ui.toasts.clear();
        ui.modal = Some(Modal::ArmForm({
            let mut f = empty();
            f.name = TextEditor::from("arm-refusal-proof");
            f.dst = TextEditor::from("local");
            f.prompt = TextEditor::from("p");
            f
        }));
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        assert!(ui.modal.is_none(), "a full contract submits");
        assert!(
            ui.store
                .list()
                .unwrap()
                .iter()
                .any(|w| w.name == "arm-refusal-proof"),
            "the workflow landed in the store"
        );
    }

    /// The roster-provable impossibility, refused AT THE DOOR (the live
    /// probe of the engine's forever-knock): a letter to a send-only
    /// host can never be delivered — the form says the roster's words,
    /// the caret leads back to `to`, NOTHING queues. A receiver queues
    /// normally.
    #[test]
    fn send_form_refuses_a_send_only_target_before_the_store() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let board = ui.board.blocking_read().clone();
        ui.view = View::Workflows;
        {
            let mut closed = super::direct_mode_tests::agent("drover");
            closed.accepts_commands = false;
            let mut b = ui.board.blocking_write();
            b.agents = vec![super::direct_mode_tests::agent("local"), closed];
        }
        ui.modal = Some(Modal::SendForm {
            field: 2,
            to: TextEditor::from("drover"),
            topic: TextEditor::from("probe"),
            payload: TextEditor::from("withdraw me"),
            inbox_return: None,
        });
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("send-only (it runs nothing)")),
            "the roster's words call it out: {:?}",
            ui.toasts
        );
        assert!(
            matches!(ui.modal, Some(Modal::SendForm { .. })),
            "the form stays"
        );
        let Some(Modal::SendForm { field, .. }) = &ui.modal else {
            unreachable!()
        };
        assert_eq!(*field, 0, "the caret leads back to the `to` row");
        assert!(
            ui.store.envelopes().unwrap().is_empty(),
            "nothing queues — the letter can never be delivered"
        );
        // A receiver queues normally (the refusal is target-specific).
        ui.modal = Some(Modal::SendForm {
            field: 2,
            to: TextEditor::from("local"),
            topic: TextEditor::from("probe"),
            payload: TextEditor::from("reach me"),
            inbox_return: None,
        });
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        assert!(
            !matches!(ui.modal, Some(Modal::SendForm { .. })),
            "the letter went through"
        );
        assert_eq!(ui.store.envelopes().unwrap().len(), 1);
    }

    #[test]
    fn send_form_refuses_empty_payload_and_empty_to() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let board = ui.board.blocking_read().clone();
        ui.view = View::Workflows;
        // Empty everything: the `to` fires first.
        ui.modal = Some(Modal::SendForm {
            field: 0,
            to: TextEditor::new("", true),
            topic: TextEditor::new("", true),
            payload: TextEditor::new("", true),
            inbox_return: None,
        });
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        assert!(
            ui.toasts.iter().any(|t| t.text.contains("to is empty")),
            "the empty `to` is called out: {:?}",
            ui.toasts
        );
        assert!(
            matches!(ui.modal, Some(Modal::SendForm { .. })),
            "the form stays"
        );
        // Wave 808: the refusal LEADS BY THE HAND — the caret lands on
        // the `to` row, not wherever the operator stood.
        let Some(Modal::SendForm { field, .. }) = &ui.modal else {
            unreachable!()
        };
        assert_eq!(*field, 0, "the caret jumped to the `to` row");
        assert!(ui.store.envelopes().unwrap().is_empty(), "nothing queued");
        // A `to` but an empty payload: the payload fires, still nothing.
        ui.modal = Some(Modal::SendForm {
            field: 2,
            to: TextEditor::from("local"),
            topic: TextEditor::new("", true),
            payload: TextEditor::new("", true),
            inbox_return: None,
        });
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("payload is empty")),
            "the empty payload is called out: {:?}",
            ui.toasts
        );
        assert!(
            matches!(ui.modal, Some(Modal::SendForm { .. })),
            "the form stays"
        );
        let Some(Modal::SendForm { field, .. }) = &ui.modal else {
            unreachable!()
        };
        assert_eq!(*field, 2, "the caret jumped to the payload row");
        assert!(ui.store.envelopes().unwrap().is_empty(), "nothing queued");
        // A real payload queues (the happy path is intact).
        ui.modal = Some(Modal::SendForm {
            field: 2,
            to: TextEditor::from("local"),
            topic: TextEditor::from("proof"),
            payload: TextEditor::from("reply INBOXPROOF"),
            inbox_return: None,
        });
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        assert!(
            ui.store.envelopes().unwrap().len() == 1,
            "the real message queued"
        );
    }

    #[test]
    fn the_workflow_detail_answers_y_and_x() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let wf = drover_core::workflow::Workflow {
            id: "w-detail".into(),
            name: "gated".into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: true,
            state: "needs_human:join met (1 source): approve to dispatch".into(),
            iterations: 0,
            fired_task: Some("t-9".into()),
            note: None,
            created_at: 0,
            state_changed_at: 0,
            wake_at: None,
            fired_task_status: None,
        };
        let _ = ui.store.insert(&wf); // approve transitions the STORED row
        {
            let mut b = ui.board.blocking_write();
            b.workflows = vec![wf.clone()];
        }
        let board = ui.board.blocking_read().clone();
        ui.view = View::Workflows;
        // ⏎ opens the detail of the selected row…
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        assert!(ui.detail.is_some(), "⏎ opens the detail");
        // …`y` approves it IN the detail (the old code swallowed the key).
        handle_key(&mut ui, &board, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
        let stored = ui
            .store
            .list()
            .unwrap()
            .into_iter()
            .next()
            .expect("the workflow recorded");
        assert_eq!(stored.state, "approved", "y approved from the detail");
        assert!(ui.toasts.iter().any(|t| t.text.contains("approved")));
        assert!(ui.detail.is_some(), "the detail stays open after y");
        // `x` opens the cancel confirm ON TOP of the detail (the 800 rule,
        // wave 860: the reading surface never closes itself — the old code
        // cleared `ui.detail` first and a declined `x` threw the reader on
        // the bare board).
        handle_key(&mut ui, &board, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
        assert!(
            ui.detail.is_some(),
            "x hands over to the confirm, detail up"
        );
        assert!(
            matches!(&ui.modal, Some(Modal::Confirm { question, .. }) if question.contains("gated")),
            "the cancel confirm carries the workflow name: {:?}",
            ui.modal
        );
        // `t` opens the fired task's transcript from the detail.
        ui.modal = None; // the x-phase's confirm is closed first
        ui.detail = Some(Detail::Workflow("w-detail".into()));
        handle_key(&mut ui, &board, key(KeyCode::Char('t'), KeyModifiers::NONE)).unwrap();
        assert!(
            matches!(&ui.modal, Some(Modal::TaskTranscript { .. })),
            "t opens the transcript from the detail: {:?}",
            ui.modal
        );
        ui.modal = None;
        // `R` on an ENDED detail re-arms (the form replaces the detail).
        {
            let mut b = ui.board.blocking_write();
            if let Some(w) = b.workflows.first_mut() {
                w.state = "ended:done".into();
            }
        }
        ui.detail = Some(Detail::Workflow("w-detail".into()));
        handle_key(
            &mut ui,
            &board,
            key(KeyCode::Char('R'), KeyModifiers::SHIFT),
        )
        .unwrap();
        assert!(
            matches!(ui.modal, Some(Modal::ArmForm(_))),
            "R re-arms from the detail: {:?}",
            ui.modal
        );
        assert!(
            ui.detail.is_some(),
            "the re-arm form rides on top; the contract survives (the 800 rule)"
        );
        // Esc/⏎ still go back.
        ui.modal = None;
        ui.detail = Some(Detail::Workflow("w-detail".into()));
        handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
        assert!(ui.detail.is_none(), "esc still backs out");
    }

    /// The board's last mile (wave 878): `n` walks the questions — from a
    /// parked cursor the walk lands on the first NEEDS YOU row, a second
    /// `n` moves to the next (wrap), and `y` approves EXACTLY the row the
    /// walk landed on (real store — the approve transitions the stored
    /// row). An empty walk speaks and leaves the cursor alone.
    #[test]
    fn n_walks_the_needs_you_rows_and_y_approves_the_landed_row() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let gated = |name: &str, ui: &mut Ui| {
            let w = drover_core::workflow::Workflow {
                id: format!("w-{name}"),
                name: name.into(),
                sources: Vec::new(),
                join: drover_core::workflow::Join::All,
                dst_agent: "local".into(),
                prompt: "p".into(),
                verify: None,
                max_iterations: 1,
                require_gate: true,
                state: "needs_human:no sources — the join is vacuously met".into(),
                iterations: 0,
                fired_task: None,
                note: None,
                created_at: 0,
                state_changed_at: 0,
                wake_at: None,
                fired_task_status: None,
            };
            let _ = ui.store.insert(&w); // the approve transitions the STORED row
            w
        };
        let (a, b) = (gated("one", &mut ui), gated("two", &mut ui));
        let ended = {
            let w = drover_core::workflow::Workflow {
                id: "w-old".into(),
                name: "old".into(),
                sources: Vec::new(),
                join: drover_core::workflow::Join::All,
                dst_agent: "local".into(),
                prompt: "p".into(),
                verify: None,
                max_iterations: 1,
                require_gate: false,
                state: "ended:done".into(),
                iterations: 1,
                fired_task: None,
                note: None,
                created_at: 0,
                state_changed_at: 0,
                wake_at: None,
                fired_task_status: None,
            };
            let _ = ui.store.insert(&w);
            w
        };
        {
            let mut board = ui.board.blocking_write();
            board.workflows = vec![ended.clone(), a, b];
        }
        ui.view = View::Workflows;
        let board = ui.board.blocking_read().clone();
        // The cursor parks on the ENDED row (board order puts NEEDS YOU
        // first, so the ended row sorts last) via the real movement verb.
        let rows = crate::workflows::wf_rows(&board, &ui);
        assert_eq!(rows[rows.len() - 1].1, "ended", "the ended row sorts last");
        ui.record_wf_sel(&board, rows.len() - 1);
        // `n`: the walk wraps to the first question.
        handle_key(&mut ui, &board, key(KeyCode::Char('n'), KeyModifiers::NONE)).unwrap();
        assert_eq!(
            rows[ui.wf_idx].0.name, "one",
            "the walk landed on the first question"
        );
        // A second `n`: the NEXT question (a self-land would trap the loop).
        handle_key(&mut ui, &board, key(KeyCode::Char('n'), KeyModifiers::NONE)).unwrap();
        assert_eq!(
            rows[ui.wf_idx].0.name, "two",
            "the walk moved to the second question"
        );
        // `y` approves EXACTLY the row the walk landed on.
        handle_key(&mut ui, &board, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
        let stored = ui
            .store
            .list()
            .unwrap()
            .into_iter()
            .find(|w| w.name == "two")
            .expect("the walked-to workflow recorded");
        assert_eq!(stored.state, "approved", "y approved the landed row");
        assert!(ui.toasts.iter().any(|t| t.text.contains("approved two")));
        // The honest empty (the 841 rule): "two" is ANSWERED (the snapshot
        // holds it as fired), "one" still waits — the walk first LEAVES the
        // running row for the remaining question (its legitimate job), then
        // with the cursor ON the only question it speaks instead of moving.
        {
            let mut board = ui.board.blocking_write();
            board.workflows[2].state = "fired".into(); // "two" runs now
        }
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, key(KeyCode::Char('n'), KeyModifiers::NONE)).unwrap();
        let rows = crate::workflows::wf_rows(&board, &ui);
        assert_eq!(
            rows[ui.wf_idx].0.name, "one",
            "the walk left the answered row for the remaining question"
        );
        let before = ui.wf_idx;
        handle_key(&mut ui, &board, key(KeyCode::Char('n'), KeyModifiers::NONE)).unwrap();
        assert_eq!(ui.wf_idx, before, "no move without another question");
        assert!(
            ui.toasts.iter().any(|t| t
                .text
                .contains("the only needs-you row is under your cursor")),
            "the walk names the row it could not leave"
        );
    }

    /// The board's reverse door (wave 881): `J` on a workflow row opens the
    /// F3 journal narrowed to THAT workflow's life — the filter is the row's
    /// NAME (the currency the lifecycle lines speak), the cursor rides the
    /// newest matching line, the footer's T hint asks the FILTERED first row
    /// (a fired row advertises the transcript, an ended one does not), and
    /// esc returns to the board with the cursor on the row that opened it.
    /// On the real handler with a real store.
    #[test]
    fn j_opens_the_journal_narrowed_to_the_rows_workflow_and_esc_returns() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let wf = |name: &str, state: &str, fired: Option<&str>, ui: &mut Ui| {
            let w = drover_core::workflow::Workflow {
                id: format!("w-{name}"),
                name: name.into(),
                sources: Vec::new(),
                join: drover_core::workflow::Join::All,
                dst_agent: "local".into(),
                prompt: "p".into(),
                verify: None,
                max_iterations: 1,
                require_gate: false,
                state: state.into(),
                iterations: 1,
                fired_task: fired.map(std::convert::Into::into),
                note: None,
                created_at: 0,
                state_changed_at: 0,
                wake_at: None,
                fired_task_status: None,
            };
            let _ = ui.store.insert(&w);
            w
        };
        let alpha = wf("alpha", "ended:done", None, &mut ui);
        let beta = wf(
            "beta",
            "fired",
            Some("2962c4a0-81c3-42ac-bdbf-7f3fcfcfe3e5"),
            &mut ui,
        );
        {
            let mut board = ui.board.blocking_write();
            board.workflows = vec![alpha.clone(), beta.clone()];
            board.journal = vec![
                drover_core::board::JournalLine {
                    t: 6,
                    agent: Some("local".into()),
                    line: "workflow alpha ended done".into(),
                },
                drover_core::board::JournalLine {
                    t: 5,
                    agent: Some("local".into()),
                    line: "workflow alpha fired · iter 1/1 → 6f771947 on local".into(),
                },
                drover_core::board::JournalLine {
                    t: 4,
                    agent: Some("local".into()),
                    line: "workflow beta fired · iter 1/1 → 2962c4a0 on local".into(),
                },
                drover_core::board::JournalLine {
                    t: 3,
                    agent: Some("relay".into()),
                    line: "connected · session 89e265f8".into(),
                },
            ];
        }
        ui.view = View::Workflows;
        let board = ui.board.blocking_read().clone();
        // The cursor parks on the ENDED row and J narrows to its life.
        let rows = crate::workflows::wf_rows(&board, &ui);
        let idx = rows
            .iter()
            .position(|(w, _)| w.name == "alpha")
            .expect("the ended row is on the board");
        ui.record_wf_sel(&board, idx);
        handle_key(&mut ui, &board, key(KeyCode::Char('J'), KeyModifiers::NONE)).unwrap();
        let Some(Modal::Journal {
            entries,
            query,
            cursor,
            can_read,
            ..
        }) = ui.modal.as_ref()
        else {
            panic!("J opened the journal, got {:?}", ui.modal.is_some());
        };
        assert_eq!(query.as_str(), "alpha", "the filter is the row's workflow");
        let vis = crate::journal::visible(entries, query.as_str());
        assert_eq!(vis.len(), 2, "only this workflow's lifecycle lines show");
        assert!(
            vis[0].line.contains("ended done"),
            "the newest line of the run sits under the cursor"
        );
        assert_eq!(*cursor, 0, "the cursor rides the newest matching line");
        assert!(!*can_read, "no task id8 in the lines — no T advertised");
        // esc returns to the board, the cursor kept the row that opened it.
        handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
        assert!(ui.modal.is_none(), "esc closed the journal");
        assert_eq!(ui.view, View::Workflows, "the board stayed under the modal");
        assert_eq!(ui.wf_idx, idx, "the cursor kept the row");
        // The FIRED row: the journal's first matching line carries the task's
        // id8 — the footer advertises the T transcript from the same door.
        let board = ui.board.blocking_read().clone();
        let rows = crate::workflows::wf_rows(&board, &ui);
        let idx = rows
            .iter()
            .position(|(w, _)| w.name == "beta")
            .expect("the fired row is on the board");
        ui.record_wf_sel(&board, idx);
        handle_key(&mut ui, &board, key(KeyCode::Char('J'), KeyModifiers::NONE)).unwrap();
        let Some(Modal::Journal { can_read, .. }) = ui.modal.as_ref() else {
            panic!("J opened the journal for the fired row");
        };
        assert!(*can_read, "the fired line's id8 advertises the transcript");
        // The honest empty (the 841 rule): no rows — no journal, words.
        let (mut empty, _cap2) = super::direct_mode_tests::ui_with_engine();
        let board = empty.board.blocking_read().clone();
        empty.view = View::Workflows;
        handle_key(
            &mut empty,
            &board,
            key(KeyCode::Char('J'), KeyModifiers::NONE),
        )
        .unwrap();
        assert!(empty.modal.is_none(), "no rows — no journal");
        assert!(
            empty.toasts.iter().any(|t| t.text.contains("no workflows")),
            "the empty board speaks"
        );
    }

    /// The door rides the READING PLACE too (wave 882): `J` in the
    /// full-screen contract opens the same narrowed journal, and esc
    /// returns to the CONTRACT (a reading surface never closes itself —
    /// the detail stays under the journal, the `t` transcript's own
    /// layering). On the real handler with a real store.
    #[test]
    fn j_from_the_full_screen_contract_opens_the_workflows_journal() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let alpha = {
            let w = drover_core::workflow::Workflow {
                id: "w-alpha".into(),
                name: "alpha".into(),
                sources: Vec::new(),
                join: drover_core::workflow::Join::All,
                dst_agent: "local".into(),
                prompt: "p".into(),
                verify: None,
                max_iterations: 1,
                require_gate: false,
                state: "ended:done".into(),
                iterations: 1,
                fired_task: None,
                note: None,
                created_at: 0,
                state_changed_at: 0,
                wake_at: None,
                fired_task_status: None,
            };
            let _ = ui.store.insert(&w);
            w
        };
        {
            let mut board = ui.board.blocking_write();
            board.workflows = vec![alpha.clone()];
            board.journal = vec![
                drover_core::board::JournalLine {
                    t: 6,
                    agent: Some("local".into()),
                    line: "workflow alpha ended done".into(),
                },
                drover_core::board::JournalLine {
                    t: 3,
                    agent: Some("relay".into()),
                    line: "connected · session 89e265f8".into(),
                },
            ];
        }
        ui.view = View::Workflows;
        ui.detail = Some(Detail::Workflow("w-alpha".into()));
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, key(KeyCode::Char('J'), KeyModifiers::NONE)).unwrap();
        let Some(Modal::Journal { entries, query, .. }) = ui.modal.as_ref() else {
            panic!("J from the contract opened the journal");
        };
        assert_eq!(
            query.as_str(),
            "alpha",
            "the filter is the contract's workflow"
        );
        let vis = crate::journal::visible(entries, query.as_str());
        assert_eq!(vis.len(), 1, "only this workflow's line shows");
        // esc peels the journal — the contract REMAINS (a reading surface
        // never closes itself; the `t` transcript layers the same way).
        handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
        assert!(ui.modal.is_none(), "esc closed the journal");
        assert!(
            matches!(ui.detail, Some(Detail::Workflow(ref i)) if i == "w-alpha"),
            "the contract stays under the journal"
        );
    }

    /// The inbox everywhere: `M` opens it from a HOSTS view (not just the
    /// board), `/` starts the filter, letters narrow it live, Enter keeps,
    /// Esc closes. On the real handler with two seeded envelopes.
    #[test]
    fn m_opens_the_inbox_from_hosts_and_typing_filters() {
        use drover_core::envelope::Envelope;
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let mk = |state: &str, to: &str, topic: &str, reply: Option<&str>, at: u64| Envelope {
            id: format!("e-{at}"),
            to_agent: to.into(),
            topic: topic.into(),
            payload: "the payload".into(),
            from: "drover-kkk".into(),
            state: state.into(),
            task_id: None,
            reply: reply.map(std::convert::Into::into),
            created_at: at,
            delivered_at: None,
            delivery_note: None,
        };
        {
            let mut b = ui.board.blocking_write();
            b.envelopes = vec![
                mk("replied", "local", "proof", Some("INBOXPROOF"), 100),
                mk("queued", "kkk", "handoff", None, 200),
            ];
        }
        let board = ui.board.blocking_read().clone();
        ui.view = View::Hosts;
        handle_key(&mut ui, &board, key(KeyCode::Char('M'), KeyModifiers::NONE)).unwrap();
        let Some(Modal::Inbox { mail, cursor, .. }) = &ui.modal else {
            panic!("M opens the inbox from hosts: {:?}", ui.modal);
        };
        assert_eq!(mail.len(), 2);
        assert_eq!(*cursor, 0);
        // PgDn pages by INBOX_PAGE: cursor 0 → 1 (the second envelope).
        handle_key(&mut ui, &board, key(KeyCode::PageDown, KeyModifiers::NONE)).unwrap();
        match &ui.modal {
            Some(Modal::Inbox { cursor, .. }) => assert_eq!(*cursor, 1, "the page moved"),
            other => panic!("expected the inbox, got {other:?}"),
        }
        // `/` starts the filter; letters narrow it to the reply match (the
        // cursor clamps into the shrunken result set).
        handle_key(&mut ui, &board, key(KeyCode::Char('/'), KeyModifiers::NONE)).unwrap();
        for ch in "inboxproof".chars() {
            handle_key(&mut ui, &board, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
        }
        match &ui.modal {
            Some(Modal::Inbox {
                query,
                typing,
                cursor,
                ..
            }) => {
                assert_eq!(query.as_str(), "inboxproof");
                assert!(typing, "letters feed the filter");
                assert_eq!(*cursor, 0);
            }
            other => panic!("expected the inbox, got {other:?}"),
        }
        // Enter keeps the filter (typing off); Esc closes the inbox.
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        match &ui.modal {
            Some(Modal::Inbox { typing, .. }) => assert!(!typing, "Enter keeps"),
            other => panic!("expected the inbox, got {other:?}"),
        }
        // ⏎ on a row: the full-screen detail of THAT envelope…
        let cursor_before = match &ui.modal {
            Some(Modal::Inbox { cursor, .. }) => *cursor,
            other => panic!("expected the inbox, got {other:?}"),
        };
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        match &ui.modal {
            Some(Modal::EnvelopeDetail { env, scroll, .. }) => {
                assert_eq!(env.to_agent, "local");
                assert_eq!(env.reply.as_deref(), Some("INBOXPROOF"));
                assert_eq!(*scroll, 0, "opens at the top");
            }
            other => panic!("⏎ opens the detail, got {other:?}"),
        }
        // Esc returns to the INBOX (the mail list preserved, cursor kept).
        handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
        match &ui.modal {
            Some(Modal::Inbox { mail, cursor, .. }) => {
                assert_eq!(mail.len(), 2, "the inbox is back");
                assert_eq!(*cursor, cursor_before, "the cursor is kept");
            }
            other => panic!("esc returns to the inbox, got {other:?}"),
        }
        // j/k scrolls inside the detail; esc closes the inbox.
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        handle_key(&mut ui, &board, key(KeyCode::Char('j'), KeyModifiers::NONE)).unwrap();
        match &ui.modal {
            Some(Modal::EnvelopeDetail { scroll, .. }) => assert_eq!(*scroll, 1, "scrolls"),
            other => panic!("expected the detail, got {other:?}"),
        }
        handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
        handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
        assert!(ui.modal.is_none(), "esc closes the inbox");
    }

    /// Wave 797 (the list's wave-639 rule reaches the detail): a reply that
    /// lands while the detail is open shows up on the next frame — and `y`
    /// in the detail yanks what exists NOW, not the open-time snapshot.
    #[test]
    fn the_open_envelope_detail_follows_the_board_and_y_yanks_fresh() {
        use drover_core::envelope::Envelope;
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let mk = |state: &str, reply: Option<&str>, at: u64| Envelope {
            id: format!("e-{at}"),
            to_agent: "local".into(),
            topic: "wave797".into(),
            payload: "the payload".into(),
            from: "drover-kkk".into(),
            state: state.into(),
            task_id: None,
            reply: reply.map(str::to_string),
            created_at: at,
            delivered_at: None,
            delivery_note: None,
        };
        {
            let mut b = ui.board.blocking_write();
            b.envelopes = vec![mk("delivered", None, 100)];
        }
        let board = ui.board.blocking_read().clone();
        ui.view = View::Hosts;
        handle_key(&mut ui, &board, key(KeyCode::Char('M'), KeyModifiers::NONE)).unwrap();
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        match &ui.modal {
            Some(Modal::EnvelopeDetail { env, .. }) => {
                assert_eq!(env.reply, None, "opened before the reply");
            }
            other => panic!("the detail is open, got {other:?}"),
        }
        // The reply lands while you read.
        {
            let mut b = ui.board.blocking_write();
            b.envelopes = vec![mk("replied", Some("THE WAVE797 REPLY"), 100)];
        }
        // One frame: the render pre-step refreshes the open detail from the
        // board (the snapshot is gone). The board clone must be FRESH —
        // render reads the envelopes from the board it is handed.
        let board = ui.board.blocking_read().clone();
        let backend = ratatui::backend::TestBackend::new(150, 44);
        let mut term = ratatui::Terminal::new(backend).unwrap();
        term.draw(|f| render(f, &board, &mut ui)).unwrap();
        let buf = term.backend().buffer();
        let frame: String = (0..44)
            .map(|y| (0..150).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            frame.contains("THE WAVE797 REPLY"),
            "the reply is in the open detail without esc+reopen:\n{frame}"
        );
        // `y` in the detail yanks the FRESH reply: 17 chars, not the
        // snapshot payload's 11 (the old code yanked what was there at
        // open — "the payload").
        handle_key(&mut ui, &board, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
        assert!(
            ui.toasts.iter().any(|t| t.text.contains("copied 17 chars")),
            "the yank took the FRESH reply, not the snapshot: {:?}",
            ui.toasts.iter().map(|t| t.text.clone()).collect::<Vec<_>>()
        );
    }

    /// The detail serves the reader: `y` yanks the reply from WHERE you
    /// read it (no esc detour to the list), and esc returns to the inbox
    /// AT THE ROW the reader came from — not the top (the wave-67 claim
    /// "cursor kept" was hardcoded 0; it is true for every row now).
    #[test]
    fn envelope_detail_yanks_and_esc_returns_to_the_row_you_came_from() {
        use drover_core::envelope::Envelope;
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let mk = |state: &str, to: &str, topic: &str, reply: Option<&str>, at: u64| Envelope {
            id: format!("e-{at}"),
            to_agent: to.into(),
            topic: topic.into(),
            payload: "the payload".into(),
            from: "drover-kkk".into(),
            state: state.into(),
            task_id: None,
            reply: reply.map(std::convert::Into::into),
            created_at: at,
            delivered_at: None,
            delivery_note: None,
        };
        {
            let mut b = ui.board.blocking_write();
            b.envelopes = vec![
                mk("replied", "local", "first", Some("REPLY ONE"), 100),
                mk("replied", "kkk", "second", Some("REPLY TWO"), 200),
            ];
        }
        let board = ui.board.blocking_read().clone();
        ui.view = View::Hosts;
        handle_key(&mut ui, &board, key(KeyCode::Char('M'), KeyModifiers::NONE)).unwrap();
        // Newest first: cursor 0 = e-200. Move to the OLDER row (j) and
        // open ITS detail.
        handle_key(&mut ui, &board, key(KeyCode::Char('j'), KeyModifiers::NONE)).unwrap();
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        match &ui.modal {
            Some(Modal::EnvelopeDetail { env, .. }) => {
                assert_eq!(env.id, "e-100", "the detail of the row under the cursor");
            }
            other => panic!("expected the detail, got {other:?}"),
        }
        // `y` yanks the reply from the detail (the toast is the receipt;
        // the OSC52 path is the list's, byte-proven in wave 35).
        handle_key(&mut ui, &board, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("copied") && t.text.contains("OSC52")),
            "y yanks from the detail: {:?}",
            ui.toasts
        );
        // Esc returns to the inbox AT ROW 1 — the place, not the top.
        handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
        match &ui.modal {
            Some(Modal::Inbox { cursor, .. }) => {
                assert_eq!(*cursor, 1, "esc keeps the reader's place");
            }
            other => panic!("expected the inbox, got {other:?}"),
        }
        // ⏎ again: the same envelope's detail (the row under the cursor).
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        match &ui.modal {
            Some(Modal::EnvelopeDetail {
                env, row, query, ..
            }) => {
                assert_eq!(env.id, "e-100");
                assert_eq!(*row, 1);
                assert!(query.is_empty(), "the filter rides along");
            }
            other => panic!("expected the detail, got {other:?}"),
        }
    }

    /// The letter reads whole (the wave-865 family contract): ←/→ slice
    /// the wide lines, esc keeps the reader's place, and a FRESH open
    /// starts at the head — both windows reset, a stale window from the
    /// last letter must not eat the next one's head (the 862 contract).
    /// Driven through the REAL handle_key.
    #[test]
    fn left_right_slice_the_letter_and_a_fresh_open_starts_at_the_head() {
        use drover_core::envelope::Envelope;
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let mk = |state: &str, to: &str, topic: &str, reply: Option<&str>, at: u64| Envelope {
            id: format!("e-{at}"),
            to_agent: to.into(),
            topic: topic.into(),
            payload: "the payload".into(),
            from: "drover-kkk".into(),
            state: state.into(),
            task_id: None,
            reply: reply.map(std::convert::Into::into),
            created_at: at,
            delivered_at: None,
            delivery_note: None,
        };
        {
            let mut b = ui.board.blocking_write();
            b.envelopes = vec![mk("replied", "local", "w865", Some("REPLY"), 100)];
        }
        let board = ui.board.blocking_read().clone();
        ui.view = View::Hosts;
        handle_key(&mut ui, &board, key(KeyCode::Char('M'), KeyModifiers::NONE)).unwrap();
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        assert!(
            matches!(ui.modal, Some(Modal::EnvelopeDetail { .. })),
            "the detail opens: {:?}",
            ui.modal
        );
        // → ×3 slice the letter (← saturation is the render's clamp, the
        // pure layer's own pin).
        for _ in 0..3 {
            handle_key(&mut ui, &board, key(KeyCode::Right, KeyModifiers::NONE)).unwrap();
        }
        match &ui.modal {
            Some(Modal::EnvelopeDetail { hx, .. }) => assert_eq!(*hx, 3, "→ slices"),
            other => panic!("expected the detail, got {other:?}"),
        }
        // Esc returns to the inbox; a FRESH open starts at the head —
        // the stale slice from the last letter must not eat the next
        // one's head (the 862 reset contract).
        handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
        assert!(
            matches!(ui.modal, Some(Modal::Inbox { .. })),
            "esc returns to the inbox: {:?}",
            ui.modal
        );
        handle_key(&mut ui, &board, key(KeyCode::Char('M'), KeyModifiers::NONE)).unwrap();
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        match &ui.modal {
            Some(Modal::EnvelopeDetail { scroll, hx, .. }) => {
                assert_eq!(*scroll, 0, "a fresh read starts at the head");
                assert_eq!(*hx, 0, "a fresh read is unsliced");
            }
            other => panic!("expected the detail, got {other:?}"),
        }
    }

    /// The form marks THE FOCUSED ROW on every row kind. Label styling
    /// alone lost the driver twice (wave 73: `wake in no timer …` looked
    /// identical focused and not — the typing went into the wrong field;
    /// and the gate row, where ctrl+n lands, had NO focus signal at all).
    /// One cursor language: `▏` rides the focused row, placeholder or not.
    #[test]
    fn the_form_marks_the_focused_row_even_when_empty() {
        let e = TextEditor::new("", true);
        let focused = form_line("wake", &e, true);
        assert!(
            focused.spans.iter().any(|s| s.content == "▏"),
            "the focused row shows the cursor"
        );
        let idle = form_line("wake", &e, false);
        assert!(
            !idle.spans.iter().any(|s| s.content == "▏"),
            "an idle row does not"
        );
        // The inline rows (verify-on/max-iter/wake-in/join/gate) and src
        // share the same helper — one language for the whole form.
        assert_eq!(cursor_mark(true).content, "▏");
        assert_eq!(cursor_mark(false).content, "");
    }

    /// An empty resume prompt must not silently no-op: the confirm modal
    /// eats Enter and the operator waits forever (the wave-68 class —
    /// honest toasts, the form stays). Live find of the dialogs dogfood.
    /// The picker's rows are distinguishable: the AGE rides between the
    /// provider and the title (the wave-78 live find — 85 untitled
    /// sessions rendered as 85 identical "(без названия)" rows, nothing
    /// to pick by). The live mark and the card's age format are one
    /// language.
    #[test]
    fn dialog_picker_rows_carry_the_age() {
        use drover_core::remote_agents_shared::SessionMeta;
        let now = drover_core::now_ms();
        let mk = |id: &str, updated: u64| SessionMeta {
            provider: "opencode".into(),
            id: id.into(),
            title: "(без названия)".into(),
            updated,
            cwd: Some("/tmp".into()),
            resumable: true,
        };
        let sessions = vec![mk("s-fresh", now - 60_000), mk("s-old", now - 3_600_000)];
        let active = vec!["s-fresh".to_string()];
        let rows = dialog_picker_rows(
            &sessions,
            &active,
            0,
            &crate::text_editor::TextEditor::new("", false),
            false,
            now,
            crate::dialogs::DIALOGS_VISIBLE,
            "kkk",
        );
        assert_eq!(rows.len(), 4, "header + filter + 2 sessions");
        let fresh = rows[2]
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect::<String>();
        let old = rows[3]
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect::<String>();
        assert!(fresh.contains(" ● "), "the live session is marked: {fresh}");
        assert!(fresh.contains("1m"), "the fresh age rides: {fresh}");
        assert!(old.contains("1h"), "the old age differs: {old}");
        // The peer's raw untitled marker rides the wire, but the DISPLAY
        // speaks the console's word (wave 918, display-edge
        // normalization): the fixture's "(без названия)" renders as
        // "untitled" — the row never shows the peer's Russian literal.
        assert!(fresh.contains("untitled"), "the title rides: {fresh}");
        assert!(
            !fresh.contains("(без названия)"),
            "the peer's marker is the display's, not ours: {fresh}"
        );
        assert!(!old.contains(" ● "), "a non-live row is unmarked: {old}");
        // The window: 20 sessions, cursor 10 → rows around the cursor.
        let many: Vec<SessionMeta> = (0..20).map(|i| mk(&format!("s-{i}"), now)).collect();
        let rows = dialog_picker_rows(
            &many,
            &[],
            10,
            &crate::text_editor::TextEditor::new("", false),
            false,
            now,
            crate::dialogs::DIALOGS_VISIBLE,
            "kkk",
        );
        assert_eq!(
            rows.len(),
            17,
            "header + filter + the 14-row window + the counter"
        );
        assert!(
            rows.last()
                .unwrap()
                .spans
                .iter()
                .any(|s| s.content.contains("… 17 of 20")),
            "the tail counter names the position"
        );
        // Wave 641 (live find, G exposed it): at the END of the list the
        // unclamped `start + height` overshot — "… 131 of 125". The tail
        // counts what the window actually covers.
        let rows = dialog_picker_rows(
            &many,
            &[],
            19,
            &crate::text_editor::TextEditor::new("", false),
            false,
            now,
            crate::dialogs::DIALOGS_VISIBLE,
            "kkk",
        );
        assert!(
            rows.last()
                .unwrap()
                .spans
                .iter()
                .any(|s| s.content.contains("… 20 of 20")),
            "the tail clamps at the end: {:?}",
            rows.last().unwrap()
        );
    }

    /// The empty set names its CAUSE (the 864 class — the src picker's
    /// `(no tasks match "")` sibling): an idle filter over a host whose
    /// scan found no dialogs says the HOST has none; a typed query that
    /// matches nothing keeps the match words.
    #[test]
    fn an_empty_dialog_set_on_an_idle_filter_blames_the_host_not_a_filter() {
        use drover_core::remote_agents_shared::SessionMeta;
        let now = drover_core::now_ms();
        let mk = |id: &str| SessionMeta {
            provider: "opencode".into(),
            id: id.into(),
            title: format!("session {id}"),
            updated: now,
            cwd: None,
            resumable: true,
        };
        let flat = |rows: &[ratatui::text::Line<'static>]| -> String {
            rows.iter()
                .map(|l| {
                    l.spans
                        .iter()
                        .map(|s| s.content.as_ref())
                        .collect::<String>()
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        // No sessions, no filter: the HOST is the cause.
        let rows = dialog_picker_rows(
            &[],
            &[],
            0,
            &crate::text_editor::TextEditor::new("", false),
            false,
            now,
            crate::dialogs::DIALOGS_VISIBLE,
            "kkk",
        );
        let s = flat(&rows);
        assert!(
            s.contains("(no dialogs on this host yet)"),
            "the host's own emptiness speaks: {s}"
        );
        assert!(
            !s.contains("no dialogs match"),
            "no filter — no match words: {s}"
        );
        // A typed miss keeps the match words.
        let rows = dialog_picker_rows(
            &[mk("s1")],
            &[],
            0,
            &crate::text_editor::TextEditor::new("zzz", false),
            false,
            now,
            crate::dialogs::DIALOGS_VISIBLE,
            "kkk",
        );
        let s = flat(&rows);
        assert!(
            s.contains("(no dialogs match \"zzz\")"),
            "a real filter miss speaks the match words: {s}"
        );
    }

    /// The help is longer than its modal: F1 opens it, j/End scroll the
    /// body (the transcript's windowing), esc still closes for real. The
    /// scroll clamps at the render (the tail is reachable, the head at 0).
    /// `x` is the STOP half of `s`: a queued envelope can be withdrawn
    /// (the delivery stops, the row shows ✗ NOW), a terminal row refuses
    /// honestly. On the real handler with the real store.
    #[test]
    fn inbox_x_withdraws_queued_and_refuses_terminal() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        // The rows live in the STORE (the withdraw's UPDATE target); the
        // board mirrors them for the view.
        let queued = ui
            .store
            .queue_envelope("ghost", "t", "p", "me")
            .expect("queued");
        let replied = ui
            .store
            .queue_envelope("ghost", "t2", "p2", "me")
            .expect("queued");
        // The reply is REAL (the store row carries it — the board only
        // mirrors; the 963 press reads the store's verdict). The border
        // (964): the seed walks the real arc — delivered first.
        ui.store
            .set_envelope_delivered(&replied.id, "task-answered")
            .unwrap();
        ui.store
            .set_envelope_replied(&replied.id, "an answer")
            .unwrap();
        {
            let mut b = ui.board.blocking_write();
            let mut replied_view = replied.clone();
            replied_view.state = "replied".into();
            replied_view.reply = Some("an answer".into());
            b.envelopes = vec![replied_view, queued.clone()];
        }
        let board = ui.board.blocking_read().clone();
        ui.view = View::Hosts;
        handle_key(&mut ui, &board, key(KeyCode::Char('M'), KeyModifiers::NONE)).unwrap();
        // Newest first: cursor 0 = the replied one — x refuses it (the
        // verdict stands: the answer rode home, a withdraw here would
        // erase the ✓ into a lying ✗).
        handle_key(&mut ui, &board, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("already answered — nothing to withdraw")),
            "an answered letter refuses honestly: {:?}",
            ui.toasts
        );
        let still = ui.store.envelopes().unwrap();
        assert!(
            still.iter().all(|e| e.state != "failed"),
            "nothing was withdrawn"
        );
        // j to the queued row: x withdraws it (the store + the snapshot row).
        handle_key(&mut ui, &board, key(KeyCode::Char('j'), KeyModifiers::NONE)).unwrap();
        handle_key(&mut ui, &board, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("withdrawn — the delivery stops")),
            "the queued row withdraws: {:?}",
            ui.toasts
        );
        let all = ui.store.envelopes().unwrap();
        let withdrawn = all.iter().find(|e| e.id == queued.id).expect("the row");
        assert_eq!(withdrawn.state, "failed");
        assert_eq!(
            withdrawn.reply.as_deref(),
            Some("withdrawn by operator"),
            "the WHY rides in the row"
        );
        // The snapshot row shows ✗ NOW (the modal's mail was patched).
        match &ui.modal {
            Some(Modal::Inbox { mail, .. }) => {
                let row = mail.iter().find(|m| m.id == queued.id).expect("the row");
                assert_eq!(row.state, "failed", "the ✗ shows immediately");
            }
            other => panic!("expected the inbox, got {other:?}"),
        }
        // The DELIVERED row is withdrawn harder: the flip happens in the
        // store and the toast names the cancelled task (the wire TaskCancel
        // mechanics are the wave-97-proven path, fired via cmd_bg here).
        let delivered = ui
            .store
            .queue_envelope("local", "t3", "p3", "me")
            .expect("queued");
        ui.store
            .set_envelope_delivered(&delivered.id, "task-running-9")
            .unwrap();
        {
            let mut b = ui.board.blocking_write();
            let mut view = delivered.clone();
            view.state = "delivered".into();
            view.task_id = Some("task-running-9".into());
            view.created_at = delivered.created_at + 5_000; // newest-first puts it at 0
            b.envelopes.insert(0, view);
        }
        // Re-open with a FRESH snapshot: the open modal's mail predates
        // the insert.
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
        handle_key(&mut ui, &board, key(KeyCode::Char('M'), KeyModifiers::NONE)).unwrap();
        // The cursor sits at 0 — the delivered row (newest) is under it.
        handle_key(&mut ui, &board, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
        // The cancel DETACHES (wave 745): the store flip was immediate, the
        // outcome words speak from the drain — wait for them.
        ui.drain_until_toast("withdrawn — task task-run");
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("withdrawn — task task-run")),
            "the delivered withdraw names the task: {:?}",
            ui.toasts
        );
        let all = ui.store.envelopes().unwrap();
        let gone = all.iter().find(|e| e.id == delivered.id).expect("the row");
        assert_eq!(
            gone.state, "failed",
            "the delivered row flipped — reply collection stops"
        );
        // BOTH withdraws are remembered as local truth (wave 743): the
        // board is a 5-s snapshot, so the per-frame refresh must keep the
        // ✗ on these rows until the board confirms — not clobber them
        // back onto the screen.
        assert!(
            ui.locally_failed_mail.contains(&queued.id)
                && ui.locally_failed_mail.contains(&delivered.id),
            "both flips are locally held: {:?}",
            ui.locally_failed_mail
        );
    }

    #[test]
    fn inbox_refresh_keeps_the_withdrawn_rows_failed_until_the_board_agrees() {
        // The 743 shape at the refresh layer: after `x`, the next frames
        // read a STALE board (5-s snapshot) — the row keeps the operator's
        // ✗, and the local id is spent once the board catches up.
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let env = ui.store.queue_envelope("local", "t743", "p", "me").unwrap();
        ui.store
            .set_envelope_delivered(&env.id, "task-743")
            .unwrap();
        ui.locally_failed_mail.push(env.id.clone());
        // The board is stale (still delivered).
        {
            let mut b = ui.board.blocking_write();
            let mut view = env.clone();
            view.state = "delivered".into();
            view.task_id = Some("task-743".into());
            b.envelopes = vec![view];
        }
        // The open modal's mail is the operator's view: the ✗ just patched.
        let mut mail = vec![{
            let mut v = env.clone();
            v.state = "failed".into();
            v.reply = Some("withdrawn — the task cancelled on the host".into());
            v
        }];
        let mut cursor = 0;
        let query = String::new();
        let board = ui.board.blocking_read().clone();
        crate::inbox::refresh(
            &mut mail,
            &mut cursor,
            &query,
            &board.envelopes,
            &mut ui.locally_failed_mail,
        );
        assert_eq!(mail[0].state, "failed", "the ✗ survives the stale board");
        // The reply text rides the BOARD copy, not the local flip — it
        // arrives when the board catches up (the ✗ mark and the toast are
        // the immediate truth).
        assert!(!ui.locally_failed_mail.is_empty(), "not confirmed yet");
        // The board catches up: the flip comes from the board now.
        {
            let mut b = ui.board.blocking_write();
            let mut view = env.clone();
            view.state = "failed".into();
            view.reply = Some("withdrawn — the task cancelled on the host".into());
            b.envelopes = vec![view];
        }
        let board = ui.board.blocking_read().clone();
        crate::inbox::refresh(
            &mut mail,
            &mut cursor,
            &query,
            &board.envelopes,
            &mut ui.locally_failed_mail,
        );
        assert_eq!(mail[0].state, "failed");
        assert!(ui.locally_failed_mail.is_empty(), "the id is spent");
    }

    #[test]
    fn the_help_scrolls_and_esc_still_closes() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, key(KeyCode::F(1), KeyModifiers::NONE)).unwrap();
        let Some(Modal::Info { scroll, body, .. }) = &ui.modal else {
            panic!("F1 opens the help: {:?}", ui.modal)
        };
        assert_eq!(*scroll, 0);
        let lines = body.lines().count();
        assert!(lines > 20, "the help is long enough to need scrolling");
        // The const-geometry unit: the renderer publishes the popup's
        // inner height each frame (wave 868) — seed the full INFO_VISIBLE
        // window the standard terminal gets.
        ui.modal_h = crate::help::INFO_VISIBLE as u16;
        handle_key(&mut ui, &board, key(KeyCode::Char('j'), KeyModifiers::NONE)).unwrap();
        match &ui.modal {
            Some(Modal::Info { scroll, .. }) => assert_eq!(*scroll, 1, "j scrolls"),
            other => panic!("expected the help, got {other:?}"),
        }
        handle_key(&mut ui, &board, key(KeyCode::End, KeyModifiers::NONE)).unwrap();
        match &ui.modal {
            Some(Modal::Info { scroll, body, .. }) => {
                let max = body.lines().count().saturating_sub(18);
                assert_eq!(*scroll, max, "End reaches the tail");
            }
            other => panic!("expected the help, got {other:?}"),
        }
        handle_key(&mut ui, &board, key(KeyCode::Char('g'), KeyModifiers::NONE)).unwrap();
        match &ui.modal {
            Some(Modal::Info { scroll, .. }) => assert_eq!(*scroll, 0, "g is the top"),
            other => panic!("expected the help, got {other:?}"),
        }
        handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
        assert!(ui.modal.is_none(), "Esc closes the scrolled help");
    }

    #[test]
    fn resume_form_refuses_an_empty_prompt_honestly() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let board = ui.board.blocking_read().clone();
        ui.modal = Some(Modal::ResumeForm {
            agent: "local".into(),
            provider: "opencode".into(),
            id: "ses-1".into(),
            title: "untitled".into(),
            prompt: TextEditor::new("", true),
        });
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        assert!(
            ui.toasts.iter().any(|t| t.text.contains("prompt is empty")),
            "the empty prompt is called out: {:?}",
            ui.toasts
        );
        assert!(
            matches!(ui.modal, Some(Modal::ResumeForm { .. })),
            "the form stays"
        );
        // A typed prompt submits (the form closes — the resume goes out).
        if let Some(Modal::ResumeForm { prompt, .. }) = ui.modal.as_mut() {
            *prompt = TextEditor::from("reply with RESUMEPROOF");
        }
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        assert!(ui.modal.is_none(), "a real prompt submits");
    }

    #[test]
    fn submit_carries_the_verify_host_into_the_contract() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let board = ui.board.blocking_read().clone();
        let mut f = match arm_form("local") {
            Modal::ArmForm(f) => f,
            _ => unreachable!(),
        };
        f.field = 3; // the verify row
        ui.modal = Some(Modal::ArmForm(f));
        for ch in "test -f /tmp/marker".chars() {
            handle_key(&mut ui, &board, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
        }
        handle_key(&mut ui, &board, key(KeyCode::Tab, KeyModifiers::NONE)).unwrap();
        for ch in "kkk".chars() {
            handle_key(&mut ui, &board, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
        }
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        let wfs = ui.store.list().unwrap();
        let wf = wfs
            .first()
            .unwrap_or_else(|| panic!("Enter must insert a workflow"));
        let verify = wf.verify.clone().expect("the verify step recorded");
        assert_eq!(verify.agent, "kkk", "the verify host came from the row");
        assert_eq!(verify.command, "test -f /tmp/marker");
        assert_eq!(wf.dst_agent, "local", "dst untouched by verify-on");
    }

    #[test]
    fn submit_with_malformed_src_toasts_a_warning_and_drops_only_the_bad_tokens() {
        // P3 #10-dobor guard: typing `web-1:a1 foo g3` and Entering must not
        // arm with a silently-truncated source list — the malformed tokens are
        // reported in a toast, only the well-formed ones reach the workflow.
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let board = ui.board.blocking_read().clone();
        let mut f = match arm_form("local") {
            Modal::ArmForm(f) => f,
            _ => unreachable!(),
        };
        f.field = 8; // the src row
        ui.modal = Some(Modal::ArmForm(f));
        for ch in "web-1:a1 stale-ref g3".chars() {
            handle_key(&mut ui, &board, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
        }
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        let wfs = ui.store.list().unwrap();
        let wf = wfs
            .first()
            .unwrap_or_else(|| panic!("Enter must insert a workflow"));
        assert_eq!(
            wf.sources,
            vec![drover_core::SourceRef {
                agent: "web-1".into(),
                task: "a1".into()
            }],
            "only well-formed agent:task sources reach the workflow"
        );
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("skipped malformed sources") && t.text.contains("g3")),
            "the dropped tokens are reported in a warning toast, not silently"
        );
        assert!(
            ui.toasts.iter().any(|t| t.text.contains("armed")),
            "the workflow still arms"
        );
        assert!(ui.modal.is_none(), "Enter submits, form closes");
    }
}

#[cfg(test)]
mod dialogs_picker_live_tests {
    //! Wave 802: the OPEN dialogs picker follows the board — the render
    //! pre-step refreshes it every frame from the scan cache, and the
    //! cursor rides its session id (a fresh dialog lands at index 0 on a
    //! newest-first list; a row cursor would move onto the stranger).
    //! Pinned through a REAL frame render, the 797/798 way.

    use super::*;
    use crate::ui::direct_mode_tests::ui_with_engine;
    use drover_core::remote_agents_shared::SessionMeta;

    fn ses(id: &str) -> SessionMeta {
        SessionMeta {
            provider: "opencode".into(),
            id: id.into(),
            title: format!("dialog {id}"),
            updated: 0,
            cwd: None,
            resumable: true,
        }
    }

    fn frame(ui: &mut Ui) -> String {
        let board = ui.board.blocking_read().clone();
        let backend = ratatui::backend::TestBackend::new(150, 44);
        let mut term = ratatui::Terminal::new(backend).unwrap();
        term.draw(|f| render(f, &board, ui)).unwrap();
        let buf = term.backend().buffer();
        (0..44)
            .map(|y| (0..150).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn the_open_picker_carries_a_new_scan_in_one_frame_and_the_cursor_rides() {
        let (mut ui, _cap) = ui_with_engine();
        // The scan the picker was opened on.
        ui.board.blocking_write().sessions.insert(
            "aid".into(),
            drover_core::board::HostSessions {
                list: vec![ses("old")],
                active: vec![],
            },
        );
        ui.modal = Some(Modal::DialogPicker {
            query: crate::text_editor::TextEditor::new("", false),
            typing: false,
            agent: "local".into(),
            agent_id: "aid".into(),
            sessions: vec![ses("old")],
            active: vec![],
            cursor: 0,
            win: 0,
        });
        // A workflow fired while you browse; the board's scan cache gains
        // the dialog (newest-first: index 0) and marks it live.
        ui.board.blocking_write().sessions.insert(
            "aid".into(),
            drover_core::board::HostSessions {
                list: vec![ses("new"), ses("old")],
                active: vec!["new".into()],
            },
        );
        // ONE frame, NO keys: the fresh dialog is IN the still-open picker…
        let f = frame(&mut ui);
        assert!(
            f.contains("dialog new"),
            "the fresh dialog lands in the open picker:\n{f}"
        );
        assert!(f.contains("●"), "the live mark rides the same scan:\n{f}");
        // …and the cursor RODE its session (the modal holds the re-aimed
        // index; ⏎ would resume `old`, not what row 0 became).
        match &ui.modal {
            Some(Modal::DialogPicker {
                sessions, cursor, ..
            }) => {
                assert_eq!(sessions[*cursor].id, "old", "the cursor rides its session");
                assert_eq!(sessions.len(), 2, "the refreshed list is held by the modal");
            }
            other => panic!("the picker stays open, got {other:?}"),
        }
    }

    /// The dst HOST picker follows the fleet in ONE frame, no keys
    /// (wave 810 — the 802 class's last member): a host joining under
    /// the open picker lands in it and the cursor rides its host's
    /// NAME past the join.
    #[test]
    fn the_host_picker_follows_the_board_in_one_frame_and_the_cursor_rides() {
        let (mut ui, _cap) = ui_with_engine();
        let agent = |id: &str, name: &str| drover_core::AgentInfo {
            id: id.into(),
            name: name.into(),
            mode: drover_core::remote_agents_shared::AgentMode::Bypass,
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "h".into(),
            tags: Vec::new(),
            platform: Default::default(),
            version: "0.3.1".into(),
            autonomous: false,
            accepts_commands: true,
            connected_at: 0,
            connections: None,
            session_id: None,
            update_available: None,
        };
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![agent("k1", "kkk"), agent("l1", "local")];
        }
        let form = crate::ui::ArmFormData {
            field: 1,
            name: TextEditor::new("", true),
            dst: TextEditor::new("", true),
            prompt: TextEditor::new("", true),
            verify: TextEditor::new("", true),
            verify_on: TextEditor::new("", true),
            max_iter: TextEditor::new("", true),
            wake_in: TextEditor::new("", true),
            join_any: false,
            gate: false,
            src: TextEditor::new("", true),
        };
        ui.modal = Some(Modal::HostPicker(crate::ui::HostPickerState {
            target: crate::ui::PickerTarget::Arm(form),
            hosts: vec!["kkk".into(), "local".into()],
            cursor: 1, // "local"
            query: TextEditor::new("", true),
            typing: false,
            win: 0,
        }));
        // "aaa" sorts ABOVE the cursor's host and joins while you browse.
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![agent("a1", "aaa"), agent("k1", "kkk"), agent("l1", "local")];
        }
        // ONE frame, NO keys: the joined host is IN the still-open
        // picker…
        let f = frame(&mut ui);
        assert!(f.contains(" aaa "), "the joined host lands:\n{f}");
        // …and the cursor RODE its host (the modal holds the re-aimed
        // index; ⏎ would pick `local`, not what row 1 became).
        match &ui.modal {
            Some(Modal::HostPicker(p)) => {
                assert_eq!(p.hosts[p.cursor], "local", "the cursor rides its host");
                assert_eq!(p.hosts.len(), 3, "the refreshed list is held by the modal");
            }
            other => panic!("the picker stays open, got {other:?}"),
        }
    }

    #[test]
    fn an_unknown_agent_never_empties_the_open_picker() {
        // The modal's agent_id is NOT in the board (pruned/left) — the
        // snapshot stays; the reading surface never empties itself.
        let (mut ui, _cap) = ui_with_engine();
        ui.modal = Some(Modal::DialogPicker {
            query: crate::text_editor::TextEditor::new("", false),
            typing: false,
            agent: "local".into(),
            agent_id: "gone".into(),
            sessions: vec![ses("old")],
            active: vec![],
            cursor: 0,
            win: 0,
        });
        let f = frame(&mut ui);
        assert!(
            f.contains("dialog old"),
            "the snapshot survives an unknown agent:\n{f}"
        );
    }
}

#[cfg(test)]
mod send_only_resolver_tests {
    //! The guard's address is the resolver's truth (the wave-909 rule,
    //! engine's `send_only_words` in the TUI edition): a UNIQUE send-only
    //! name (or an exact id) refuses before the wire; a name that answers
    //! to SEVERAL hosts proves nothing — one of the twins may run — so the
    //! verb rides and the wire speaks the ambiguity words. The old guard
    //! read the FIRST name-match: a send-only twin first in the roster
    //! refused verbs that the roster itself could not address.

    use crate::ui::direct_mode_tests::ui_with_engine;

    fn t_agent(id: &str, name: &str, accepts: bool) -> drover_core::AgentInfo {
        drover_core::AgentInfo {
            id: id.into(),
            name: name.into(),
            mode: drover_core::remote_agents_shared::AgentMode::Bypass,
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "h".into(),
            tags: Vec::new(),
            platform: Default::default(),
            version: "0.3.1".into(),
            autonomous: false,
            accepts_commands: accepts,
            connected_at: 0,
            connections: None,
            session_id: None,
            update_available: None,
        }
    }

    #[test]
    fn an_ambiguous_name_is_not_a_proven_send_only_the_wire_judges() {
        let (ui, _cap) = ui_with_engine();
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![
                t_agent("twin-a", "amb", false),
                t_agent("twin-b", "amb", true),
            ];
        }
        assert!(
            ui.send_only_check("amb").is_ok(),
            "an ambiguous name is not a refusal — the wire judges"
        );
        // A UNIQUE send-only name still refuses before the wire.
        {
            let mut b = ui.board.blocking_write();
            b.agents.push(t_agent("solo-id", "solo", false));
        }
        let err = ui.send_only_check("solo").unwrap_err().to_string();
        assert!(err.contains("send-only"), "{err}");
        // An exact id keeps its host's verdict through the resolver.
        assert!(
            ui.send_only_check("twin-a").is_err(),
            "the exact id answers its send-only host"
        );
        assert!(
            ui.send_only_check("twin-b").is_ok(),
            "the drivable twin rides"
        );
        // Unknown names ride — the relay names the miss.
        assert!(ui.send_only_check("ghost-host").is_ok());
    }
}

#[cfg(test)]
mod hosts_card_tests {
    //! Wave-7 find: the host card said "scanning… / indexing…" forever for a
    //! send-only peer (nothing ever scans it), so the hosts view looked broken
    //! whenever the cursor sat on drover itself. And a failed scan was
    //! indistinguishable from one still in flight.

    use super::*;

    pub(crate) fn agent(id: &str, name: &str, accepts: bool) -> drover_core::AgentInfo {
        drover_core::AgentInfo {
            id: id.into(),
            name: name.into(),
            mode: drover_core::remote_agents_shared::AgentMode::Bypass,
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "h".into(),
            tags: Vec::new(),
            platform: Default::default(),
            version: "0.3.1".into(),
            autonomous: false,
            accepts_commands: accepts,
            connected_at: 0,
            connections: None,
            session_id: None,
            update_available: None,
        }
    }

    fn text(lines: &[Line<'static>]) -> String {
        lines
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn send_only_host_says_so_instead_of_scanning_forever() {
        let b = Board::default();
        let a = agent("d1", "drover", false);
        let t = text(&crate::detail::agent_detail_lines(&a, &b));
        assert!(t.contains("send-only"), "must explain itself: {t}");
        assert!(
            !t.contains("scanning…") && !t.contains("indexing…"),
            "must not pretend a scan is coming: {t}"
        );
    }

    #[test]
    fn an_unscanned_host_still_says_scanning() {
        let b = Board::default();
        let a = agent("h1", "kkk", true);
        let t = text(&crate::detail::agent_detail_lines(&a, &b));
        assert!(t.contains("scanning…"), "a real host does scan: {t}");
    }

    #[test]
    fn a_failed_scan_is_an_error_not_an_endless_loader() {
        let mut b = Board::default();
        b.scan_err.insert("h1".into(), "no reply within 60s".into());
        let a = agent("h1", "kkk", true);
        let t = text(&crate::detail::agent_detail_lines(&a, &b));
        assert!(t.contains("scan failed"), "the error is shown: {t}");
        assert!(t.contains("no reply within 60s"), "and names it: {t}");
        assert!(t.contains("d re-scans"), "and says what to do: {t}");
    }

    /// Wave 785: on a PANE row the card names the pane — what the cursor
    /// sits on and what ⏎ opens (the CLI row's focus line, pane edition;
    /// the reseat contract's "the card names what the cursor is on").
    #[test]
    fn the_card_names_the_pane_row_the_cursor_sits_on() {
        let b = Board {
            agents: vec![agent("a1", "kkk", true)],
            ..Default::default()
        };
        let mut ui = super::key_close_tests::bare_ui();
        *ui.board.blocking_write() = b.clone();
        ui.view = View::Hosts;
        ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
            target: "ra:bash.0".into(),
            pane_id: "%1".into(),
            session: "ra".into(),
            window: "bash".into(),
            command: "bash".into(),
            dead: false,
        }];
        ui.expanded.insert("host:a1".into());
        ui.expanded.insert("cli:a1:shell".into());
        let rows = crate::ui::hosts_tree(&b, &ui);
        ui.tree_idx = rows
            .iter()
            .position(|r| r.kind == crate::ui::TreeKind::Pane)
            .expect("the pane row is in the tree");
        let (w, h) = (110u16, 20u16);
        let backend = ratatui::backend::TestBackend::new(w, h);
        let mut term = ratatui::Terminal::new(backend).unwrap();
        term.draw(|f| {
            crate::hosts::render_hosts(f, &b, &mut ui, ratatui::layout::Rect::new(0, 0, w, h))
        })
        .unwrap();
        let buf = term.backend().buffer();
        let s: String = (0..h)
            .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<String>();
        assert!(
            s.contains("focus ra:bash.0"),
            "the card names the aimed pane: {s}"
        );
        assert!(
            s.contains("⏎ opens this pane"),
            "the card says what the door opens: {s}"
        );
    }

    // --- the reading family, card edition (wave 867) ---------------------

    use crossterm::event::{KeyCode, KeyModifiers};
    use drover_core::models::{AgentKind, Detected};

    fn press(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    /// A busy host: a fistful of CLIs and a dozen dialogs — the card is
    /// 18 logical rows, taller than a low terminal's pane. The exact
    /// fixture math: 5 info + CLIs header + 2 CLIs + dialogs header +
    /// 8 shown dialogs + the more-line.
    pub(crate) fn busy_board() -> Board {
        let mut b = Board::default();
        b.agents.push(agent("a1", "kkk", true));
        b.detected.insert(
            "a1".into(),
            vec![
                Detected {
                    kind: AgentKind::Opencode,
                    home: "/home/kkk".into(),
                    config_root: String::new(),
                    data_root: String::new(),
                },
                Detected {
                    kind: AgentKind::Claude,
                    home: "/home/kkk".into(),
                    config_root: String::new(),
                    data_root: String::new(),
                },
            ],
        );
        let list: Vec<drover_core::remote_agents_shared::SessionMeta> = (0..12)
            .map(|i| drover_core::remote_agents_shared::SessionMeta {
                // The provider cell rides the row's FIRST 9 chars — unique
                // per dialog, so a row is recognisable even CROPPED at a
                // narrow card (the 24-col share at 60 wide).
                provider: format!("oc{i}"),
                id: format!("ses_{i}"),
                title: format!("dialog number {i}"),
                updated: 1_000,
                cwd: None,
                resumable: true,
            })
            .collect();
        b.sessions.insert(
            "a1".into(),
            drover_core::board::HostSessions {
                list,
                active: Vec::new(),
            },
        );
        b.updated_at = 2_000;
        b
    }

    pub(crate) fn draw(ui: &mut Ui, b: &Board, w: u16, h: u16) -> String {
        let backend = ratatui::backend::TestBackend::new(w, h);
        let mut term = ratatui::Terminal::new(backend).unwrap();
        term.draw(|f| crate::hosts::render_hosts(f, b, ui, ratatui::layout::Rect::new(0, 0, w, h)))
            .unwrap();
        let buf = term.backend().buffer();
        (0..h)
            .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// THE pin: on a low terminal the card's tail — the dialogs, the very
    /// thing the card exists to show — sat below the fold with NO window
    /// and NO scroll: a wrapping paragraph ballooned display rows and the
    /// tail was unreachable. G is the card's own tail verb (the render
    /// clamps `usize::MAX` to the honest tail); the place rides the title
    /// only where it acts.
    #[test]
    fn the_card_tail_is_in_frame_at_g_on_a_low_terminal() {
        let mut ui = super::key_close_tests::bare_ui();
        let b = busy_board();
        ui.view = View::Hosts;
        // At the head the tail is NOT in frame (110×16 → inner 14 < 18).
        let s = draw(&mut ui, &b, 110, 16);
        assert!(
            !s.contains("… +4 more"),
            "the tail starts below the fold: {s}"
        );
        handle_key(&mut ui, &b, press(KeyCode::Char('G'))).unwrap();
        let s = draw(&mut ui, &b, 110, 16);
        assert!(
            s.contains("… +4 more — ⏎ to pick one"),
            "G brings the dialogs tail IN FRAME: {s}"
        );
        assert!(
            s.contains("scroll 5/18"),
            "the overflow names its place: {s}"
        );
        assert!(
            !s.contains("↑↓ scroll"),
            "the card has no ↑↓ of its own — the tree's cursor owns them (the 948 word, the 866 sibling): {s}"
        );
        assert!(
            !s.contains("Bypass"),
            "the head rows scrolled out at the tail: {s}"
        );
        // `g` walks back to the head — the fresh card.
        handle_key(&mut ui, &b, press(KeyCode::Char('g'))).unwrap();
        let s = draw(&mut ui, &b, 110, 16);
        assert!(s.contains("Bypass"), "g is back at the head: {s}");
    }

    /// A fitting card keeps the quiet title: a scroll counter on a card
    /// that fits is a lie about needing to scroll (the 773 rule).
    #[test]
    fn a_fitting_card_keeps_the_title_quiet() {
        let mut ui = super::key_close_tests::bare_ui();
        let mut b = Board::default();
        b.agents.push(agent("a1", "kkk", true));
        b.updated_at = 2_000;
        ui.view = View::Hosts;
        let s = draw(&mut ui, &b, 110, 16);
        assert!(s.contains("host card —"), "the card is there: {s}");
        assert!(
            !s.contains("↑↓ scroll"),
            "no scroll place on a fitting card: {s}"
        );
        assert!(!s.contains('+'), "no crop fact on a fitting card: {s}");
    }

    /// The horizontal cut names the FACT `x24+` (the 866 screen word —
    /// the card has no ←/→ of its own, the tree's fold owns them): the
    /// word says "this row is cropped, more to the right", not "press
    /// something".
    #[test]
    fn a_cropped_row_names_the_fact_in_the_title() {
        let mut ui = super::key_close_tests::bare_ui();
        let mut b = Board::default();
        b.agents.push(agent("a1", "kkk", true));
        b.updated_at = 2_000;
        ui.view = View::Hosts;
        // 60 wide: the tree takes 34, the card's inner is 24 — the caps
        // row (36 chars) crops.
        let s = draw(&mut ui, &b, 60, 16);
        assert!(
            s.contains("x24+"),
            "the crop is named by the card's inner width: {s}"
        );
        assert!(
            !s.contains("↑↓ scroll"),
            "a fitting height keeps the vertical quiet: {s}"
        );
    }

    /// THE no-wrap pin: over a wide row the LOGICAL rows keep their own
    /// display rows — a wrapping paragraph ballooned them and pushed the
    /// dialogs out of a narrow pane entirely.
    #[test]
    fn wide_rows_crop_and_logical_rows_keep_their_own_display_rows() {
        let mut ui = super::key_close_tests::bare_ui();
        let b = busy_board();
        ui.view = View::Hosts;
        // 60×16, inner 24: every row wider than 24 crops instead of
        // wrapping — the whole 14-row window reaches the 5TH dialog row
        // (the old Wrap stopped mid-first-dialog: 13 display rows were
        // spent by the dialogs header alone).
        let s = draw(&mut ui, &b, 60, 16);
        assert!(s.contains("caps"), "the head is in frame: {s}");
        assert!(
            s.contains("oc4"),
            "the 5th dialog keeps its own display row over the wide ones: {s}"
        );
        assert!(
            !s.contains("oc5"),
            "the window is exact — the 6th stays below the fold: {s}"
        );
    }

    /// The 862 fresh-open contract, card edition: the window belongs to
    /// the HOST — a cursor move to another host starts its card at the
    /// head, not at the previous host's tail.
    #[test]
    fn moving_to_another_host_starts_its_card_at_the_head() {
        let mut ui = super::key_close_tests::bare_ui();
        let mut b = busy_board();
        b.agents.push(agent("a2", "loc", true));
        ui.view = View::Hosts;
        handle_key(&mut ui, &b, press(KeyCode::Char('G'))).unwrap();
        draw(&mut ui, &b, 110, 16); // the tail of a1's card is on screen
        handle_key(&mut ui, &b, press(KeyCode::Char('j'))).unwrap(); // the cursor → loc
        let s = draw(&mut ui, &b, 110, 16); // the render re-keys the window
        assert_eq!(ui.card_agent.as_deref(), Some("a2"), "the window re-keys");
        assert!(
            !s.contains("↑↓ scroll"),
            "loc's card fits — no place words from kkk's tail: {s}"
        );
        assert_eq!(ui.card_scroll, 0, "the fresh card starts at the head");
    }

    /// The wheel splits by what is under the pointer: over the card it
    /// scrolls the CARD's window, over the tree it steps the cursor (the
    /// mouse drives the visible).
    #[test]
    fn the_wheel_scrolls_the_card_over_the_card_and_steps_the_tree_elsewhere() {
        let mut ui = super::key_close_tests::bare_ui();
        let mut b = busy_board();
        b.agents.push(agent("a2", "loc", true));
        ui.view = View::Hosts;
        draw(&mut ui, &b, 110, 16); // the renderer records hit.card
        let ev = |col: u16, row: u16, down: bool| crossterm::event::MouseEvent {
            kind: if down {
                crossterm::event::MouseEventKind::ScrollDown
            } else {
                crossterm::event::MouseEventKind::ScrollUp
            },
            column: col,
            row,
            modifiers: crossterm::event::KeyModifiers::NONE,
        };
        // Over the card (col 40 ≥ card.x 34): the card scrolls, the tree
        // stands still.
        crate::mouse::handle_mouse(&mut ui, &b, ev(40, 8, true));
        assert_eq!(ui.card_scroll, 3, "wheel down scrolls the card");
        crate::mouse::handle_mouse(&mut ui, &b, ev(40, 8, false));
        assert_eq!(ui.card_scroll, 0, "wheel up scrolls it back");
        assert_eq!(ui.tree_idx, 0, "the tree cursor did not move");
        // Over the tree (col 5): the cursor steps, the card stands still.
        crate::mouse::handle_mouse(&mut ui, &b, ev(5, 8, true));
        assert_eq!(ui.tree_idx, 1, "the tree cursor stepped");
        assert_eq!(ui.card_scroll, 0, "the card did not scroll");
    }
}

#[cfg(test)]
mod tree_cursor_tests {
    //! The tree cursor's STEP and PAGE contracts (waves 779/803, pinned
    //! wave 936): one step serves j/k AND the wheel (the 779 router pin
    //! above), and it must clamp at both ends, re-key the aim to the row
    //! it landed on (the 784 reshape contract) and carry the focus with
    //! it (the 649 class — the card and the verbs follow the cursor,
    //! never the reverse). The page rides the RENDERER-published height
    //! (tree_h — the screen_h pattern) and re-seats exactly like a step;
    //! before the first paint (tree_h 0) the page is ONE row — not a
    //! const, not zero.

    use super::hosts_card_tests::{agent, busy_board, draw};
    use super::*;

    #[test]
    fn the_step_clamps_at_both_ends_and_rekeys_the_landed_row() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        let mut b = busy_board();
        b.agents.push(agent("a2", "loc", true));
        ui.view = View::Hosts;
        draw(&mut ui, &b, 110, 16);
        let rows = hosts_tree(&b, &ui);
        let n = rows.len();
        assert!(n >= 2, "two host rows to walk: {n}");
        for _ in 0..n {
            crate::hosts::step_tree_cursor(&mut ui, &b, true);
        }
        assert_eq!(ui.tree_idx, n - 1, "j clamps at the last row");
        assert_eq!(
            ui.tree_sel.as_deref(),
            Some(tree_key(&rows[n - 1], &b).as_str()),
            "the aim re-keyed to the landed row"
        );
        for _ in 0..n {
            crate::hosts::step_tree_cursor(&mut ui, &b, false);
        }
        assert_eq!(ui.tree_idx, 0, "k clamps at the first row");
        assert_eq!(
            ui.tree_sel.as_deref(),
            Some(tree_key(&rows[0], &b).as_str()),
            "and back at the top the aim is the first row's key"
        );
    }

    #[test]
    fn the_step_carries_the_focus_with_the_cursor() {
        // The 649 class: the cursor is the single source of truth. One
        // step onto the second host's row moves agent_idx with it — the
        // card, the verbs and the tree shape all follow ONE field. The
        // focus reads the UI'S OWN board (the live path keeps it synced
        // with the engine's), so the pin syncs it the same way.
        let mut ui = crate::ui::key_close_tests::bare_ui();
        let mut b = busy_board();
        b.agents.push(agent("a2", "loc", true));
        ui.view = View::Hosts;
        *ui.board.blocking_write() = b.clone();
        draw(&mut ui, &b, 110, 16);
        assert_eq!(ui.agent_idx, 0, "starts on the first host");
        crate::hosts::step_tree_cursor(&mut ui, &b, true);
        let idx = ui.agent_idx;
        assert_eq!(
            b.agents[idx].id, "a2",
            "the focus moved onto the row's host"
        );
    }

    #[test]
    fn the_page_rides_the_painted_height_and_reseats_like_a_step() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        let mut b = busy_board();
        b.agents.push(agent("a2", "loc", true));
        b.agents.push(agent("a3", "third", true));
        ui.view = View::Hosts;
        *ui.board.blocking_write() = b.clone();
        draw(&mut ui, &b, 110, 16);
        let n = hosts_tree(&b, &ui).len();
        assert!(n >= 3, "three host rows to page: {n}");
        // Before the first paint (tree_h 0): the page is ONE row.
        ui.tree_h = 0;
        crate::hosts::page_tree_cursor(&mut ui, &b, true);
        assert_eq!(ui.tree_idx, 1, "tree_h 0 pages by one, not by zero");
        // The painted height IS the page (the screen_h pattern): PgDn
        // rides tree_h, clamped at the last row.
        ui.tree_h = 2;
        crate::hosts::page_tree_cursor(&mut ui, &b, true);
        assert_eq!(ui.tree_idx, (1 + 2).min(n - 1), "PgDn rides tree_h");
        // PgUp rides the same page back: two rows up from the clamp.
        crate::hosts::page_tree_cursor(&mut ui, &b, false);
        assert_eq!(ui.tree_idx, 0, "PgUp rides the same page back");
        let rows = hosts_tree(&b, &ui);
        let sel = ui.tree_sel.clone();
        assert_eq!(
            sel.as_deref(),
            Some(tree_key(&rows[ui.tree_idx], &b).as_str()),
            "the page re-seats like a step: the aim is the landed row"
        );
    }
}

#[cfg(test)]
mod hosts_verb_tests {
    //! Live find (wave 649 sweep): the hosts view had TWO sources of truth
    //! about the host under the cursor — the card rendered `rows[tree_idx]`
    //! while `m`/`K`/`d` acted on `ui.agent_idx`. The tree's SHAPE follows
    //! the focus (pane children attach to the focused host only), so moving
    //! onto a send-only host left the cursor on its row while the focus —
    //! and therefore the verbs — stayed on the host the cursor had left:
    //! the card said `drover` and `m` opened `local`'s model picker,
    //! silently. The row is now the single source of truth, every verb
    //! refuses honestly on a send-only host, and a focus move re-seats the
    //! cursor (the historic "selection = row index" class, tree edition).

    use super::key_close_tests::bare_ui;
    use super::*;
    use drover_core::models::Detected;
    use drover_core::remote_agents_shared::PaneInfo;

    fn host(id: &str, name: &str, accepts: bool) -> drover_core::AgentInfo {
        drover_core::AgentInfo {
            id: id.into(),
            name: name.into(),
            mode: drover_core::remote_agents_shared::AgentMode::Bypass,
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "h".into(),
            tags: Vec::new(),
            platform: Default::default(),
            version: "0.3.1".into(),
            autonomous: false,
            accepts_commands: accepts,
            connected_at: 0,
            connections: None,
            session_id: None,
            update_available: None,
        }
    }

    fn press(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
    }

    fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, mods)
    }

    /// kkk (drivable, opencode detected) + the send-only drover peer. The
    /// ui.board gets the same roster: `focus_host` reads `ui.agents()`.
    fn setup() -> (Ui, Board) {
        let mut b = Board {
            agents: vec![host("a1", "kkk", true), host("d1", "drover", false)],
            ..Default::default()
        };
        b.detected.insert(
            "a1".into(),
            vec![Detected {
                kind: AgentKind::Opencode,
                home: "/home/kkk".into(),
                config_root: String::new(),
                data_root: String::new(),
            }],
        );
        let mut ui = bare_ui();
        *ui.board.blocking_write() = b.clone();
        ui.view = View::Hosts;
        (ui, b)
    }

    fn bash_pane() -> PaneInfo {
        PaneInfo {
            target: "ra:bash.0".into(),
            pane_id: "%1".into(),
            session: "ra".into(),
            window: "bash".into(),
            command: "bash".into(),
            dead: false,
        }
    }

    /// Wave 853 moved the VIEW verbs (S/?/esc) before the empty-tree guard;
    /// the ROW verbs stayed behind it and swallowed: on a drained roster
    /// (the relay went away, every peer left) `⏎ open · m model · K key ·
    /// d re-scan` are all silent — verbs the footer advertises. The 841
    /// rule, tree edition: the verbs speak the situation's words. Movement
    /// stays inert — an inert arrow is not a dead key (the 794 contract).
    #[test]
    fn the_tree_row_verbs_speak_on_an_empty_tree() {
        let mut ui = bare_ui();
        let b = Board::default();
        *ui.board.blocking_write() = b.clone();
        ui.view = View::Hosts;
        for (verb, code) in [
            ("⏎", KeyCode::Enter),
            ("m", KeyCode::Char('m')),
            ("K", KeyCode::Char('K')),
            ("d", KeyCode::Char('d')),
        ] {
            handle_key(&mut ui, &b, key(code, KeyModifiers::NONE)).unwrap();
            assert!(
                ui.toasts.iter().any(|t| t
                    .text
                    .contains("no hosts yet — the tree fills when peers join")),
                "{verb} on an empty tree speaks the situation's words: {:?}",
                ui.toasts
            );
            assert!(ui.modal.is_none(), "{verb} opens nothing on an empty tree");
        }
        // Movement stays inert: j speaks nothing (nothing to move through).
        let before = ui.toasts.len();
        handle_key(&mut ui, &b, key(KeyCode::Char('j'), KeyModifiers::NONE)).unwrap();
        assert_eq!(
            ui.toasts.len(),
            before,
            "movement on an empty tree stays silent"
        );
    }

    /// Wave 785: the ⏎ door on a pane row dives into the screen view with
    /// the aim RECORDED (point_agent, the wave-746 invariant) — a raw
    /// index write would be unrecorded, and the tick's roster re-aim
    /// would snap the focus back under the dove-into pane's screen (the
    /// alien-screen class, latent while pane rows only exist for the
    /// focused host). The pin also holds the door's own contract: the
    /// view lands on the pane, the pane is aimed, the aim agrees.
    #[test]
    fn the_pane_row_enter_door_records_the_aim_and_lands_on_the_pane() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let mut b = Board {
            agents: vec![host("a1", "kkk", true)],
            ..Default::default()
        };
        b.detected.insert(
            "a1".into(),
            vec![Detected {
                kind: AgentKind::Opencode,
                home: "/home/kkk".into(),
                config_root: String::new(),
                data_root: String::new(),
            }],
        );
        *ui.board.blocking_write() = b.clone();
        ui.record_sel(0);
        ui.panes = vec![bash_pane()];
        ui.expanded.insert("host:a1".into());
        ui.expanded.insert("cli:a1:shell".into());
        let rows = hosts_tree(&b, &ui);
        // The door's precondition, pinned: pane rows exist for the focused
        // host only — the raw write today could only ever be a no-op.
        assert!(
            rows.iter()
                .all(|r| r.kind != TreeKind::Pane || r.agent_idx == 0),
            "pane rows belong to the focused host"
        );
        let aim = rows
            .iter()
            .position(|r| r.kind == TreeKind::Pane)
            .expect("the pane row is in the tree");
        ui.tree_idx = aim;
        ui.tree_sel = Some(tree_key(&rows[aim], &b));
        ui.view = View::Hosts;

        handle_key(&mut ui, &b, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        assert_eq!(ui.view, View::Screen, "the door dives into the pane");
        assert_eq!(ui.agent_idx, 0, "the focus stays on the pane's host");
        assert_eq!(ui.sel_name, "kkk", "the aim is RECORDED (point_agent)");
        assert_eq!(
            ui.pane_sel.as_deref(),
            Some("ra:bash.0"),
            "the dove-into pane is aimed"
        );
        assert!(
            ui.screen.is_empty(),
            "the fresh screen lands from the worker"
        );
    }

    /// THE LIVE BUG: the card showed `drover` (the row under the cursor)
    /// while the focus was still on `kkk` (the host the cursor had left).
    /// `m`/`K`/`⏎`/`/` must refuse ON THE SEND-ONLY ROW — never reach for
    /// another host's CLIs, providers or index.
    #[test]
    fn every_verb_on_a_send_only_row_refuses_on_that_host() {
        let (mut ui, b) = setup();
        // The divergent state, as found live: cursor on the send-only row,
        // focus left behind on kkk (which HAS an editable CLI).
        ui.agent_idx = 0;
        ui.tree_idx = 1;
        let rows = hosts_tree(&b, &ui);
        assert_eq!(rows[1].agent_idx, 1, "cursor sits on the drover row");

        handle_key(&mut ui, &b, press('m')).unwrap();
        assert!(
            ui.modal.is_none(),
            "m must not open a model picker for another host: {:?}",
            ui.modal
        );
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("drover") && t.text.contains("send-only")),
            "m names the send-only host: {:?}",
            ui.toasts
        );

        handle_key(&mut ui, &b, press('K')).unwrap();
        assert!(
            ui.modal.is_none(),
            "K must not open a key form for another host: {:?}",
            ui.modal
        );
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("drover") && t.text.contains("send-only")),
            "K names the send-only host: {:?}",
            ui.toasts
        );

        ui.toasts.clear();
        handle_key(&mut ui, &b, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        assert!(
            ui.modal.is_none(),
            "⏎ must not open the dialogs picker: {:?}",
            ui.modal
        );
        assert!(
            ui.toasts.iter().any(|t| t.text.contains("send-only")),
            "⏎ refuses honestly: {:?}",
            ui.toasts
        );
        assert!(
            !ui.toasts.iter().any(|t| t.text.contains("indexing")),
            "a send-only peer never indexes — no forever-loader: {:?}",
            ui.toasts
        );

        handle_key(&mut ui, &b, press('/')).unwrap();
        assert!(
            !matches!(ui.modal, Some(Modal::SearchForm { .. })),
            "/ must not open the history search: {:?}",
            ui.modal
        );
        assert!(
            ui.toasts.iter().any(|t| t.text.contains("send-only")),
            "/ refuses honestly: {:?}",
            ui.toasts
        );
    }

    /// Wave 858 (reading find, the 855 board lesson, tree edition): `m`
    /// and its `K` twin DISAGREED on the same pane row. `K` edits the CLI
    /// the pane runs under; `m` fell through to the host's FIRST editable
    /// CLI — on a host with two editable CLIs, `m` on a claude pane row
    /// opened opencode's picker while pointing at claude. The row leads
    /// for both twins now: a row that carries a CLI edits THAT CLI; rows
    /// without one (the host row) keep the first-editable fallback.
    #[test]
    fn m_on_a_pane_row_edits_the_panes_own_cli_like_its_k_twin() {
        let (mut ui, mut b) = setup();
        // Two EDITABLE CLIs on one host — the shape that exposed the
        // fall-through (with one CLI the fallback and the row agreed).
        b.detected.insert(
            "a1".into(),
            vec![
                Detected {
                    kind: AgentKind::Opencode,
                    home: "/home/kkk".into(),
                    config_root: String::new(),
                    data_root: String::new(),
                },
                Detected {
                    kind: AgentKind::Claude,
                    home: "/home/kkk".into(),
                    config_root: String::new(),
                    data_root: String::new(),
                },
            ],
        );
        *ui.board.blocking_write() = b.clone();
        let mut oc = bash_pane();
        oc.target = "ra:oc.0".into();
        oc.window = "oc".into();
        oc.command = "opencode".into();
        let mut cl = bash_pane();
        cl.target = "ra:cl.0".into();
        cl.window = "cl".into();
        cl.command = "claude".into();
        ui.panes = vec![oc, cl];
        ui.expanded.insert("host:a1".into());
        ui.expanded.insert("cli:a1:opencode".into());
        ui.expanded.insert("cli:a1:claude".into());
        let rows = hosts_tree(&b, &ui);
        let claude_row = rows
            .iter()
            .position(|r| r.kind == TreeKind::Pane && r.cli == Some(AgentKind::Claude))
            .expect("the claude pane row is in the tree");

        // `m` on the claude pane row: the ROW's CLI, not the first editable.
        ui.tree_idx = claude_row;
        ui.tree_sel = Some(tree_key(&rows[claude_row], &b));
        handle_key(&mut ui, &b, press('m')).unwrap();
        match ui.modal.take() {
            Some(Modal::ModelPicker(st)) => {
                assert_eq!(
                    st.kind,
                    AgentKind::Claude,
                    "m edits the CLI the pane runs under"
                );
                assert_eq!(st.agent, "a1", "the picker speaks the row's host (by id)");
            }
            other => panic!("m on a claude pane row opens claude's picker, got {other:?}"),
        }

        // The twin agrees on the same row: `K` edits claude's key slot
        // (a non-opencode kind answers providers locally — no wire wait).
        handle_key(&mut ui, &b, press('K')).unwrap();
        match ui.modal.take() {
            Some(Modal::KeyForm { agent, kind, .. }) => {
                assert_eq!(kind, AgentKind::Claude, "K leads with the row's CLI");
                assert_eq!(agent, "kkk");
            }
            other => panic!("K on a claude pane row opens claude's key form, got {other:?}"),
        }

        // The opencode pane row leads the same way — the row decides, not
        // the detection order.
        let oc_row = rows
            .iter()
            .position(|r| r.kind == TreeKind::Pane && r.cli == Some(AgentKind::Opencode))
            .expect("the opencode pane row is in the tree");
        ui.tree_idx = oc_row;
        ui.tree_sel = Some(tree_key(&rows[oc_row], &b));
        handle_key(&mut ui, &b, press('m')).unwrap();
        match ui.modal.take() {
            Some(Modal::ModelPicker(st)) => {
                assert_eq!(
                    st.kind,
                    AgentKind::Opencode,
                    "the opencode row stays itself"
                );
            }
            other => panic!("m on an opencode pane row opens opencode's picker, got {other:?}"),
        }

        // The host row has no CLI of its own — the first-editable fallback
        // stays (the wave-848 live contract, opencode first in the roster).
        ui.tree_idx = 0;
        ui.tree_sel = Some(tree_key(&rows[0], &b));
        handle_key(&mut ui, &b, press('m')).unwrap();
        match ui.modal.take() {
            Some(Modal::ModelPicker(st)) => {
                assert_eq!(
                    st.kind,
                    AgentKind::Opencode,
                    "a CLI-less row keeps the first-editable fallback"
                );
            }
            other => panic!("m on the host row falls back to the first editable, got {other:?}"),
        }
    }

    /// Wave 859: the shell subtree refuses HONESTLY, on every row of it.
    /// The 851 design note said "m/K would refuse there" — but only the
    /// shell CLI row did (851 live): `m` on a shell PANE row and `K` on
    /// any shell row silently fell back to the first editable CLI,
    /// opening another CLI's editor while pointing at bash (the
    /// aim-off-the-row lie, the 649/855 class). The row leads, or it
    /// refuses — a bash row has no model and no key slot. Host rows keep
    /// the first-editable fallback (THE HOST is the aim there, wave 848).
    #[test]
    fn m_and_k_refuse_on_every_shell_row_instead_of_aiming_off_the_row() {
        let (mut ui, b) = setup();
        *ui.board.blocking_write() = b.clone();
        ui.panes = vec![bash_pane()];
        ui.expanded.insert("host:a1".into());
        ui.expanded.insert("cli:a1:shell".into());
        let rows = hosts_tree(&b, &ui);
        let shell_cli = rows
            .iter()
            .position(|r| r.kind == TreeKind::Cli && r.label == "shell")
            .expect("the shell CLI row is in the tree");
        let shell_pane = rows
            .iter()
            .position(|r| r.kind == TreeKind::Pane && r.cli.is_none())
            .expect("the bash pane row is in the tree");

        // m on the shell CLI row: the 851 live contract, now pinned.
        ui.tree_idx = shell_cli;
        ui.tree_sel = Some(tree_key(&rows[shell_cli], &b));
        handle_key(&mut ui, &b, press('m')).unwrap();
        assert!(
            ui.modal.is_none(),
            "m must not open a picker from a shell row: {:?}",
            ui.modal
        );
        assert!(
            ui.toasts.iter().any(|t| t.text.contains("no model")),
            "m refuses in words on the shell CLI row: {:?}",
            ui.toasts
        );

        // m on a shell PANE row: the same words, the same refusal (was:
        // opencode's picker opened from bash).
        ui.toasts.clear();
        ui.tree_idx = shell_pane;
        ui.tree_sel = Some(tree_key(&rows[shell_pane], &b));
        handle_key(&mut ui, &b, press('m')).unwrap();
        assert!(
            ui.modal.is_none(),
            "m must not open a picker from a bash pane row: {:?}",
            ui.modal
        );
        assert!(
            ui.toasts.iter().any(|t| t.text.contains("no model")),
            "m refuses in words on the bash pane row: {:?}",
            ui.toasts
        );

        // K on the shell CLI row: no key slot there either (was: the
        // first editable CLI's key form opened from bash).
        ui.toasts.clear();
        ui.tree_idx = shell_cli;
        ui.tree_sel = Some(tree_key(&rows[shell_cli], &b));
        handle_key(&mut ui, &b, press('K')).unwrap();
        assert!(
            ui.modal.is_none(),
            "K must not open a key form from a shell row: {:?}",
            ui.modal
        );
        assert!(
            ui.toasts.iter().any(|t| t.text.contains("no key")),
            "K refuses in words on the shell CLI row: {:?}",
            ui.toasts
        );

        // K on the shell pane row: the same words (was: the key form).
        ui.toasts.clear();
        ui.tree_idx = shell_pane;
        ui.tree_sel = Some(tree_key(&rows[shell_pane], &b));
        handle_key(&mut ui, &b, press('K')).unwrap();
        assert!(
            ui.modal.is_none(),
            "K must not open a key form from a bash pane row: {:?}",
            ui.modal
        );
        assert!(
            ui.toasts.iter().any(|t| t.text.contains("no key")),
            "K refuses in words on the bash pane row: {:?}",
            ui.toasts
        );

        // The host row still falls back to the first editable — THE HOST
        // is the aim there (the 848 live contract, unchanged).
        ui.tree_idx = 0;
        ui.tree_sel = Some(tree_key(&rows[0], &b));
        handle_key(&mut ui, &b, press('m')).unwrap();
        match ui.modal.take() {
            Some(Modal::ModelPicker(st)) => {
                assert_eq!(
                    st.kind,
                    AgentKind::Opencode,
                    "the host row keeps the first-editable fallback"
                );
            }
            other => panic!("m on the host row still falls back, got {other:?}"),
        }
    }

    /// The root: a focus move RESHAPES the tree (pane children attach to the
    /// focused host only), so after stepping onto a send-only host the row
    /// under tree_idx is a different host. The cursor re-seats on the host
    /// it now rests on — card, cursor and verbs agree again.
    #[test]
    fn stepping_onto_a_send_only_host_reseats_the_cursor_on_it() {
        let (mut ui, b) = setup();
        // Focused on kkk WITH a bash pane: its subtree carries opencode AND
        // a shell row — the shape that mutates when the focus moves.
        ui.agent_idx = 0;
        ui.panes = vec![bash_pane()];
        ui.expanded.insert("host:a1".into());
        ui.tree_idx = 0;

        handle_key(&mut ui, &b, press('j')).unwrap();
        assert_eq!(ui.tree_idx, 1, "j reaches the opencode CLI row");
        assert_eq!(ui.agent_idx, 0, "still on kkk — no focus change");

        handle_key(&mut ui, &b, press('j')).unwrap();
        assert_eq!(ui.tree_idx, 2, "j reaches the shell row");
        assert_eq!(ui.agent_idx, 0, "still on kkk");

        // Onto the send-only host: the focus moves, kkk's shell row
        // disappears (its panes followed the focus), and the cursor must
        // land on the row the card now shows.
        handle_key(&mut ui, &b, press('j')).unwrap();
        assert_eq!(ui.agent_idx, 1, "the focus is on drover now");
        let rows = hosts_tree(&b, &ui);
        assert_eq!(
            ui.tree_idx,
            rows.iter()
                .position(|r| r.agent_idx == ui.agent_idx)
                .expect("the cursor rests on the focused host"),
            "cursor, focus and card agree on drover"
        );
        assert!(
            rows.get(ui.tree_idx).is_some(),
            "tree_idx is a real row (no out-of-bounds cursor)"
        );

        // And the verb on that row refuses on DROVER, not on kkk.
        handle_key(&mut ui, &b, press('m')).unwrap();
        assert!(ui.modal.is_none(), "no picker rides in: {:?}", ui.modal);
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("drover") && t.text.contains("send-only")),
            "m refuses on the host the card shows: {:?}",
            ui.toasts
        );
    }

    /// Guard for the refactor: a CLI row keeps acting on ITS OWN host even
    /// when the focus sits elsewhere — the row you point at is the thing
    /// you mean (the pre-existing contract, now with a pin).
    #[test]
    fn m_on_a_cli_row_edits_that_rows_host_even_with_a_stale_focus() {
        let (mut ui, b) = setup();
        ui.expanded.insert("host:a1".into());
        // The stale focus on the send-only peer; the cursor on kkk's CLI.
        ui.agent_idx = 1;
        ui.tree_idx = 1;
        handle_key(&mut ui, &b, press('m')).unwrap();
        match ui.modal {
            Some(Modal::ModelPicker(p)) => {
                assert_eq!(p.agent, "a1", "the CLI row's host, not the focus");
            }
            other => panic!("m on a CLI row opens that CLI's picker: {other:?}"),
        }
    }

    /// Wave-7 honesty reaches the FRAME: the card's title must not
    /// advertise the verbs a send-only host refuses — the frame tells the
    /// truth before any key is pressed.
    #[test]
    fn the_send_only_card_title_advertises_no_verbs() {
        let (mut ui, b) = setup();
        ui.agent_idx = 1;
        ui.tree_idx = 1; // the drover row — the card the operator sees
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 44)).unwrap();
        let area = ratatui::layout::Rect::new(0, 0, 150, 44);
        term.draw(|f| crate::hosts::render_hosts(f, &b, &mut ui, area))
            .unwrap();
        let buf = term.backend().buffer();
        let s: String = (0..44)
            .map(|y| (0..150).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            s.contains("send-only: it runs nothing"),
            "the title says what the host is: {s}"
        );
        assert!(
            !s.contains("m model"),
            "no verb ad on a card whose verbs all refuse: {s}"
        );

        // The drivable host keeps its verb list.
        ui.agent_idx = 0;
        ui.tree_idx = 0;
        term.draw(|f| crate::hosts::render_hosts(f, &b, &mut ui, area))
            .unwrap();
        let buf = term.backend().buffer();
        let s: String = (0..44)
            .map(|y| (0..150).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            s.contains("m model"),
            "a drivable host advertises its verbs: {s}"
        );
    }
}

#[cfg(test)]
mod paste_tests {
    //! Wave 728: a paste is ONE delivery. With bracketed paste enabled the
    //! chunk arrives as a single `Event::Paste` and lands whole where TYPING
    //! lands — never as a burst of keys (a pasted newline used to fire the
    //! compose line or submit a form halfway through; a pasted Tab/digit
    //! switched views). Guards: the routing (compose / board filter /
    //! direct / form fields / copy search) and the invariants (a paste
    //! never closes a modal, refuses over the cap whole, says honestly
    //! where it landed nowhere).

    use super::*;
    use crate::paste::paste_text;
    use crate::ui::direct_mode_tests::ui_with_engine;

    fn arm_form(field: usize) -> Modal {
        Modal::ArmForm(ArmFormData {
            field,
            name: TextEditor::new("w", true),
            dst: TextEditor::new("local", true),
            prompt: TextEditor::new("", true),
            verify: TextEditor::new("", true),
            verify_on: TextEditor::new("", true),
            max_iter: TextEditor::new("", true),
            wake_in: TextEditor::new("", true),
            join_any: false,
            src: TextEditor::new("", true),
            gate: false,
        })
    }

    #[test]
    fn paste_into_compose_lands_whole_on_one_line_and_never_fires() {
        let (mut ui, cap) = ui_with_engine();
        paste_text(&mut ui, "echo one\ntwo\tthree\n2").unwrap();
        assert_eq!(
            ui.input.as_str(),
            "echo one two three 2",
            "folded to ONE line, whole"
        );
        assert!(ui.modal.is_none());
        assert!(
            matches!(cap.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)),
            "a paste never presses Enter on the compose line"
        );
    }

    #[test]
    fn pasted_digits_and_tabs_carry_no_key_semantics_in_compose() {
        let (mut ui, _cap) = ui_with_engine();
        paste_text(&mut ui, "12\t3").unwrap();
        assert_eq!(ui.view, View::Screen, "a paste is text, not the view arm");
        assert_eq!(ui.input.as_str(), "12 3");
    }

    #[test]
    fn paste_into_the_board_filter_lands_in_the_query() {
        let (mut ui, _cap) = ui_with_engine();
        ui.view = View::Workflows;
        ui.wf_filter.typing = true;
        paste_text(&mut ui, "w72\n6").unwrap();
        assert_eq!(ui.wf_filter.text(), "w72 6");
        assert!(ui.wf_filter.typing, "the filter stays open");
        assert_eq!(ui.view, View::Workflows, "no view jump mid-filter");
    }

    #[test]
    fn paste_outside_typing_says_nowhere_and_never_jumps_views() {
        let (mut ui, _cap) = ui_with_engine();
        ui.view = View::Workflows;
        paste_text(&mut ui, "1").unwrap();
        assert_eq!(
            ui.view,
            View::Workflows,
            "a pasted `1` must not arm the view switch"
        );
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("nowhere to paste")),
            "honest feedback: {:?}",
            ui.toasts
        );
        ui.view = View::Hosts;
        paste_text(&mut ui, "d").unwrap();
        assert_eq!(ui.view, View::Hosts);
    }

    #[test]
    fn direct_paste_is_one_atomic_pane_send() {
        let (mut ui, cap) = ui_with_engine();
        ui.direct = true;
        paste_text(&mut ui, "echo one\ntwo").unwrap();
        let (text, enter, keys) = cap.recv().unwrap();
        assert_eq!(
            text, "echo one\ntwo",
            "the chunk rides whole, newlines intact"
        );
        assert!(!enter, "a paste never presses Enter");
        assert!(keys.is_none());
        assert!(
            matches!(cap.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)),
            "ONE send, not a burst"
        );
    }

    #[test]
    fn direct_paste_rides_after_the_typed_burst() {
        let (mut ui, cap) = ui_with_engine();
        ui.direct = true;
        ui.direct_buf = "typed ".into();
        paste_text(&mut ui, "pasted").unwrap();
        assert_eq!(cap.recv().unwrap().0, "typed ", "the burst flushes first");
        assert_eq!(cap.recv().unwrap().0, "pasted");
    }

    /// Wave 745: order IS semantics, off-thread too. The typed burst must
    /// land before the key that flushed it — one FIFO worker guarantees
    /// delivery order equals press order even though neither send waited
    /// for the other.
    #[test]
    fn the_typed_burst_lands_before_the_key_that_flushes_it() {
        let press = |code: KeyCode| {
            let mut k = KeyEvent::new(code, KeyModifiers::NONE);
            k.kind = KeyEventKind::Press;
            k
        };
        let (mut ui, cap) = ui_with_engine();
        let board = ui.board.blocking_read().clone();
        ui.direct = true;
        handle_key(&mut ui, &board, press(KeyCode::Char('l'))).unwrap();
        handle_key(&mut ui, &board, press(KeyCode::Char('s'))).unwrap();
        handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
        let (text, enter, keys) = cap.recv().unwrap();
        assert_eq!(text, "ls", "the burst lands whole");
        assert!(!enter);
        let (_, _, keys2) = cap.recv().unwrap();
        assert_eq!(
            keys2.as_deref(),
            Some("Enter"),
            "the flushing key rides AFTER the text it flushes"
        );
        assert!(keys.is_none());
    }

    #[test]
    fn paste_in_the_arm_form_lands_in_the_focused_editor_only() {
        let (mut ui, _cap) = ui_with_engine();
        ui.modal = Some(arm_form(2));
        paste_text(&mut ui, "deploy\nnow").unwrap();
        let Modal::ArmForm(f) = ui.modal.as_ref().unwrap() else {
            panic!("the form survives the paste");
        };
        assert_eq!(f.prompt.as_str(), "deploy now");
        assert_eq!(
            f.name.as_str(),
            "w",
            "only the focused field took the paste"
        );
        assert_eq!(f.dst.as_str(), "local");
    }

    #[test]
    fn paste_on_a_toggle_row_of_the_arm_form_is_honest() {
        let (mut ui, _cap) = ui_with_engine();
        ui.modal = Some(arm_form(9)); // the gate row is a checkbox, no editor
        paste_text(&mut ui, "x").unwrap();
        let Modal::ArmForm(f) = ui.modal.as_ref().unwrap() else {
            panic!("the form survives the paste");
        };
        assert_eq!(f.prompt.as_str(), "", "a toggle row takes no text");
        assert!(ui
            .toasts
            .iter()
            .any(|t| t.text.contains("nowhere to paste")));
    }

    #[test]
    fn paste_into_the_send_form_lands_in_its_focused_field() {
        let (mut ui, _cap) = ui_with_engine();
        ui.modal = Some(Modal::SendForm {
            field: 2,
            to: TextEditor::from("local"),
            topic: TextEditor::new("t", true),
            payload: TextEditor::new("", true),
            inbox_return: None,
        });
        paste_text(&mut ui, "line one\nline two").unwrap();
        let Modal::SendForm { payload, topic, .. } = ui.modal.as_ref().unwrap() else {
            panic!("the form survives the paste");
        };
        // The payload is a LETTER: the paste rides verbatim (the spine
        // carries multi-line payload; the wave-730 find was this fold).
        assert_eq!(payload.as_str(), "line one\nline two");
        assert_eq!(topic.as_str(), "t", "only the focused field took the paste");
    }

    #[test]
    fn paste_into_the_send_form_still_folds_the_one_line_fields() {
        // to/topic ride single-line surfaces (the delivery header, the
        // inbox rows — the spine refuses a multi-line to): their fold is
        // the contract, only the payload's verbatim is new.
        let (mut ui, _cap) = ui_with_engine();
        ui.modal = Some(Modal::SendForm {
            field: 0,
            to: TextEditor::from("local"),
            topic: TextEditor::new("t", true),
            payload: TextEditor::new("", true),
            inbox_return: None,
        });
        paste_text(&mut ui, "vm\nextra").unwrap();
        let Modal::SendForm { to, payload, .. } = ui.modal.as_ref().unwrap() else {
            panic!("the form survives the paste");
        };
        assert_eq!(to.as_str(), "localvm extra", "the paste folds to ONE line");
        assert!(!to.as_str().contains('\n'));
        assert_eq!(
            payload.as_str(),
            "",
            "only the focused field took the paste"
        );
    }

    #[test]
    fn ctrl_j_breaks_a_line_inside_the_payload_only() {
        let (mut ui, _cap) = ui_with_engine();
        ui.modal = Some(Modal::SendForm {
            field: 2,
            to: TextEditor::from("local"),
            topic: TextEditor::new("t", true),
            payload: TextEditor::from("one"),
            inbox_return: None,
        });
        let b = ui.board.blocking_read().clone();
        handle_key(
            &mut ui,
            &b,
            KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL),
        )
        .unwrap();
        let Modal::SendForm { payload, .. } = ui.modal.as_ref().unwrap() else {
            panic!("the form survives the break");
        };
        assert_eq!(payload.as_str(), "one\n", "ctrl+j = a letter's newline");
        // The `to` field is one-line: ctrl+j is not a break there (the
        // editor drops it; the form rides intact).
        ui.modal = Some(Modal::SendForm {
            field: 0,
            to: TextEditor::from("local"),
            topic: TextEditor::new("t", true),
            payload: TextEditor::new("", true),
            inbox_return: None,
        });
        handle_key(
            &mut ui,
            &b,
            KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL),
        )
        .unwrap();
        let Modal::SendForm { to, .. } = ui.modal.as_ref().unwrap() else {
            panic!("the form survives");
        };
        assert_eq!(to.as_str(), "local", "no newline in the one-line field");
    }

    #[test]
    fn the_submitted_letter_rides_the_store_verbatim() {
        // The whole path: the form's Enter queues the envelope — the
        // multi-line payload must reach the store exactly as written
        // (delivery embeds it in the prompt; a fold here would be a
        // silent meaning change).
        let (mut ui, _cap) = ui_with_engine();
        let mut payload = TextEditor::new("", false);
        payload.insert_verbatim("line one\nline two\nline three");
        ui.modal = Some(Modal::SendForm {
            field: 2,
            to: TextEditor::from("local"),
            topic: TextEditor::new("review", true),
            payload,
            inbox_return: None,
        });
        let b = ui.board.blocking_read().clone();
        handle_key(
            &mut ui,
            &b,
            KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        )
        .unwrap();
        assert!(ui.modal.is_none(), "a valid submit closes the form");
        let envs = ui.store.envelopes().unwrap();
        let env = envs.iter().find(|e| e.payload.contains('\n')).unwrap();
        assert_eq!(env.payload, "line one\nline two\nline three");
        assert_eq!(env.to_agent, "local");
        assert_eq!(env.topic, "review");
    }

    #[test]
    fn paste_never_closes_a_modal_without_a_text_field() {
        let (mut ui, _cap) = ui_with_engine();
        ui.modal = Some(Modal::Confirm {
            question: "kill pane?".into(),
            then_do: Box::new(Action::CancelWorkflow {
                id: "x".into(),
                name: "x".into(),
            }),
            restore: None,
        });
        paste_text(&mut ui, "y").unwrap();
        assert!(
            matches!(ui.modal, Some(Modal::Confirm { .. })),
            "a paste may never close (let alone recreate) a modal"
        );
        assert!(ui
            .toasts
            .iter()
            .any(|t| t.text.contains("nowhere to paste")));
    }

    /// Waves 805/806: the three pickers' type-to-filter queries are real
    /// editors — a paste lands AT THE CARET while typing, the cursor is
    /// reseated onto the shown set (a pasted filter may hide the row the
    /// cursor named), the surface never closes.
    #[test]
    fn paste_lands_at_the_caret_of_the_picker_filters() {
        let (mut ui, _cap) = ui_with_engine();
        use drover_core::remote_agents_shared::SessionMeta;
        // The dialogs picker, typing.
        let mk = |id: &str, title: &str| SessionMeta {
            provider: "opencode".into(),
            id: id.into(),
            title: title.into(),
            updated: 0,
            cwd: None,
            resumable: true,
        };
        ui.modal = Some(Modal::DialogPicker {
            query: TextEditor::new("", true),
            typing: true,
            agent: "local".into(),
            agent_id: "aid".into(),
            sessions: vec![mk("s1", "alpha dialog"), mk("s2", "beta dialog")],
            active: vec![],
            cursor: 0,
            win: 0,
        });
        paste_text(&mut ui, "al\npha").unwrap();
        match &ui.modal {
            Some(Modal::DialogPicker { query, typing, .. }) => {
                assert_eq!(query.as_str(), "al pha", "one line at the caret");
                assert!(typing, "the picker stays open mid-filter");
            }
            other => panic!("the dialogs picker stays, got {other:?}"),
        }
        // The model picker, typing.
        ui.modal = Some(Modal::ModelPicker(crate::model_picker::ModelPickerState {
            query: TextEditor::new("", true),
            typing: true,
            win: 0,
            agent: "local".into(),
            kind: AgentKind::Opencode,
            models: vec!["opencode/alpha".into(), "opencode/beta".into()],
            current: None,
            cursor: 0,
            job: None,
        }));
        paste_text(&mut ui, "beta").unwrap();
        match &ui.modal {
            Some(Modal::ModelPicker(p)) => {
                assert_eq!(p.query.as_str(), "beta");
                assert!(p.typing, "the model picker stays open mid-filter");
            }
            other => panic!("the model picker stays, got {other:?}"),
        }
        // The src picker, typing — the pasted filter hides the row the
        // cursor named, so the cursor reseats onto the shown set.
        let mut form = match arm_form(0) {
            Modal::ArmForm(f) => f,
            _ => unreachable!(),
        };
        form.src = TextEditor::new("", true);
        ui.modal = Some(Modal::SrcPicker(SrcPickerState {
            form,
            agent: "local".into(),
            hosts: vec!["local".into()],
            host_idx: 0,
            tasks: vec![
                drover_core::remote_agents_shared::AutonomousTask {
                    id: "t1".into(),
                    initiator: None,
                    prompt: "first task".into(),
                    status: drover_core::remote_agents_shared::TaskStatus::Running,
                    result: None,
                    error: None,
                    created_at: 1,
                    started_at: None,
                    finished_at: None,
                    exit_code: None,
                },
                drover_core::remote_agents_shared::AutonomousTask {
                    id: "t2".into(),
                    initiator: None,
                    prompt: "second task".into(),
                    status: drover_core::remote_agents_shared::TaskStatus::Queued,
                    result: None,
                    error: None,
                    created_at: 1,
                    started_at: None,
                    finished_at: None,
                    exit_code: None,
                },
            ],
            picked: vec![],
            cursor: 0, // names "first task" — the paste hides it
            query: TextEditor::new("", true),
            typing: true,
            win: 0,
        }));
        paste_text(&mut ui, "second").unwrap();
        match &ui.modal {
            Some(Modal::SrcPicker(p)) => {
                assert_eq!(p.query.as_str(), "second");
                assert!(p.typing, "the src picker stays open mid-filter");
                assert_eq!(
                    p.cursor, 1,
                    "the cursor reseated onto the shown row, not hidden row 0"
                );
            }
            other => panic!("the src picker stays, got {other:?}"),
        }
        // The dst host picker (wave 809, the family's newest member),
        // typing — the pasted filter hides the row the cursor named.
        ui.modal = Some(Modal::HostPicker(crate::ui::HostPickerState {
            target: crate::ui::PickerTarget::Arm(crate::ui::ArmFormData {
                field: 1,
                name: TextEditor::new("", true),
                dst: TextEditor::new("", true),
                prompt: TextEditor::new("", true),
                verify: TextEditor::new("", true),
                verify_on: TextEditor::new("", true),
                max_iter: TextEditor::new("", true),
                wake_in: TextEditor::new("", true),
                join_any: false,
                gate: false,
                src: TextEditor::new("", true),
            }),
            hosts: vec!["kkk".into(), "local".into()],
            cursor: 0, // names "kkk" — the paste hides it
            query: TextEditor::new("", true),
            typing: true,
            win: 0,
        }));
        paste_text(&mut ui, "local").unwrap();
        match &ui.modal {
            Some(Modal::HostPicker(p)) => {
                assert_eq!(p.query.as_str(), "local", "one line at the caret");
                assert!(p.typing, "the host picker stays open mid-filter");
                assert_eq!(
                    p.cursor, 1,
                    "the cursor reseated onto the shown host, not hidden row 0"
                );
            }
            other => panic!("the host picker stays, got {other:?}"),
        }
    }

    /// A paste on an IDLE picker filter (not typing) goes nowhere — the
    /// surface and its query stay untouched, and the paste says so.
    #[test]
    fn paste_on_an_idle_picker_filter_says_nowhere() {
        let (mut ui, _cap) = ui_with_engine();
        use drover_core::remote_agents_shared::SessionMeta;
        ui.modal = Some(Modal::DialogPicker {
            query: TextEditor::new("", true),
            typing: false,
            agent: "local".into(),
            agent_id: "aid".into(),
            sessions: vec![SessionMeta {
                provider: "opencode".into(),
                id: "s1".into(),
                title: "alpha".into(),
                updated: 0,
                cwd: None,
                resumable: true,
            }],
            active: vec![],
            cursor: 0,
            win: 0,
        });
        paste_text(&mut ui, "junk").unwrap();
        let Some(Modal::DialogPicker { query, .. }) = &ui.modal else {
            panic!("the picker stays, got {:?}", ui.modal)
        };
        assert_eq!(query.as_str(), "", "an idle filter takes no paste");
        assert!(ui
            .toasts
            .iter()
            .any(|t| t.text.contains("nowhere to paste")));
        // Same contract for the src picker.
        ui.toasts.clear();
        let mut form = match arm_form(0) {
            Modal::ArmForm(f) => f,
            _ => unreachable!(),
        };
        form.src = TextEditor::new("", true);
        ui.modal = Some(Modal::SrcPicker(SrcPickerState {
            form,
            agent: "local".into(),
            hosts: vec!["local".into()],
            host_idx: 0,
            tasks: vec![],
            picked: vec![],
            cursor: 0,
            query: TextEditor::new("", true),
            typing: false,
            win: 0,
        }));
        paste_text(&mut ui, "junk").unwrap();
        let Some(Modal::SrcPicker(p)) = &ui.modal else {
            panic!("the picker stays, got {:?}", ui.modal)
        };
        assert_eq!(p.query.as_str(), "");
        assert!(ui
            .toasts
            .iter()
            .any(|t| t.text.contains("nowhere to paste")));
        // Same contract for the dst host picker (wave 809).
        ui.toasts.clear();
        ui.modal = Some(Modal::HostPicker(crate::ui::HostPickerState {
            target: crate::ui::PickerTarget::Arm(crate::ui::ArmFormData {
                field: 1,
                name: TextEditor::new("", true),
                dst: TextEditor::new("", true),
                prompt: TextEditor::new("", true),
                verify: TextEditor::new("", true),
                verify_on: TextEditor::new("", true),
                max_iter: TextEditor::new("", true),
                wake_in: TextEditor::new("", true),
                join_any: false,
                gate: false,
                src: TextEditor::new("", true),
            }),
            hosts: vec!["local".into()],
            cursor: 0,
            query: TextEditor::new("", true),
            typing: false,
            win: 0,
        }));
        paste_text(&mut ui, "junk").unwrap();
        let Some(Modal::HostPicker(p)) = &ui.modal else {
            panic!("the picker stays, got {:?}", ui.modal)
        };
        assert_eq!(p.query.as_str(), "");
        assert!(ui
            .toasts
            .iter()
            .any(|t| t.text.contains("nowhere to paste")));
    }

    #[test]
    fn copy_paste_goes_to_the_search_prompt_only() {
        let (mut ui, _cap) = ui_with_engine();
        ui.copy = Some(crate::copy_mode::CopyState::default());
        ui.copy_search = Some("err".into());
        paste_text(&mut ui, "or\nfail").unwrap();
        assert_eq!(ui.copy_search.as_deref(), Some("error fail"));
        assert!(ui.copy.is_some(), "copy mode stays open");
        // No prompt open → honest, and copy mode stays intact.
        ui.copy_search = None;
        paste_text(&mut ui, "x").unwrap();
        assert!(ui.copy.is_some());
        assert!(ui
            .toasts
            .iter()
            .any(|t| t.text.contains("nowhere to paste")));
    }

    #[test]
    fn paste_over_the_cap_is_refused_whole() {
        let (mut ui, cap) = ui_with_engine();
        let big = "x".repeat(crate::paste::PASTE_MAX + 1);
        paste_text(&mut ui, &big).unwrap();
        assert!(ui.input.as_str().is_empty(), "refused at the border, whole");
        assert!(
            ui.toasts.iter().any(|t| t.text.contains("paste dropped")),
            "the refusal says so: {:?}",
            ui.toasts
        );
        assert!(matches!(
            cap.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Empty)
        ));
    }
}

#[cfg(test)]
mod wf_reaim_tests {
    //! The board cursor follows ITS workflow through a re-sort (the
    //! agents' sel_name lesson, board edition): rows re-sort on every
    //! publish (state sections move), so a bare index slides onto a
    //! different workflow while the operator is aiming — `y` would
    //! approve a stranger. The tick re-aims by the recorded id through
    //! the same rows the cursors speak.

    use super::*;
    use crate::ui::direct_mode_tests::ui_with_engine;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn board_two(a_state: &str, b_state: &str) -> Board {
        let mk = |id: &str, name: &str, state: &str| drover_core::workflow::Workflow {
            id: id.into(),
            name: name.into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: state.into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: 0,
            state_changed_at: 0,
            wake_at: None,
            fired_task_status: None,
        };
        Board {
            workflows: vec![mk("a", "wA", a_state), mk("b", "wB", b_state)],
            ..Default::default()
        }
    }

    /// THE pin: the operator aims at `b` (second parked row); a peer
    /// approval moves `a` out of NEEDS YOU, the rows re-sort to [b, a] —
    /// the cursor must still name `b`. The bare index stayed at 1 and
    /// pointed at `a`: a later `y` approved a stranger.
    #[test]
    fn the_board_cursor_follows_its_workflow_through_a_re_sort() {
        let (mut ui, _cap) = ui_with_engine();
        let first = board_two("needs_human", "needs_human");
        ui.record_wf_sel(&first, 1);
        assert_eq!(ui.wf_sel_id, "b");
        let after = board_two("fired", "needs_human");
        let rows = board_rows(&after);
        assert_eq!(
            rows.iter().map(|(w, _)| w.id.as_str()).collect::<Vec<_>>(),
            ["b", "a"],
            "the publish re-sorted the sections"
        );
        ui.retarget_workflow(&after);
        assert_eq!(ui.wf_idx, 0, "the cursor moved WITH b");
        assert_eq!(
            rows.get(ui.wf_idx).map(|(w, _)| w.id.as_str()),
            Some("b"),
            "the cursor still names the aimed workflow"
        );
    }

    /// A workflow gone from the board unpins the cursor and clamps it in
    /// range; the second tick stays quiet (idempotent, no toast spam).
    #[test]
    fn a_workflow_leaving_the_board_clamps_and_unpins() {
        let (mut ui, _cap) = ui_with_engine();
        let first = board_two("needs_human", "needs_human");
        ui.record_wf_sel(&first, 1);
        let gone = board_two("ended:ok", "ended:ok");
        let mut gone = gone;
        gone.workflows.pop(); // only `a` remains
        ui.retarget_workflow(&gone);
        assert!(ui.wf_sel_id.is_empty(), "the gone identity unpins");
        assert_eq!(ui.wf_idx, 0, "the cursor clamped into what remains");
        ui.retarget_workflow(&gone);
        assert!(ui.wf_sel_id.is_empty(), "the second tick stays quiet");
    }

    /// A filter that hides the watched row leaves the narrowed list
    /// alone — the identity stays recorded for when the filter clears.
    #[test]
    fn a_filter_hiding_the_watched_row_leaves_the_shown_list_alone() {
        let (mut ui, _cap) = ui_with_engine();
        let first = board_two("needs_human", "needs_human");
        ui.record_wf_sel(&first, 1);
        let after = board_two("fired", "needs_human");
        ui.wf_idx = 0;
        ui.wf_filter.set_text("wA"); // shows only `a`; hides the watched `b`
        ui.wf_filter.typing = false;
        ui.retarget_workflow(&after);
        assert_eq!(ui.wf_idx, 0, "the narrowed list keeps its cursor");
        assert_eq!(ui.wf_sel_id, "b", "the identity survives the filter");
    }

    /// The real key path records what it moves onto (the wheel and the
    /// jump share record_wf_sel — one writer, one truth).
    #[test]
    fn the_cursor_records_what_it_moves_onto() {
        let (mut ui, _cap) = ui_with_engine();
        let board = board_two("needs_human", "needs_human");
        ui.view = View::Workflows;
        handle_key(&mut ui, &board, key(KeyCode::Char('j'))).unwrap();
        assert_eq!(ui.wf_idx, 1);
        assert_eq!(ui.wf_sel_id, "b", "j recorded the workflow under it");
        handle_key(&mut ui, &board, key(KeyCode::Char('k'))).unwrap();
        assert_eq!(ui.wf_idx, 0);
        assert_eq!(ui.wf_sel_id, "a");
    }
}

#[cfg(test)]
mod hosts_tree_reaim_tests {
    //! The tree cursor follows ITS row (wave 784 — the 745/781/782
    //! lesson, tree edition): the \[3\] rows rebuild on every publish and
    //! every pane poll, and a bare `tree_idx` pointed at a PLACE — a pane
    //! dying above the aimed row (killed outside) slid the cursor onto a
    //! neighbor, and the card and the verbs spoke a row nobody aimed at.
    //! The merge (apply_pane_list) and the tick (retarget_agent, both
    //! paths) re-aim by the recorded `tree_key`.

    use super::*;
    use crate::ui::direct_mode_tests::ui_with_engine;

    /// Install the roster in the SHARED board (what publish does) — the
    /// fixture board ships empty.
    fn roster(ui: &mut Ui, names: &[&str]) -> Board {
        let mut b = ui.board.blocking_write();
        b.agents = names
            .iter()
            .map(|n| crate::ui::direct_mode_tests::agent(n))
            .collect();
        b.clone()
    }

    fn pane(target: &str, window: &str) -> drover_core::remote_agents_shared::PaneInfo {
        drover_core::remote_agents_shared::PaneInfo {
            target: target.into(),
            pane_id: format!("%{}", window),
            session: "ra".into(),
            window: window.into(),
            command: "bash".into(),
            dead: false,
        }
    }

    /// kkk selected, its three bash panes under the synthetic shell node,
    /// tree unfolded down to the pane rows, cursor aimed at the MIDDLE
    /// `ra1` (a pane dies above AND a live row stays below — the old
    /// clamp landed on the neighbor, so the pin discriminates).
    fn aimed_ui() -> (Ui, Board, usize) {
        let (mut ui, _cap) = ui_with_engine();
        let board = roster(&mut ui, &["kkk"]);
        ui.agent_idx = 0;
        ui.panes = vec![
            pane("ra:ra0.0", "ra0"),
            pane("ra:ra1.0", "ra1"),
            pane("ra:ra2.0", "ra2"),
        ];
        ui.expanded.insert("host:id-kkk".into());
        ui.expanded.insert("cli:id-kkk:shell".into());
        let rows = hosts_tree(&board, &ui);
        let aim = rows
            .iter()
            .position(|r| r.label == "ra1:bash")
            .expect("the ra1 pane row is in the tree");
        ui.tree_idx = aim;
        ui.tree_sel = Some(tree_key(&rows[aim], &board));
        (ui, board, aim)
    }

    /// THE pin: the aimed row keeps the cursor through a merge that
    /// removed the pane ABOVE it (killed outside, the poll applied it).
    /// The clamp alone would have landed on ra2 — the neighbor.
    #[test]
    fn the_tree_cursor_follows_its_pane_row_when_one_above_dies() {
        let (mut ui, board, aim) = aimed_ui();
        ui.apply_pane_list(vec![pane("ra:ra1.0", "ra1"), pane("ra:ra2.0", "ra2")]);
        let rows = hosts_tree(&board, &ui);
        let ra1 = rows
            .iter()
            .position(|r| r.label == "ra1:bash")
            .expect("ra1 survives the merge");
        assert_ne!(ra1, aim, "the rows really moved (the pin discriminates)");
        assert_eq!(
            ui.tree_idx,
            ra1,
            "the cursor followed the aimed row (the old place now holds {:?})",
            rows.get(aim).map(|r| r.label.as_str())
        );
        assert_eq!(
            rows[ui.tree_idx].label, "ra1:bash",
            "the card names the aim"
        );
    }

    /// The aimed pane is gone entirely: the cursor keeps its clamped
    /// PLACE and the place's row becomes the new aim (the eye keeps its
    /// row; the verbs name what the eye sees).
    #[test]
    fn a_gone_pane_row_clamps_and_rekeys() {
        let (mut ui, board, aim) = aimed_ui();
        ui.apply_pane_list(vec![pane("ra:ra0.0", "ra0")]);
        let rows = hosts_tree(&board, &ui);
        assert_eq!(ui.tree_idx, aim.min(rows.len() - 1), "clamped, no jump");
        assert_eq!(
            ui.tree_sel.as_deref(),
            Some(tree_key(&rows[ui.tree_idx], &board).as_str()),
            "the place's row is the new aim"
        );
    }

    /// The retarget_agent EARLY RETURN used to skip the tree entirely:
    /// the watched agent still standing while its SUBTREE reshaped left
    /// the cursor on a neighbor. The agent path re-aims now too (and a
    /// roster shift keeps the cursor on its host row through it).
    #[test]
    fn a_roster_shift_keeps_the_tree_cursor_on_its_host_row() {
        let (mut ui, board, _aim) = aimed_ui();
        let kkk = board.agents.iter().position(|a| a.name == "kkk").unwrap();
        ui.record_sel(kkk);
        let rows = hosts_tree(&board, &ui);
        let host_row = rows.iter().position(|r| r.agent_idx == kkk).unwrap();
        ui.tree_idx = host_row;
        ui.tree_sel = Some(tree_key(&rows[host_row], &board));
        // A host joins ABOVE kkk: the roster (sorted in publish) shifts.
        let mut joined = board.clone();
        joined
            .agents
            .insert(0, crate::ui::direct_mode_tests::agent("zed"));
        ui.retarget_agent(&joined);
        let rows2 = hosts_tree(&joined, &ui);
        let kkk2 = joined.agents.iter().position(|x| x.name == "kkk").unwrap();
        let host_row2 = rows2.iter().position(|r| r.agent_idx == kkk2).unwrap();
        assert_eq!(
            ui.tree_idx, host_row2,
            "the cursor rode kkk's host row through the shift"
        );
        assert_eq!(
            ui.tree_sel.as_deref(),
            Some(tree_key(&rows2[ui.tree_idx], &joined).as_str()),
            "the aim stays truthful after the reseat"
        );
    }

    // --- wave 803: the tree is a list like every other — PgUp/PgDn page
    // --- it (the wave-10 board pattern's last missing surface; the page
    // --- is the CURRENT panel height, and the cursor re-seats exactly
    // --- like a j/k step) ----------------------------------------------

    fn page_key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn pagedown_moves_a_whole_page_and_re_seats_like_a_step() {
        let (mut ui, board, aim) = aimed_ui();
        let rows = hosts_tree(&board, &ui);
        ui.tree_h = 2;
        crate::hosts::host_keys(&mut ui, &board, page_key(KeyCode::PageDown)).unwrap();
        // The cursor jumped a page (aim + tree_h), not one row.
        let expect = crate::wf_filter::page_cursor(aim, rows.len(), 2, true);
        assert_eq!(ui.tree_idx, expect, "a page down, not a step");
        assert!(ui.tree_idx > aim, "it moved at all");
        // The re-seat is the j/k one: the selection names the row, the
        // card's focus follows it.
        assert_eq!(
            ui.tree_sel.as_deref(),
            Some(tree_key(&rows[ui.tree_idx], &board).as_str()),
            "the aim rides the new row's key"
        );
    }

    #[test]
    fn paging_clamps_at_the_ends_and_pages_back() {
        let (mut ui, board, _aim) = aimed_ui();
        let n = hosts_tree(&board, &ui).len();
        ui.tree_h = 2;
        for _ in 0..10 {
            crate::hosts::host_keys(&mut ui, &board, page_key(KeyCode::PageDown)).unwrap();
        }
        assert_eq!(ui.tree_idx, n - 1, "clamped at the last row");
        crate::hosts::host_keys(&mut ui, &board, page_key(KeyCode::PageUp)).unwrap();
        let rows = hosts_tree(&board, &ui);
        assert_eq!(
            ui.tree_idx,
            crate::wf_filter::page_cursor(n - 1, n, 2, false),
            "one page up from the end"
        );
        assert_eq!(
            ui.tree_sel.as_deref(),
            Some(tree_key(&rows[ui.tree_idx], &board).as_str()),
            "the aim stays truthful through the clamp and the return"
        );
    }

    #[test]
    fn a_page_is_one_honest_step_before_the_renderer_has_drawn() {
        // tree_h = 0 (no frame yet — a key can land before the first draw):
        // the page degrades to one step, never a divide-by-zero or a jump
        // past the end.
        let (mut ui, board, aim) = aimed_ui();
        ui.tree_h = 0;
        crate::hosts::host_keys(&mut ui, &board, page_key(KeyCode::PageDown)).unwrap();
        assert_eq!(ui.tree_idx, aim + 1, "page 0 = one step");
        crate::hosts::host_keys(&mut ui, &board, page_key(KeyCode::PageUp)).unwrap();
        assert_eq!(ui.tree_idx, aim, "back again");
    }
}

#[cfg(test)]
mod pane_reaim_tests {
    //! The pane cursor follows ITS pane through a strip refresh (the
    //! wave-746 roster lesson, pane edition): a pane dying above the
    //! aimed one, or a new pane starting above it, used to slide the bare
    //! index onto a NEIGHBOR — the screen (and the typing) followed
    //! without a keypress (the alien-screen class). The strip's merge
    //! re-aims by the recorded target; a pane gone from the host unpins.

    use super::*;
    use crate::ui::direct_mode_tests::ui_with_engine;

    fn pane(target: &str, window: &str) -> drover_core::remote_agents_shared::PaneInfo {
        drover_core::remote_agents_shared::PaneInfo {
            target: target.into(),
            pane_id: format!("%{}", window),
            session: "ra".into(),
            window: window.into(),
            command: "bash".into(),
            dead: false,
        }
    }

    fn ui_with_panes() -> Ui {
        let (mut ui, _cap) = ui_with_engine();
        ui.panes = vec![
            pane("ra:shell.0", "0"),
            pane("ra:shell.1", "1"),
            pane("ra:shell.2", "2"),
        ];
        ui
    }

    /// THE pin: aim at the middle pane; the first pane dies outside; the
    /// fresh list merges — the cursor must still name ra:shell.1. The
    /// bare clamp left it on ra:shell.2: the screen (and the typing)
    /// followed onto a pane nobody aimed at.
    #[test]
    fn the_pane_cursor_follows_its_pane_when_one_above_dies() {
        let mut ui = ui_with_panes();
        ui.select_pane(1);
        assert_eq!(ui.pane_sel.as_deref(), Some("ra:shell.1"));
        let fresh = vec![pane("ra:shell.1", "1"), pane("ra:shell.2", "2")];
        ui.apply_pane_list(fresh);
        assert_eq!(
            ui.panes.get(ui.pane_idx).map(|p| p.target.as_str()),
            Some("ra:shell.1"),
            "the cursor stayed with the aimed pane"
        );
    }

    /// A pane STARTING above the selection slides the rows down — the
    /// cursor stays with the aimed pane, never rides the newcomer.
    #[test]
    fn the_pane_cursor_stays_put_when_a_pane_starts_above() {
        let mut ui = ui_with_panes();
        ui.select_pane(1);
        let fresh = vec![
            pane("ra:new.9", "9"),
            pane("ra:shell.0", "0"),
            pane("ra:shell.1", "1"),
            pane("ra:shell.2", "2"),
        ];
        ui.apply_pane_list(fresh);
        assert_eq!(
            ui.panes.get(ui.pane_idx).map(|p| p.target.as_str()),
            Some("ra:shell.1"),
            "the newcomer above did not steal the cursor"
        );
        assert_eq!(ui.pane_idx, 2, "the cursor moved WITH the aimed pane");
    }

    /// The aimed pane gone from the host: the pin clears, the cursor
    /// clamps into what remains; the merge stays idempotent after that.
    #[test]
    fn an_aimed_pane_gone_unpins_and_clamps() {
        let mut ui = ui_with_panes();
        ui.select_pane(1);
        let fresh = vec![pane("ra:shell.0", "0"), pane("ra:shell.2", "2")];
        ui.apply_pane_list(fresh);
        assert!(ui.pane_sel.is_none(), "the gone pane unpins");
        assert_eq!(ui.pane_idx, 1, "clamped into what remains");
        ui.apply_pane_list(vec![pane("ra:shell.0", "0"), pane("ra:shell.2", "2")]);
        assert_eq!(
            ui.panes.get(ui.pane_idx).map(|p| p.target.as_str()),
            Some("ra:shell.2"),
            "post-unpin merges keep the range honest"
        );
    }

    /// A pending start wins and records the pin when it resolves (the
    /// operator asked for THAT pane); while unresolved the selection is
    /// left alone.
    #[test]
    fn a_pending_start_resolves_and_records_the_pin() {
        let mut ui = ui_with_panes();
        // The verdict consumes the ask on the pane's OWN host's list: the
        // fixture's aimed host is local, the ask lives there too.
        ui.strip_host = Some("id-local".into()); // the strip speaks ids (wave 912)
        ui.pending_pane = Some(PendingStart {
            agent: "id-local".into(), // the ask canonizes to the host's id (wave 912)
            name: "3".into(),
            was_listed: false,
            polls: 0,
        });
        ui.apply_pane_list(vec![
            pane("ra:shell.0", "0"),
            pane("ra:shell.1", "1"),
            pane("ra:shell.2", "2"),
            pane("ra:shell.3", "3"),
        ]);
        assert_eq!(
            ui.panes.get(ui.pane_idx).map(|p| p.target.as_str()),
            Some("ra:shell.3"),
            "the started pane took the cursor"
        );
        assert_eq!(ui.pane_sel.as_deref(), Some("ra:shell.3"), "pin recorded");
    }

    /// An agent switch drops the pin with the strip: the same target
    /// name on another host must not resurrect the old selection.
    #[test]
    fn an_agent_switch_drops_the_pin() {
        let (mut ui, _cap) = ui_with_engine();
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![
                crate::ui::direct_mode_tests::agent("kkk"),
                crate::ui::direct_mode_tests::agent("local"),
            ];
        }
        ui.panes = vec![pane("ra:shell.0", "0")];
        ui.select_pane(0);
        assert!(ui.pane_sel.is_some());
        ui.select_agent(1);
        assert!(ui.pane_sel.is_none(), "the pin died with the host's list");
    }
}

/// The FLEET history search (wave 786): `S` on [3] fans ONE query out to
/// every drivable host's own BM25 index; the merged hits land in the drain
/// (same-query form only), rows tagged with the host that owns the dialog,
/// failures as notes. The cited-context ask goes to the hit's OWN host.
#[cfg(test)]
mod fleet_search_tests {
    use super::direct_mode_tests::{ui_with_engine, FAKE_WIRE_ASKS};
    use super::*;
    use drover_core::remote_agents_shared::SessionSearchHit;

    fn press(code: KeyCode) -> KeyEvent {
        let mut k = KeyEvent::new(code, KeyModifiers::NONE);
        k.kind = KeyEventKind::Press;
        k
    }

    fn hit(i: usize) -> SessionSearchHit {
        SessionSearchHit {
            provider: "opencode".into(),
            session_id: format!("s{i}"),
            title: format!("dialog {i}"),
            role: "user".into(),
            snippet: format!("match {i}"),
            ts: None,
            seq: i as u32,
            score: 1.0,
            match_count: 1,
            cwd: None,
        }
    }

    fn fleet_form(query: &str) -> Modal {
        Modal::FleetSearchForm {
            query: crate::text_editor::TextEditor::new(query, true),
        }
    }

    /// The roster the fleet tests drive: local first, ra0 second (both
    /// drivable), drover last (send-only — it keeps no index and must
    /// never be asked).
    fn fleet_roster(ui: &mut Ui) {
        let mut b = ui.board.blocking_write();
        b.agents = vec![
            direct_mode_tests::agent("local"),
            direct_mode_tests::agent("ra0"),
            {
                let mut a = direct_mode_tests::agent("drover");
                a.accepts_commands = false;
                a
            },
        ];
    }

    #[test]
    fn s_on_the_hosts_view_opens_the_fleet_search_form() {
        let (mut ui, _cap) = ui_with_engine();
        ui.record_sel(0);
        ui.view = View::Hosts;
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press(KeyCode::Char('S'))).unwrap();
        assert!(
            matches!(ui.modal, Some(Modal::FleetSearchForm { .. })),
            "S opens the fleet search form: {:?}",
            ui.modal
        );
        // The per-host `/` keeps its own door: lowercase s is not it.
        ui.modal = None;
        handle_key(&mut ui, &board, press(KeyCode::Char('s'))).unwrap();
        assert!(
            !matches!(ui.modal, Some(Modal::FleetSearchForm { .. })),
            "lowercase s must not open the fleet form"
        );
    }

    #[test]
    fn the_fleet_ask_reaches_every_drivable_host_and_never_a_send_only_one() {
        let (mut ui, _cap) = ui_with_engine();
        ui.record_sel(0);
        fleet_roster(&mut ui);
        // A UNIQUE needle: the capture static is shared across parallel
        // tests — the assert filters by it (the kill-capture's rule).
        ui.modal = Some(fleet_form("needle-flt-786"));
        let board = ui.board.blocking_read().clone();
        let t0 = std::time::Instant::now();
        handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
        assert!(
            t0.elapsed() < std::time::Duration::from_millis(300),
            "the fan-out must not park the console"
        );
        assert!(
            matches!(ui.modal, Some(Modal::FleetSearchForm { .. })),
            "the form stays with the query on screen"
        );
        let pending = ui.fleet_search.as_ref().expect("the ask is pending");
        assert_eq!(
            pending.asked,
            vec!["local".to_string(), "ra0".to_string()],
            "roster order, drivable only"
        );
        // The spawned workers reach the fake wire: one search ask per
        // drivable host, never to the send-only peer. (The fake answers Ok
        // — no list — so each piece comes back empty and the drain still
        // completes honestly.)
        ui.drain_until(&|ui| ui.fleet_search.is_none());
        let asks = FAKE_WIRE_ASKS.lock().unwrap().clone();
        let mut mine: Vec<&str> = asks
            .iter()
            .filter(|(_, k, q)| *k == "search" && q == "needle-flt-786")
            .map(|(a, _, _)| a.as_str())
            .collect();
        mine.sort();
        assert_eq!(
            mine,
            vec!["local", "ra0"],
            "one ask per drivable host: {asks:?}"
        );
        assert!(
            asks.iter().all(|(a, _, _)| a != "drover"),
            "a send-only peer is never asked: {asks:?}"
        );
        let Some(Modal::Info { body, .. }) = &ui.modal else {
            panic!("all-empty answers land as the honest Info: {:?}", ui.modal);
        };
        assert!(body.contains("no hits for"), "{body}");
        assert!(body.contains("across 2 hosts"), "{body}");
    }

    #[test]
    fn a_fleet_with_no_drivable_hosts_refuses_honestly_and_the_form_stays() {
        let (mut ui, _cap) = ui_with_engine();
        ui.record_sel(0);
        {
            let mut b = ui.board.blocking_write();
            let mut a = direct_mode_tests::agent("drover");
            a.accepts_commands = false;
            b.agents = vec![a];
        }
        ui.modal = Some(fleet_form("needle"));
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("no drivable hosts to search")),
            "the refusal speaks: {:?}",
            ui.toasts
        );
        assert!(
            matches!(ui.modal, Some(Modal::FleetSearchForm { .. })),
            "the form stays (nothing was asked)"
        );
    }

    #[test]
    fn the_merged_hits_land_in_roster_order_and_a_failed_host_speaks_a_note() {
        let (mut ui, _cap) = ui_with_engine();
        ui.record_sel(0);
        fleet_roster(&mut ui);
        ui.modal = Some(fleet_form("needle"));
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
        // Pieces arrive out of order: ra0 first (a failure), local last
        // (two hits). The merge presents roster order, not arrival order.
        ui.job_tx
            .send(JobDone::FleetPiece {
                agent: "ra0".into(),
                query: "needle".into(),
                outcome: Err("no reply within the bound".into()),
            })
            .unwrap();
        ui.drain_jobs();
        assert!(
            matches!(ui.modal, Some(Modal::FleetSearchForm { .. })),
            "one piece of two — the form keeps waiting"
        );
        ui.job_tx
            .send(JobDone::FleetPiece {
                agent: "local".into(),
                query: "needle".into(),
                outcome: Ok(vec![hit(1), hit(2)]),
            })
            .unwrap();
        ui.drain_jobs();
        let Some(Modal::FleetHits { rows, notes, .. }) = &ui.modal else {
            panic!("the last piece merges: {:?}", ui.modal);
        };
        let hosts: Vec<&str> = rows.iter().map(|r| r.agent.as_str()).collect();
        assert_eq!(hosts, vec!["local", "local"], "roster order wins");
        let seqs: Vec<u32> = rows.iter().map(|r| r.hit.seq).collect();
        assert_eq!(seqs, vec![1, 2], "per-host rank preserved");
        assert_eq!(notes, &vec!["ra0: no reply within the bound".to_string()]);
    }

    #[test]
    fn a_stale_fleet_piece_never_replaces_a_retyped_or_closed_form() {
        let (mut ui, _cap) = ui_with_engine();
        ui.record_sel(0);
        fleet_roster(&mut ui);
        ui.modal = Some(fleet_form("needle"));
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
        // The operator edits the query: the pending answer belongs to an
        // older search — the form must survive untouched.
        handle_key(&mut ui, &board, press(KeyCode::Char('x'))).unwrap();
        ui.job_tx
            .send(JobDone::FleetPiece {
                agent: "local".into(),
                query: "needle".into(),
                outcome: Ok(vec![hit(1)]),
            })
            .unwrap();
        ui.drain_jobs();
        assert!(
            matches!(ui.modal, Some(Modal::FleetSearchForm { .. })),
            "a stale piece never replaces the retyped form"
        );
        // Closed form: the hits are never resurrected out of nowhere.
        ui.modal = None;
        ui.fleet_search = None;
        ui.job_tx
            .send(JobDone::FleetPiece {
                agent: "ra0".into(),
                query: "needle".into(),
                outcome: Ok(vec![hit(1)]),
            })
            .unwrap();
        ui.drain_jobs();
        assert!(ui.modal.is_none(), "a closed surface is never resurrected");
    }

    #[test]
    fn enter_on_a_fleet_hit_asks_the_hits_own_host_for_the_context() {
        let (mut ui, _cap) = ui_with_engine();
        ui.record_sel(0);
        // A UNIQUE session id: the capture static is shared across parallel
        // tests — the assert filters by it (the kill-capture's rule).
        let mut h = hit(7);
        h.session_id = "s-flt-786-get".into();
        // ra0 must EXIST (the send-only guard checks the roster) — the
        // focused host stays local, so a hit row on ra0 discriminates the
        // aim: the ask must go to the ROW's host, not the focused one.
        fleet_roster(&mut ui);
        ui.modal = Some(Modal::FleetHits {
            rows: vec![
                crate::fleet_search::FleetRow {
                    agent: "ra0".into(),
                    hit: h,
                },
                crate::fleet_search::FleetRow {
                    agent: "local".into(),
                    hit: hit(8),
                },
            ],
            cursor: 0,
            notes: vec!["kkk: the host is slow".to_string()],
            win: 0,
        });
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
        // The spawned worker races the test — wait for the CAPTURE itself
        // (a bounded poll on the shared static), not for a modal flip: the
        // fake's Ok keeps the hits, so the modal never changes.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let asks = FAKE_WIRE_ASKS.lock().unwrap().clone();
            if asks
                .iter()
                .any(|(a, k, id)| a == "ra0" && *k == "get" && id == "s-flt-786-get")
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the context ask never reached the hit's own host: {asks:?}"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        // The fake wire answers SessionGet with plain Ok (no transcript) —
        // the drain keeps the hits; the CAPTURE is the proof of the aim.
        ui.drain_jobs();
        let asks = FAKE_WIRE_ASKS.lock().unwrap().clone();
        let mine: Vec<&(String, &str, String)> = asks
            .iter()
            .filter(|(_, k, id)| *k == "get" && id == "s-flt-786-get")
            .collect();
        assert_eq!(
            mine,
            vec![&("ra0".to_string(), "get", "s-flt-786-get".to_string())],
            "the hit's OWN host answers the context ask: {asks:?}"
        );
        let Some(Modal::FleetHits { cursor, notes, .. }) = &ui.modal else {
            unreachable!()
        };
        assert_eq!(*cursor, 0, "a no-transcript answer keeps the view");
        assert_eq!(
            notes,
            &vec!["kkk: the host is slow".to_string()],
            "the notes survive the peek"
        );
    }

    #[test]
    fn a_fleet_transcript_lands_and_esc_returns_to_the_hits_with_the_notes() {
        let (mut ui, _cap) = ui_with_engine();
        ui.record_sel(0);
        let rows = vec![crate::fleet_search::FleetRow {
            agent: "ra0".into(),
            hit: hit(7),
        }];
        ui.modal = Some(Modal::FleetHits {
            rows: rows.clone(),
            cursor: 0,
            notes: vec!["kkk: the host is slow".to_string()],
            win: 0,
        });
        ui.job_tx
            .send(JobDone::FleetCited {
                session_id: "s7".into(),
                seq: 7,
                outcome: Ok(Some(vec![
                    drover_core::remote_agents_shared::SessionMessage {
                        role: "user".into(),
                        text: "the matched turn".into(),
                        ts: None,
                        waiting: None,
                    },
                ])),
            })
            .unwrap();
        ui.drain_jobs();
        let Some(Modal::FleetTranscript {
            rows: tr,
            notes,
            messages,
            ..
        }) = &ui.modal
        else {
            panic!("the transcript opens: {:?}", ui.modal);
        };
        assert_eq!(tr[0].agent, "ra0");
        assert_eq!(notes.len(), 1, "the notes ride along");
        assert_eq!(messages.len(), 1);
        // Esc returns to the fleet hits — with the notes (the failed
        // hosts' words survive the peek).
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, press(KeyCode::Esc)).unwrap();
        let Some(Modal::FleetHits {
            rows: back,
            notes: back_notes,
            cursor,
            ..
        }) = &ui.modal
        else {
            panic!("esc returns to the hits: {:?}", ui.modal);
        };
        assert_eq!(back[0].hit.session_id, "s7");
        assert_eq!(back_notes.len(), 1);
        assert_eq!(*cursor, 0);
    }
}

#[cfg(test)]
mod follow_tests {
    //! The announce's last mile (waves 787–791): the ◐ toast says WHERE a
    //! question is held; ctrl+n puts the cursor on it. The walk runs on the
    //! aimed agent's pane states (the peek keeps them fresh on every view);
    //! the landing is a real select_pane — the same honest re-aim any
    //! operator click gets.

    use super::direct_mode_tests::ui_with_engine;
    use super::*;

    fn pane(target: &str, window: &str) -> drover_core::remote_agents_shared::PaneInfo {
        drover_core::remote_agents_shared::PaneInfo {
            target: target.into(),
            pane_id: format!("%{}", window),
            session: "ra".into(),
            window: window.into(),
            command: "bash".into(),
            dead: false,
        }
    }

    fn ctrl_n() -> KeyEvent {
        KeyEvent::new(KeyCode::Char('n'), KeyModifiers::CONTROL)
    }

    #[test]
    fn ctrl_n_walks_the_strip_and_lands_on_the_waiting_pane() {
        let (mut ui, _cap) = ui_with_engine();
        ui.panes = vec![
            pane("ra:shell.0", "0"),
            pane("ra:shell.1", "1"),
            pane("ra:shell.2", "2"),
        ];
        // The strip's own data: 0 idle, 1 holds a question, 2 idle.
        ui.note_pane_text("id-local", "ra:shell.0", "bash", "kkk@host$", false);
        ui.note_pane_text(
            "id-local", // the walk reads the id keyspace (wave 912)
            "ra:shell.1",
            "bash",
            "kkk@host$\nContinue? [y/n]",
            false,
        );
        ui.note_pane_text("id-local", "ra:shell.2", "bash", "kkk@host$", false);
        ui.select_pane(0);
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, ctrl_n()).unwrap();
        assert_eq!(
            ui.view,
            View::Screen,
            "the screen is where the answer lives"
        );
        assert_eq!(ui.pane_idx, 1, "the cursor sits on the question");
        assert_eq!(
            ui.pane_sel.as_deref(),
            Some("ra:shell.1"),
            "the pin follows (the strip refresh keeps the aim)"
        );
        // Pressing again: the question is still the only one — the walk
        // lands back on it, honestly (no lying "no waiting panes" while ◐
        // is on the aimed pane).
        handle_key(&mut ui, &board, ctrl_n()).unwrap();
        assert_eq!(ui.pane_idx, 1);
        assert!(
            ui.toasts.iter().all(|t| !t.text.contains("no waiting")),
            "no honest-empty lie while a question is held: {:?}",
            ui.toasts
        );
        // The question answered: the same key now speaks the honest empty.
        ui.note_pane_text("id-local", "ra:shell.1", "bash", "kkk@host$", false);
        let toasts_before = ui.toasts.len();
        handle_key(&mut ui, &board, ctrl_n()).unwrap();
        assert_eq!(ui.pane_idx, 1, "nobody waits — the selection stays put");
        assert_eq!(
            ui.toasts.len(),
            toasts_before + 1,
            "the honest empty speaks"
        );
        assert!(
            ui.toasts
                .last()
                .unwrap()
                .text
                .contains("no waiting panes on local"),
            "{:?}",
            ui.toasts.last().unwrap().text
        );
    }

    #[test]
    fn ctrl_n_from_the_board_lands_the_screen_on_the_question() {
        let (mut ui, _cap) = ui_with_engine();
        ui.panes = vec![pane("ra:shell.0", "0"), pane("ra:shell.1", "1")];
        ui.note_pane_text("id-local", "ra:shell.0", "bash", "kkk@host$", false);
        ui.note_pane_text(
            "id-local", // the walk reads the id keyspace (wave 912)
            "ra:shell.1",
            "bash",
            "kkk@host$\napprove? [y/n]",
            false,
        );
        ui.select_pane(0);
        ui.view = View::Workflows;
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, ctrl_n()).unwrap();
        assert_eq!(ui.view, View::Screen, "the key carries you to the screen");
        assert_eq!(ui.pane_idx, 1, "the question holds the cursor");
        assert_eq!(ui.pane_sel.as_deref(), Some("ra:shell.1"));
    }

    #[test]
    fn ctrl_n_in_direct_mode_belongs_to_the_agent() {
        // Direct mode is the agent's keyboard: the console verb must not
        // steal the chord (the branch sits behind the direct handover).
        let (mut ui, _cap) = ui_with_engine();
        ui.panes = vec![pane("ra:shell.0", "0"), pane("ra:shell.1", "1")];
        ui.note_pane_text(
            "id-local", // the walk reads the id keyspace (wave 912)
            "ra:shell.1",
            "bash",
            "kkk@host$\nContinue? [y/n]",
            false,
        );
        ui.select_pane(0);
        ui.direct = true;
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, ctrl_n()).unwrap();
        assert!(ui.direct, "still the agent's keyboard");
        assert_eq!(ui.pane_idx, 0, "the cursor did not move");
        assert!(
            ui.toasts.is_empty(),
            "the console said nothing: {:?}",
            ui.toasts
        );
    }
}

#[cfg(test)]
mod fleet_announce_tests {
    //! Wave 876: the announce hears the WHOLE fleet. A foreign agent's pane
    //! that takes a question speaks (quiet, transition-only — the 787 rule
    //! rides the same note path), and ctrl+n's last mile reaches the pane it
    //! announced ACROSS agents: select_agent lands the console on the
    //! asking agent, and the pending jump drops the cursor on the pane when
    //! its strip arrives. The aimed agent's own contract (787–791) is
    //! untouched — the strip walk still wins.

    use super::direct_mode_tests::{agent, ui_with_engine};
    use super::*;

    fn pane(target: &str, window: &str) -> drover_core::remote_agents_shared::PaneInfo {
        drover_core::remote_agents_shared::PaneInfo {
            target: target.into(),
            pane_id: format!("%{window}"),
            session: "ra".into(),
            window: window.into(),
            command: "bash".into(),
            dead: false,
        }
    }

    fn ctrl_n() -> KeyEvent {
        KeyEvent::new(KeyCode::Char('n'), KeyModifiers::CONTROL)
    }

    fn two_agent_board() -> Vec<drover_core::AgentInfo> {
        vec![agent("local"), agent("kkk")]
    }

    fn foreign_text(
        text: &str,
    ) -> std::result::Result<drover_core::remote_agents_shared::CommandResult, String> {
        Ok(drover_core::remote_agents_shared::CommandResult::PaneText { text: text.into() })
    }

    #[test]
    fn the_fleet_roster_walks_roster_order_skipping_the_aimed_and_send_only() {
        let mut roster = vec![agent("local"), agent("drover"), agent("kkk")];
        roster[1].accepts_commands = false; // the console's own send-only peer
                                            // The aimed argument is the agent's ID (the wave-912 keyspace).
        let polled: Vec<&str> = Ui::fleet_roster(&roster, "id-local")
            .into_iter()
            .map(|a| a.name.as_str())
            .collect();
        assert_eq!(
            polled,
            vec!["kkk"],
            "the aimed agent is out, the send-only peer is out, roster order kept"
        );
    }

    #[test]
    fn the_fleet_targets_walk_foreign_live_panes_only() {
        let (mut ui, _cap) = ui_with_engine();
        let mut roster = vec![agent("local"), agent("kkk")];
        // The cache keys IDS (the wave-912 keyspace): kkk's list lives
        // under kkk's id.
        ui.fleet.panes.insert(
            "id-kkk".into(),
            vec![pane("ra:shell.0", "0"), pane("ra:shell.9", "9")],
        );
        // A dead pane asks nothing — the walk skips it.
        let mut dead = pane("ra:dead.0", "d");
        dead.dead = true;
        ui.fleet.panes.get_mut("id-kkk").unwrap().push(dead);
        // An agent that left the roster keeps no cache entry alive.
        ui.fleet
            .panes
            .insert("id-gone".into(), vec![pane("g:a.0", "0")]);
        roster.retain(|a| a.name != "gone");
        let targets = ui.fleet_peek_targets(&roster, "id-local");
        assert_eq!(
            targets,
            vec![
                ("id-kkk".to_string(), "ra:shell.0".to_string()),
                ("id-kkk".to_string(), "ra:shell.9".to_string()),
            ],
            "roster order, dead panes skipped, departed agents skipped; the pairs carry ids"
        );
    }

    #[test]
    fn the_fleet_walk_never_peeks_the_consoles_own_pty() {
        // A peer sharing this tmux socket lists the console's own session
        // among its panes (found live, wave 876: kkk answered `e2e:bash.0`
        // — the console's own pty). The wave-31 rule holds in the cache:
        // the console's own pty is never a pane to drive, so it is never
        // peeked, never noted, and never a jump target.
        let (mut ui, _cap) = ui_with_engine();
        ui.own_session = Some("e2e".into());
        let roster = vec![agent("local"), agent("kkk")];
        ui.fleet.panes.insert(
            "id-kkk".into(),
            vec![pane("e2e:bash.0", "0"), pane("ra:ask.0", "1")],
        );
        let targets = ui.fleet_peek_targets(&roster, "id-local");
        assert_eq!(
            targets,
            vec![("id-kkk".to_string(), "ra:ask.0".to_string())],
            "the console's own pty is not a foreign pane: {targets:?}"
        );
        assert_eq!(
            ui.first_fleet_waiting(&roster, "id-local"),
            None,
            "own-pty noise never becomes a jump target"
        );
    }

    #[test]
    fn a_foreign_question_announces_one_quiet_toast_naming_the_agent() {
        let (mut ui, _cap) = ui_with_engine();
        ui.fleet
            .panes
            .insert("kkk".into(), vec![pane("ra:ask.0", "0")]);
        let asking = foreign_text("kkk@host$\nContinue? [y/n]");
        // The first sighting seeds silently (the 787 rule — a pane already
        // waiting shows its glyph, it does not re-tell history).
        ui.drain_read(
            ReadKind::FleetPeek {
                target: "ra:ask.0".into(),
            },
            "kkk".into(),
            asking.clone(),
        );
        assert!(
            ui.toasts.iter().all(|t| !t.text().contains("waits")),
            "the first sighting is a seed, not a toast: {:?}",
            ui.toasts
        );
        // Answered, then asked again: the TRANSITION speaks — quiet, and
        // naming the pane AND the agent (the words ctrl+n completes).
        ui.drain_read(
            ReadKind::FleetPeek {
                target: "ra:ask.0".into(),
            },
            "kkk".into(),
            foreign_text("kkk@host$"),
        );
        ui.drain_read(
            ReadKind::FleetPeek {
                target: "ra:ask.0".into(),
            },
            "kkk".into(),
            asking,
        );
        let t = ui.toasts.last().expect("the transition spoke");
        assert!(
            t.text().contains("ra:ask.0"),
            "the pane is named: {}",
            t.text()
        );
        assert!(t.text().contains("kkk"), "the agent is named: {}", t.text());
        assert!(!t.err, "a question is quiet, not loud");
        assert_eq!(
            ui.pane_state("kkk", "ra:ask.0"),
            Some(AgentState::Waiting),
            "the state map holds the foreign pane too"
        );
    }

    #[test]
    fn a_foreign_peek_never_touches_the_strip_or_the_screen() {
        let (mut ui, _cap) = ui_with_engine();
        ui.panes = vec![pane("ra:shell.0", "0")];
        ui.note_pane_text("id-local", "ra:shell.0", "bash", "kkk@host$", false);
        ui.fleet
            .panes
            .insert("kkk".into(), vec![pane("ra:ask.0", "0")]);
        ui.drain_read(
            ReadKind::FleetPeek {
                target: "ra:ask.0".into(),
            },
            "kkk".into(),
            foreign_text("kkk@host$\nContinue? [y/n]"),
        );
        assert_eq!(ui.panes.len(), 1, "the strip is the aimed agent's alone");
        assert!(
            ui.screen.is_empty(),
            "foreign text never paints the screen: {:?}",
            ui.screen
        );
        assert_eq!(
            ui.pane_state("id-local", "ra:shell.0"),
            Some(AgentState::Idle),
            "the aimed pane's state is untouched"
        );
    }

    #[test]
    fn ctrl_n_jumps_across_agents_to_the_announced_question() {
        let (mut ui, _cap) = ui_with_engine();
        ui.panes = vec![pane("ra:shell.0", "0")];
        ui.note_pane_text("id-local", "ra:shell.0", "bash", "kkk@host$", false);
        ui.select_pane(0);
        // The question lives on ANOTHER agent — the aimed strip is quiet.
        // The cache and the notes speak ids (the wave-912 keyspace).
        ui.fleet
            .panes
            .insert("id-kkk".into(), vec![pane("ra:ask.0", "0")]);
        ui.note_pane_text(
            "id-kkk",
            "ra:ask.0",
            "bash",
            "kkk@host$\nContinue? [y/n]",
            false,
        );
        ui.board.blocking_write().agents = two_agent_board();
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, ctrl_n()).unwrap();
        assert_eq!(ui.view, View::Screen, "the jump lands on the screen");
        assert_eq!(
            ui.agent_name(),
            "kkk",
            "the console moved to the asking agent"
        );
        assert_eq!(
            ui.fleet.pending_jump.clone(),
            Some(("id-kkk".to_string(), "ra:ask.0".to_string())),
            "the jump rides the next strip — keyed by the waiting host's id"
        );
        // The strip lands (driven directly — the fake's list is global):
        // the cursor drops on the announced pane and the arrival speaks.
        // A NAME-carried job canonizes to the id (the modal-verb path).
        ui.drain_panes(
            "kkk".into(),
            Ok(vec![pane("ra:other.0", "0"), pane("ra:ask.0", "1")]),
        );
        assert_eq!(ui.pane_idx, 1, "the cursor sits on the question");
        assert_eq!(
            ui.pane_sel.as_deref(),
            Some("ra:ask.0"),
            "the pin follows (the strip refresh keeps the aim)"
        );
        assert!(ui.fleet.pending_jump.is_none(), "the jump is spent");
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("→ ra:ask.0 (kkk)")),
            "the arrival speaks the roster's NAME: {:?}",
            ui.toasts
        );
    }

    #[test]
    fn a_stale_fleet_cache_id_never_rides_and_a_live_one_lands_exactly() {
        // The cache speaks ids (the wave-912 keyspace), so the jump has no
        // name to mis-resolve: a stale entry whose host LEFT the roster
        // finds no row — the ride refuses honestly, the console stays (the
        // wave-909 rule: no blind ride, no lie about "no waiting panes"
        // while a ride was considered). A LIVE id lands on ITS host — even
        // when a same-named twin sits next to it in the roster.
        let (mut ui, _cap) = ui_with_engine();
        {
            let mut b = ui.board.blocking_write();
            let mut first = agent("dup");
            first.id = "twin-a".into();
            let mut second = agent("dup");
            second.id = "twin-b".into();
            let third = agent("kkk");
            b.agents = vec![first, second, third];
        }
        ui.select_agent(2); // aimed at kkk
        ui.panes = vec![pane("ra:shell.0", "0")];
        ui.note_pane_text("id-kkk", "ra:shell.0", "bash", "kkk@host$", false);
        // The question was announced by twin-a; twin-a then left the room —
        // the cache entry survives, the roster row is gone.
        ui.fleet
            .panes
            .insert("twin-a".into(), vec![pane("ra:ask.0", "0")]);
        ui.note_pane_text(
            "twin-a",
            "ra:ask.0",
            "bash",
            "dup@host$\nContinue? [y/n]",
            false,
        );
        // twin-a departs: the roster holds twin-b + kkk now. The tick's
        // re-aim keeps the console on kkk — by ID (the wave-912 retarget):
        // the row index moved with the departed row, the id did not.
        {
            let mut b = ui.board.blocking_write();
            let mut second = agent("dup");
            second.id = "twin-b".into();
            let third = agent("kkk");
            b.agents = vec![second, third];
        }
        let board = ui.board.blocking_read().clone();
        ui.retarget_agent(&board);
        assert_eq!(ui.agent_name(), "kkk", "the re-aim followed the id");
        handle_key(&mut ui, &board, ctrl_n()).unwrap();
        assert_eq!(
            ui.agent_name(),
            "kkk",
            "no ride to a host the roster cannot name — the console stays"
        );
        assert!(
            ui.fleet.pending_jump.is_none(),
            "a stale cache id spends no jump"
        );
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("no waiting panes on kkk")),
            "the honest words stand: {:?}",
            ui.toasts
        );
        // A LIVE cache id lands on ITS host — not on the first name-twin:
        // the question moves to twin-b (the cache refreshed), and the jump
        // lands the console on twin-b, the host the id names.
        ui.fleet
            .panes
            .insert("twin-b".into(), vec![pane("ra:ask.0", "0")]);
        ui.note_pane_text(
            "twin-b",
            "ra:ask.0",
            "bash",
            "dup@host$\nContinue? [y/n]",
            false,
        );
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, ctrl_n()).unwrap();
        assert_eq!(
            ui.agent_name(),
            "dup",
            "the jump landed on the id's own host (twin-b)"
        );
        assert_eq!(
            ui.agent_id(),
            "twin-b",
            "the RIGHT twin — the id decided, not the shared name"
        );
        assert_eq!(
            ui.fleet.pending_jump.clone(),
            Some(("twin-b".to_string(), "ra:ask.0".to_string())),
            "the jump rides the next strip"
        );
    }

    #[test]
    fn the_jump_speaks_when_the_announced_pane_is_gone() {
        let (mut ui, _cap) = ui_with_engine();
        ui.panes = vec![pane("ra:shell.0", "0")];
        ui.note_pane_text("id-local", "ra:shell.0", "bash", "kkk@host$", false);
        ui.select_pane(0);
        ui.fleet
            .panes
            .insert("id-kkk".into(), vec![pane("ra:ask.0", "0")]);
        ui.note_pane_text(
            "id-kkk",
            "ra:ask.0",
            "bash",
            "kkk@host$\nContinue? [y/n]",
            false,
        );
        ui.board.blocking_write().agents = two_agent_board();
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, ctrl_n()).unwrap();
        // The pane died between the announce and the strip's landing:
        // the jump is spent either way, and the words say what happened.
        ui.drain_panes("kkk".into(), Ok(vec![pane("ra:other.0", "0")]));
        assert!(
            ui.fleet.pending_jump.is_none(),
            "the jump never lingers past its list"
        );
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("ra:ask.0 (kkk) is gone")),
            "the honest words: {:?}",
            ui.toasts
        );
    }

    #[test]
    fn a_manual_agent_move_cancels_the_pending_jump() {
        let (mut ui, _cap) = ui_with_engine();
        ui.fleet.pending_jump = Some(("kkk".to_string(), "ra:ask.0".to_string()));
        ui.select_agent(0);
        assert!(
            ui.fleet.pending_jump.is_none(),
            "a manual move outranks the jump"
        );
    }

    #[test]
    fn nobody_waiting_anywhere_keeps_the_honest_words() {
        let (mut ui, _cap) = ui_with_engine();
        ui.panes = vec![pane("ra:shell.0", "0")];
        ui.note_pane_text("id-local", "ra:shell.0", "bash", "kkk@host$", false);
        ui.select_pane(0);
        // The foreign pane is known and IDLE — nobody waits anywhere.
        ui.fleet
            .panes
            .insert("id-kkk".into(), vec![pane("ra:ask.0", "0")]);
        ui.note_pane_text("id-kkk", "ra:ask.0", "bash", "kkk@host$", false);
        ui.board.blocking_write().agents = two_agent_board();
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, ctrl_n()).unwrap();
        assert_eq!(ui.agent_name(), "local", "no jump happened");
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("no waiting panes on local")),
            "the honest empty speaks: {:?}",
            ui.toasts
        );
    }

    #[test]
    fn first_fleet_waiting_walks_roster_order_and_reads_the_state_map() {
        let (mut ui, _cap) = ui_with_engine();
        let roster = two_agent_board();
        // Id keyspace (wave 912): the cache and the notes key kkk's id.
        ui.fleet.panes.insert(
            "id-kkk".into(),
            vec![pane("ra:a.0", "0"), pane("ra:b.0", "1")],
        );
        ui.note_pane_text("id-kkk", "ra:a.0", "bash", "kkk@host$", false);
        ui.note_pane_text(
            "id-kkk",
            "ra:b.0",
            "bash",
            "kkk@host$\napprove? [y/n]",
            false,
        );
        assert_eq!(
            ui.first_fleet_waiting(&roster, "id-local"),
            Some(("id-kkk".to_string(), "ra:b.0".to_string())),
            "the waiting pane, not the idle sibling; the pair carries the id"
        );
        assert_eq!(
            ui.first_fleet_waiting(&roster, "id-kkk"),
            None,
            "the aimed agent is excluded — its own strip walk runs first"
        );
    }

    #[test]
    fn the_aimed_strip_freshens_the_fleet_cache() {
        let (mut ui, _cap) = ui_with_engine();
        ui.board.blocking_write().agents = two_agent_board();
        ui.select_agent(0); // local
        ui.drain_panes("local".into(), Ok(vec![pane("ra:shell.0", "0")]));
        assert_eq!(
            ui.fleet.panes.get("id-local").map(|p| p.len()),
            Some(1),
            "the cache rides the aimed strip's list (id key, wave 912) — switching away never starts blind"
        );
    }

    #[test]
    fn a_fleet_list_landing_drops_stale_foreign_states_silently() {
        // The foreign note can outlive its pane: the list is the moment of
        // truth. A stale Waiting entry would survive a vanish forever (and
        // the aim-switch prune would then announce a death the operator
        // never watched — the e2e:bash.0 archaeology, wave 876). The
        // landing reconciles the agent's entries against its own list,
        // silently; other agents' entries stand.
        let (mut ui, _cap) = ui_with_engine();
        ui.board.blocking_write().agents = two_agent_board();
        ui.fleet.panes.insert(
            "id-kkk".into(),
            vec![pane("ra:ask.0", "0"), pane("ra:alive.0", "1")],
        );
        ui.note_pane_text(
            "id-kkk",
            "ra:ask.0",
            "bash",
            "kkk@host$\nContinue? [y/n]",
            false,
        );
        ui.note_pane_text("id-kkk", "ra:alive.0", "bash", "kkk@host$", false);
        ui.note_pane_text("id-local", "ra:mine.0", "bash", "kkk@host$", false);
        ui.drain_read(
            ReadKind::FleetList,
            "kkk".into(),
            Ok(drover_core::remote_agents_shared::CommandResult::PaneList {
                panes: vec![pane("ra:alive.0", "1")], // ra:ask.0 vanished
            }),
        );
        assert_eq!(
            ui.pane_state("id-kkk", "ra:ask.0"),
            None,
            "the vanished pane's stale Waiting is gone"
        );
        assert_eq!(
            ui.pane_state("id-kkk", "ra:alive.0"),
            Some(AgentState::Idle),
            "the surviving pane's state stands"
        );
        assert_eq!(
            ui.pane_state("id-local", "ra:mine.0"),
            Some(AgentState::Idle),
            "another agent's entries are untouched"
        );
        assert!(
            ui.toasts.is_empty(),
            "the foreign sweep is silent (no ✝ for a pane nobody watched): {:?}",
            ui.toasts
        );
    }

    #[test]
    fn a_blank_roster_never_wipes_the_fleet_cache() {
        // The reconnect blink: a publish with an empty roster is not a
        // departure — pruning against it would blind the foreign walk
        // until the lists re-land.
        let (mut ui, _cap) = ui_with_engine();
        ui.fleet
            .panes
            .insert("id-kkk".into(), vec![pane("ra:ask.0", "0")]);
        ui.poll_fleet(&[]);
        assert_eq!(
            ui.fleet.panes.get("id-kkk").map(|p| p.len()),
            Some(1),
            "a blank roster is no news, not a wipe"
        );
    }

    #[test]
    fn the_second_ctrl_n_while_a_jump_is_in_flight_affirms_the_ride() {
        // The first press landed the console on the asking agent; the strip
        // is still empty (cleared, the list in flight). The second press
        // must NOT say "no waiting panes on kkk" — the cursor is literally
        // riding to kkk's question. It re-affirms the ride instead.
        let (mut ui, _cap) = ui_with_engine();
        ui.panes = vec![pane("ra:shell.0", "0")];
        ui.note_pane_text("id-local", "ra:shell.0", "bash", "kkk@host$", false);
        ui.select_pane(0);
        ui.fleet
            .panes
            .insert("id-kkk".into(), vec![pane("ra:ask.0", "0")]);
        ui.note_pane_text(
            "id-kkk",
            "ra:ask.0",
            "bash",
            "kkk@host$\nContinue? [y/n]",
            false,
        );
        ui.board.blocking_write().agents = two_agent_board();
        let board = ui.board.blocking_read().clone();
        handle_key(&mut ui, &board, ctrl_n()).unwrap();
        assert_eq!(ui.agent_name(), "kkk", "the first press jumped");
        handle_key(&mut ui, &board, ctrl_n()).unwrap();
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("→ ra:ask.0 (kkk)")),
            "the ride is affirmed: {:?}",
            ui.toasts
        );
        assert!(
            ui.toasts
                .iter()
                .all(|t| !t.text().contains("no waiting panes on kkk")),
            "the honest empty would lie mid-flight: {:?}",
            ui.toasts
        );
    }
}

#[cfg(test)]
mod compose_line_tests {
    //! The compose line is a REAL editor (the herdr rule for a text field):
    //! with text in the line the cursor/editing keys edit it; an empty line
    //! browses/scrolls as documented. THE pin of the regime: ←/→ switch
    //! panes only when there is nothing to edit — and the wave-637 End pin
    //! (snap to live, never leaks) holds in BOTH regimes.

    use super::direct_mode_tests::ui_with_engine;
    use super::*;

    fn press(code: KeyCode) -> KeyEvent {
        let mut k = KeyEvent::new(code, KeyModifiers::NONE);
        k.kind = KeyEventKind::Press;
        k
    }

    fn ctrl(c: char) -> KeyEvent {
        let mut k = KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
        k.kind = KeyEventKind::Press;
        k
    }

    fn board_of(ui: &Ui) -> drover_core::Board {
        ui.board.blocking_read().clone()
    }

    fn pane(target: &str, window: &str) -> drover_core::remote_agents_shared::PaneInfo {
        drover_core::remote_agents_shared::PaneInfo {
            target: target.into(),
            pane_id: format!("%{}", window),
            session: "ra".into(),
            window: window.into(),
            command: "bash".into(),
            dead: false,
        }
    }

    #[test]
    fn the_line_edits_midline_and_sends_the_edited_text() {
        let (mut ui, cap) = ui_with_engine();
        let board = board_of(&ui);
        for ch in "echo worlg".chars() {
            handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
        }
        assert_eq!(ui.input.as_str(), "echo worlg");
        // ctrl+w kills the botched word back; the correction lands at the
        // cursor; ⏎ sends WHAT THE LINE SAYS, not a stale tail.
        handle_key(&mut ui, &board, ctrl('w')).unwrap();
        assert_eq!(ui.input.as_str(), "echo ", "the word died, the rest stands");
        for ch in "world".chars() {
            handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
        }
        assert_eq!(ui.input.as_str(), "echo world");
        handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
        assert_eq!(
            cap.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            ("echo world".to_string(), true, None),
            "the edited line went to the pane"
        );
        assert!(
            ui.input.as_str().is_empty(),
            "the line emptied for the next one"
        );
    }

    #[test]
    fn arrows_edit_a_line_with_text_and_browse_an_empty_one() {
        let (mut ui, _cap) = ui_with_engine();
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![direct_mode_tests::agent("local")];
        }
        ui.panes = vec![pane("ra:one.0", "0"), pane("ra:two.0", "2")];
        ui.select_pane(1);
        let board = board_of(&ui);
        // Empty line: ← browses panes (the documented verb).
        handle_key(&mut ui, &board, press(KeyCode::Left)).unwrap();
        assert_eq!(ui.pane_idx, 0, "empty line: ← switches the pane");
        // Type: now the line is being edited — ← moves the cursor, the
        // pane stays put.
        for ch in "ab".chars() {
            handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
        }
        handle_key(&mut ui, &board, press(KeyCode::Left)).unwrap();
        assert_eq!(ui.pane_idx, 0, "a line with text: ← does not switch");
        handle_key(&mut ui, &board, press(KeyCode::Char('X'))).unwrap();
        assert_eq!(ui.input.as_str(), "aXb", "the insert landed at the cursor");
        // esc clears; the browse verb returns.
        handle_key(&mut ui, &board, press(KeyCode::Esc)).unwrap();
        assert!(ui.input.as_str().is_empty(), "esc clears the line");
        handle_key(&mut ui, &board, press(KeyCode::Right)).unwrap();
        assert_eq!(ui.pane_idx, 1, "empty again: → browses panes");
    }

    #[test]
    fn up_down_switch_agents_only_on_an_empty_line() {
        let (mut ui, _cap) = ui_with_engine();
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![
                direct_mode_tests::agent("kkk"),
                direct_mode_tests::agent("drover"),
                direct_mode_tests::agent("local"),
            ];
        }
        let board = board_of(&ui);
        // Aimed at the middle agent: both directions have room.
        ui.select_agent(1);
        // Empty line: ↓ moves the agent (the documented verb).
        handle_key(&mut ui, &board, press(KeyCode::Down)).unwrap();
        assert_eq!(ui.agent_idx, 2, "empty line: ↓ picks the next agent");
        // Type: the line is being edited — ↑/↓ (shifted or not) belong to
        // it, not to the fleet. ONE arrow per assert: the old unguarded
        // code moved the agent on every single one of them.
        for ch in "draft852".chars() {
            handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
        }
        handle_key(&mut ui, &board, press(KeyCode::Down)).unwrap();
        assert_eq!(
            ui.agent_idx, 2,
            "a line with text: ↓ never switches the agent"
        );
        handle_key(&mut ui, &board, press(KeyCode::Up)).unwrap();
        assert_eq!(
            ui.agent_idx, 2,
            "a line with text: ↑ never switches the agent"
        );
        let mut shifted = KeyEvent::new(KeyCode::Down, KeyModifiers::SHIFT);
        shifted.kind = KeyEventKind::Press;
        handle_key(&mut ui, &board, shifted).unwrap();
        assert_eq!(
            ui.agent_idx, 2,
            "a shifted ↓ is the same no-op, not a fleet switch"
        );
        assert_eq!(
            ui.input.as_str(),
            "draft852",
            "the draft survives the vertical arrows"
        );
        // esc clears; the verbs return.
        handle_key(&mut ui, &board, press(KeyCode::Esc)).unwrap();
        handle_key(&mut ui, &board, press(KeyCode::Up)).unwrap();
        assert_eq!(ui.agent_idx, 1, "empty again: ↑ moves the agent");
    }

    /// The compose line walks its sent history (readline semantics): ↑
    /// recalls older sent entries, ↓ returns, ↓ past the newest hands the
    /// interrupted draft back — and the walk never moves the fleet (the
    /// 852 contract's other half).
    #[test]
    fn a_line_with_text_walks_its_sent_history_and_the_draft_comes_back() {
        let (mut ui, _cap) = ui_with_engine();
        let board = board_of(&ui);
        ui.select_agent(1);
        // Two lines were actually sent (the ring rides the send's own path).
        ui.hist.push("echo FIRST");
        ui.hist.push("echo SECOND");
        for ch in "echo DRAFT".chars() {
            handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
        }
        // ↑ parks the draft and recalls the newest sent line.
        handle_key(&mut ui, &board, press(KeyCode::Up)).unwrap();
        assert_eq!(ui.input.as_str(), "echo SECOND", "↑ recalls the newest");
        assert_eq!(ui.agent_idx, 1, "the walk never switches the agent (852)");
        handle_key(&mut ui, &board, press(KeyCode::Up)).unwrap();
        assert_eq!(ui.input.as_str(), "echo FIRST", "↑ walks to the older one");
        handle_key(&mut ui, &board, press(KeyCode::Up)).unwrap();
        assert_eq!(ui.input.as_str(), "echo FIRST", "the oldest stops the walk");
        // ↓ walks back…
        handle_key(&mut ui, &board, press(KeyCode::Down)).unwrap();
        assert_eq!(ui.input.as_str(), "echo SECOND", "↓ returns to the newer");
        // …and past the newest the draft comes back, ending the walk.
        handle_key(&mut ui, &board, press(KeyCode::Down)).unwrap();
        assert_eq!(
            ui.input.as_str(),
            "echo DRAFT",
            "↓ past the newest restores the interrupted draft"
        );
        // esc clears and ends the walk; the empty line's verbs return.
        handle_key(&mut ui, &board, press(KeyCode::Esc)).unwrap();
        assert!(ui.input.as_str().is_empty(), "esc clears the line");
        handle_key(&mut ui, &board, press(KeyCode::Up)).unwrap();
        assert_eq!(ui.agent_idx, 0, "empty again: ↑ is the fleet verb");
    }

    /// The ring rides the real send path (⏎), and an EMPTY ring leaves the
    /// draft alone — the old 852 no-op is what the operator still gets
    /// before the first send.
    #[test]
    fn the_send_feeds_the_history_and_an_empty_ring_leaves_the_draft_alone() {
        let (mut ui, cap) = ui_with_engine();
        let board = board_of(&ui);
        // The fixture's own agent (idx 0): a send needs a valid id.
        for ch in "echo DRAFT-ONLY".chars() {
            handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
        }
        // No history yet: ↑ keeps the draft (and never switches the agent).
        handle_key(&mut ui, &board, press(KeyCode::Up)).unwrap();
        assert_eq!(
            ui.input.as_str(),
            "echo DRAFT-ONLY",
            "an empty ring: the draft survives ↑ untouched"
        );
        assert_eq!(ui.agent_idx, 0, "an empty ring: no fleet switch either");
        // ⏎ sends — the line enters the ring.
        handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
        assert_eq!(
            cap.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            ("echo DRAFT-ONLY".to_string(), true, None),
            "the send went to the pane"
        );
        assert!(
            ui.input.as_str().is_empty(),
            "the line emptied for the next"
        );
        assert!(
            !ui.hist.is_empty(),
            "the sent line is recallable from now on"
        );
        // And it comes back: type a new draft, ↑ recalls the sent line.
        for ch in "echo two".chars() {
            handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
        }
        handle_key(&mut ui, &board, press(KeyCode::Up)).unwrap();
        assert_eq!(ui.input.as_str(), "echo DRAFT-ONLY", "↑ recalls the send");
    }

    /// A browse verb that cannot move switches nothing (wave 917, live
    /// find): ↑ at the top of the roster and ← at the first pane used to
    /// run the whole select anyway — the pane snapped to the first one,
    /// the screen cleared, the scroll reset, for an arrow that moved
    /// nothing. The ↓/→ end guards were already honest; every arm now
    /// matches them, and a REAL move still switches.
    #[test]
    fn a_browse_verb_that_cannot_move_switches_nothing() {
        let (mut ui, _cap) = ui_with_engine();
        let board = board_of(&ui);
        ui.panes = vec![pane("ra:one.0", "0"), pane("ra:two.0", "2")];
        ui.select_pane(0);
        ui.screen = "the last screen we had".into();
        ui.scroll = 7;
        // ↑ at the top agent (the fixture roster is one): the pane keeps
        // its aim, the screen and the scroll keep their place.
        handle_key(&mut ui, &board, press(KeyCode::Up)).unwrap();
        assert_eq!(ui.agent_idx, 0, "the top agent has no ↑ to take");
        assert_eq!(ui.pane_idx, 0, "the pane did NOT snap to the first");
        assert_eq!(
            ui.pane().as_ref().map(|p| p.target.as_str()),
            Some("ra:one.0"),
            "the aim stayed on the pane the operator read"
        );
        assert_eq!(ui.scroll, 7, "↑ that cannot move keeps the scroll");
        assert_eq!(
            ui.screen, "the last screen we had",
            "↑ that cannot move does not clear the screen"
        );
        // ← at the first pane: the same honesty.
        handle_key(&mut ui, &board, press(KeyCode::Left)).unwrap();
        assert_eq!(ui.pane_idx, 0, "← past the first pane stays put");
        assert_eq!(ui.scroll, 7, "← that cannot move keeps the scroll");
        assert_eq!(
            ui.screen, "the last screen we had",
            "← that cannot move does not clear the screen"
        );
        // A REAL → still switches: the screen clears (the switch's own
        // semantics — the fresh pane's text must not sit under this one).
        handle_key(&mut ui, &board, press(KeyCode::Right)).unwrap();
        assert_eq!(ui.pane_idx, 1, "a real → moves to the next pane");
        assert!(
            ui.screen.is_empty(),
            "a real switch clears for the new pane"
        );
        // → at the LAST pane: the honest no-op — and the scroll/screen it
        // regains stay untouched.
        ui.screen = "the last screen we had".into();
        ui.scroll = 7;
        handle_key(&mut ui, &board, press(KeyCode::Right)).unwrap();
        assert_eq!(ui.pane_idx, 1, "the last pane has no → to take");
        assert_eq!(ui.scroll, 7);
        assert_eq!(ui.screen, "the last screen we had");
        // ↓ at the last agent (the fixture roster is one): the same.
        handle_key(&mut ui, &board, press(KeyCode::Down)).unwrap();
        assert_eq!(ui.agent_idx, 0);
        assert_eq!(ui.screen, "the last screen we had");
        // And a real ↑ agent move still switches (two agents on the board).
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![
                direct_mode_tests::agent("local"),
                direct_mode_tests::agent("van"),
            ];
        }
        ui.select_agent(1);
        handle_key(&mut ui, &board, press(KeyCode::Up)).unwrap();
        assert_eq!(ui.agent_idx, 0, "a real ↑ still moves to the older agent");
    }

    #[test]
    fn ctrl_u_kills_to_start_and_the_empty_line_scrolls_again() {
        let (mut ui, _cap) = ui_with_engine();
        let board = board_of(&ui);
        for ch in "hello world".chars() {
            handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
        }
        // The cursor rides at the end: ctrl+u kills the WHOLE line.
        handle_key(&mut ui, &board, ctrl('u')).unwrap();
        assert!(
            ui.input.as_str().is_empty(),
            "ctrl+u with text kills to the start"
        );
        // Mid-line: type again, Home, one insert — the cursor sits after
        // it, ctrl+u kills from the start TO the cursor (not beyond).
        for ch in "world".chars() {
            handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
        }
        handle_key(&mut ui, &board, ctrl('a')).unwrap();
        handle_key(&mut ui, &board, press(KeyCode::Char('X'))).unwrap();
        assert_eq!(ui.input.as_str(), "Xworld", "ctrl+a went home");
        handle_key(&mut ui, &board, ctrl('u')).unwrap();
        assert_eq!(ui.input.as_str(), "world", "ctrl+u killed to the cursor");
        // The empty line returns ctrl+u to its documented half-page scroll.
        ui.input.clear();
        ui.screen = (1..=30)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        ui.screen_h = 10;
        let before = ui.scroll;
        assert_eq!(before, 0, "precondition: live");
        handle_key(&mut ui, &board, ctrl('u')).unwrap();
        assert!(
            ui.scroll > before,
            "empty line: ctrl+u scrolls again (the editing regime ends with the text)"
        );
    }

    /// THE honesty pin of the render: however long the line grows, the
    /// `→ target` keeps its place (the old render clipped it away — a long
    /// prompt hid WHERE the line goes), and the bar-cursor stays visible.
    #[test]
    fn a_long_line_keeps_the_target_and_the_cursor_visible() {
        let long = "x".repeat(200);
        let editor = crate::text_editor::TextEditor::new(&long, false);
        let hint = "   ⏎ send · esc clear · ctrl+t direct · PgUp scroll";
        // The cursor sits at the END of a 200-char line: the viewport
        // follows it (the tail is visible, not the head).
        let spans = crate::screen::compose_input_spans(&editor, "→ ra:one.0", hint, 120);
        let text: String = spans.iter().map(|s| s.content.clone()).collect();
        assert!(
            text.contains("→ ra:one.0"),
            "the target survives a long line: {text}"
        );
        assert!(text.contains(hint), "the hints survive: {text}");
        assert!(
            text.contains('…'),
            "the viewport says it is a window: {text}"
        );
        assert!(
            !text.contains(&long),
            "the whole 200 chars cannot render — the window is honest: {text}"
        );
        // The cursor rides AT the end (the bar between the visible tail
        // and the target — the target keeps its column).
        assert!(
            text.contains("▍ → ra:one.0   ⏎ send"),
            "the bar sits between the tail and the target: {text}"
        );
        // Home: the cursor at 0 — the window follows BACK (the head shows,
        // the bar right after the prefix).
        let mut home = editor.clone();
        home.handle_key(&KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
        let spans = crate::screen::compose_input_spans(&home, "→ ra:one.0", hint, 120);
        let text: String = spans.iter().map(|s| s.content.clone()).collect();
        assert!(
            text.starts_with("input ▏ ▍xxx"),
            "Home: the bar lands right after the prefix: {text}"
        );
    }

    /// The same budget honesty on a CYRILLIC line (wave 846, found live):
    /// bytes paint double on cyrillic — the 813 class — and the only pin
    /// of this compositer rode an ASCII line, so a half-cut tail or an
    /// overflowing budget would have passed it. The painted spans must
    /// hold the line's width in COLUMNS (prefix + window + caret + target
    /// + hints), with the caret and the target visible.
    #[test]
    fn a_long_cyrillic_line_holds_the_budget_in_columns() {
        let long = "кириллический-промпт-".repeat(12); // 252 chars, 504 bytes
        let editor = crate::text_editor::TextEditor::new(&long, false);
        let hint = "   ⏎ send · esc clear · ctrl+t direct · PgUp scroll";
        let width: u16 = 150;
        let spans = crate::screen::compose_input_spans(&editor, "→ ra:one.0", hint, width);
        let used: usize = spans.iter().map(|s| s.width()).sum();
        assert!(
            usize::from(width) >= used,
            "the painted line holds the width budget: {used} > {width}"
        );
        let text: String = spans.iter().map(|s| s.content.clone()).collect();
        assert!(text.contains('…'), "the window says it is a window: {text}");
        assert!(text.contains("▍"), "the caret is painted: {text}");
        assert!(
            text.contains("→ ra:one.0"),
            "the target survives a long cyrillic line: {text}"
        );
        // The tail to the caret is the REAL text tail (the window follows
        // the caret): the last chars before the caret are the prompt's
        // last chars, not a byte-cut half-glyph.
        let caret = text.find('▍').expect("caret present");
        let tail = text[..caret].chars().rev().take(3).collect::<String>();
        assert_eq!(
            tail.chars().rev().collect::<String>(),
            "пт-",
            "the visible tail ends on the true text (char-boundary cut): …{tail}"
        );
    }
}

#[cfg(test)]
mod display_budget_tests {
    use super::*;

    /// Full-console draw (toasts are the LAST layer of render()).
    fn draw(ui: &mut Ui, w: u16, h: u16) -> String {
        let backend = ratatui::backend::TestBackend::new(w, h);
        let mut term = ratatui::Terminal::new(backend).unwrap();
        term.draw(|f| render(f, &Board::default(), ui)).unwrap();
        let buf = term.backend().buffer();
        (0..h)
            .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// THE wave-873 toast pin (the last char-counted height joins the
    /// column contract): a wide-glyph toast wraps TWICE the display rows
    /// its char count claims, and the old char estimate clipped the box —
    /// the tail row (the operator's next action) was invisible. The
    /// estimate counts columns now: an unspaced 128-column toast paints
    /// its third row IN FRAME.
    #[test]
    fn a_wide_glyph_toast_boxes_its_whole_wrap() {
        let (mut ui, _cap) = direct_mode_tests::ui_with_engine();
        // "!! w873 " (8 cols) + 58 CJK (116) + "TAIL" (4) = 128 columns,
        // 70 chars — the char estimate said 2 rows, the paint wants 3.
        toast(&mut ui, format!("!! w873 {}TAIL", "中".repeat(58)), true);
        let s = draw(&mut ui, 150, 44);
        // TAIL paints only if the box grew a third row: under the old
        // char estimate (70 chars → 2 rows) the tail row never painted.
        // (TestBackend interleaves spaces between wide glyphs.)
        assert!(
            s.contains("TAIL"),
            "the wide-glyph toast's tail row stays in frame (the box counts columns): {s}"
        );
    }

    /// THE wave-873 live find, pinned at the pure layer: `!! ` + a
    /// 111-column name word + ` needs you — [2] then y` paints FOUR rows —
    /// `!!` holds row 1 alone (the wide word hard-breaks after it, the
    /// greedy boundary wastes the row) — and the div-ceil estimate said 3.
    /// The counter ports the paint's own math: exact, not approximate.
    #[test]
    fn wrapped_rows_counts_the_greedy_word_boundaries_exactly() {
        let name = "测试工作流名字很长".repeat(6); // 54 glyphs = 108 cols
        let text = format!("!! {name}-r5 needs you — [2] then y"); // 137 cols
        assert_eq!(
            wrapped_rows(&text, 60),
            4,
            "greedy rows: !! | 30 glyphs | 24+r5+needs | you…y"
        );
        // The unspaced wide run hard-breaks at exact 60s: 130 cols → 3.
        assert_eq!(wrapped_rows(&format!("{}TAIL", "中".repeat(63)), 60), 3);
        // Plain ASCII under the limit is one row; empty is one row.
        assert_eq!(wrapped_rows("no pane to kill — ctrl+p starts one", 60), 1);
        assert_eq!(wrapped_rows("", 60), 1);
        // The div-ceil approximation lied exactly here (137/60 = 3 < 4).
        assert_ne!(text.chars().count().div_ceil(60), wrapped_rows(&text, 60));
    }

    /// The live find itself, at the render layer: `!! <111-col name>
    /// needs you — [2] then y` — greedy wrap paints FOUR rows (`!!` holds
    /// row 1 alone) and the box must admit all four: the operator's next
    /// action (`then y`) is the LAST row. The char estimate said 2 rows,
    /// the width div-ceil said 3 — both clipped it.
    #[test]
    fn the_needs_you_toasts_fourth_row_stays_in_frame() {
        let (mut ui, _cap) = direct_mode_tests::ui_with_engine();
        let name = "测试工作流名字很长".repeat(6);
        toast(
            &mut ui,
            format!("!! {name}-r5 needs you — [2] then y"),
            true,
        );
        let s = draw(&mut ui, 150, 44);
        assert!(
            s.contains("then y"),
            "the toast's LAST row (the operator's verb) stays in frame: {s}"
        );
    }

    /// The toast box still clamps to the body: a toast wider than the
    /// whole terminal paints what fits, never panics.
    #[test]
    fn a_toast_wider_than_the_terminal_clamps_to_the_body() {
        let (mut ui, _cap) = direct_mode_tests::ui_with_engine();
        toast(&mut ui, "中".repeat(120), true); // 240 columns on a 150-wide terminal
        let s = draw(&mut ui, 150, 44);
        assert!(s.contains("中 中 中"), "the clamped toast paints: {s}");
    }
}
