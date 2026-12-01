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
//!   m model · K key · d re-scan.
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
    widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap},
};
use std::sync::Arc;
use tokio::sync::mpsc;

use crate::agent_state::{self, AgentState};
use crate::copy_mode::{self, CopyKey, CopyState, Pos};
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
) -> Result<()> {
    std::thread::Builder::new()
        .name("drover-console".into())
        .spawn(move || {
            let mut terminal = ratatui::init();
            // Mouse: click a host / a workflow row, wheel to scroll. Capture
            // is best-effort — a dumb terminal must not break the console.
            let _ = crossterm::execute!(std::io::stdout(), crossterm::event::EnableMouseCapture);
            let result = app(&mut terminal, board, store, wake, req, cfg);
            let _ = crossterm::execute!(std::io::stdout(), crossterm::event::DisableMouseCapture);
            ratatui::restore();
            match result {
                Err(ref e) if is_quit(e) => Ok(()),
                other => other,
            }
        })
        .expect("spawn console thread")
        .join()
        .map_err(|_| anyhow!("console thread panicked"))
        .and_then(|r| r)
}

const QUIT: &str = "__drover_quit__";
fn is_quit(e: &anyhow::Error) -> bool {
    e.to_string().contains(QUIT)
}

/// Reply bound for BACKGROUND wire reads (the 1 Hz pane/screen peeks, pane
/// lists). A live host answers a PaneRead in well under a second, even over
/// the relay; a host that went silent (roster entry alive, host gone) costs
/// the console thread THIS much per call — never the full 30 s reply bound
/// serially per pane (the wave-21 console freeze).
const BG_CMD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);
/// How long the manual re-scan (`d`) waits before toasting "still running".
/// The engine runs the scan at its own pace (two wire commands, up to a
/// minute each on a dead host) and writes the board directly — the console
/// parks at most this long, an unbounded wait is the same freeze class.
const RESCAN_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// The Info modal's visible body lines (the help is longer — it scrolls).
pub(crate) const INFO_VISIBLE: usize = 18;

/// The F1 help text (an Info modal).
const HELP: &str = "\
drover — the console

[1] screen    the agent wrapper: live terminal, type + ⏎ sends into it
              ↑/↓ pick agent · ←/→ pick pane · ctrl+p start · ctrl+k kill
              agent state per pane (read off its screen, 1 Hz):
                ● working · ◐ waiting (asks you) · ✓ idle · ✝ dead
              PgUp/PgDn scroll back · ctrl+u / ctrl+d half page
              ctrl+e (or End) snap to live · typing while scrolled returns
              ctrl+t DIRECT: every key goes to the agent — Tab completion,
                arrows, ctrl+c, Esc (ctrl+t again to compose, ctrl+q quits)
              ctrl+y / F2 copy mode: hjkl move · w/b/e words · 0/$ line
                ends · v select · V whole lines · shift+arrows extend ·
                PgUp/PgDn · g/G · / search (type, ⏎ jump, n/N repeat, ⌕ i/n
                in the footer, every match underlined on screen) ·
                y yank (OSC52) · esc exit

[2] workflows  the board (grouped NEEDS YOU / running / waiting / ended)
              j/k move · PgUp/PgDn page · y approve · x cancel · a arm ·
              R re-arm an ENDED workflow (pre-fills the arm form) ·
              s message — the form refuses an empty payload/to (an empty
              prompt would waste an agent run) · ⏎ details
              t transcript of the fired task (full output, scroll,
                ←/→ hscroll long lines, esc)
              / live filter (type to narrow by name/agent/note, Enter keeps,
              esc clears) · N of M in the header
              a → arm form: ctrl+n jumps to the gate row
              (after R re-arm: one press lands on the gate)
              src row (p) = pick LIVE tasks — starts on dst,
              Tab cycles all command-capable hosts
              ⏎ toggle · g merge into the workflow · esc cancel ·
              or type agent:task pairs free; malformed tokens (no ':') are
              dropped WITH a warning toast, never silently
              verify on = the host the verify command runs on
              (empty = dst — the CLI's --verify-on)
              wake in = seconds to the fire deadline even unmet
              (empty = no timer — the CLI's --wake-in)

[3] hosts     the fleet as a tree — auto-scanned at startup:
              ▸ host → its CLIs → the panes running each CLI
              (● working · ◐ waiting · ✓ idle · ✝ dead on pane rows)
              j/k move · ←/→ (or space) fold/unfold · click opens a branch
              ⏎ on a host = dialogs (pick → resume) · on a CLI = its model
              ⏎ on a pane = jump to it · / search history · K key · d re-scan
              a CLI with many panes caps them (8) + … N more · ⏎ show all row

ctrl+k        command palette (workflows & hosts — the management views):
              type to filter · ↑↓/j/k pick · ⏎ run · esc close. The agent's
              own terminal ([1] screen) keeps its keys — ctrl+k is still
              kill-pane there.

F3 event journal (from any view): what the engine/peer observed — the
              connection, hosts joining/leaving, task transitions, auto-scans,
              and each workflow's lifecycle (fired → task on the host, ended
              <ending>, stalled). Live: follows events while the modal is open.
              Type to filter by host or text · j/k move · ←/→ hscroll ·
              PgUp/PgDn page · g/G top/end · esc close.

views:       Tab cycles from anywhere · 1/2/3 jump in the list views
             (in [1] screen digits type into the pane — it's a keyboard)
mouse:       click a host / a workflow / needs-you · wheel scrolls
notify:      NEEDS YOU also emits a terminal notification (OSC 9 + BEL
             fallback, once per transition); [ui] notify = osc9|bell|off
             in <config-dir>/config.toml
F4 ui settings (from any view): the resolved [ui] values — config file,
             the log file (engine diagnostics live there), notify /
             scrollback / poll rate, and the flags that override.
             [ui] keys: notify · scrollback · poll_ms; CLI: --scrollback-lines
             and --poll-ms win over the file.
M inbox (any list view): the envelopes `s` sent — state marks, reply
             previews, the selected envelope's payload + reply below.
             y yanks the reply (or payload) via OSC52.
             / filters (host/topic/reply text), Enter keeps, esc closes.
  ⏎ in the inbox: the envelope full-screen — y yanks there too, esc
             returns to YOUR row (the filter and the place ride along).
forms: real text inputs — ctrl+u clears left, ctrl+k clears right,
             ctrl+y yank, ctrl+a/ctrl+e home/end (handy after R re-arm).
ctrl+q quits from anywhere; esc backs out of anything.";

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
pub fn state_color(s: AgentState) -> Color {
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
enum View {
    Screen,
    Workflows,
    Hosts,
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
        /// Index into CLI_TEMPLATES (detected for this host).
        cli_idx: usize,
    },
    /// Arm a workflow (name, dst, prompt, verify, gate, src). The dst field
    /// has a hint from the roster (Fleet agents — press ↑↓ in it to pick);
    /// the src row's `p` opens the live-task picker — it starts on dst and
    /// Tab cycles every command-capable host (P3 #10/37).
    ArmForm(ArmFormData),
    /// P3 #10/37: pick the workflow's sources from ANY command-capable host
    /// (starts on dst; Tab cycles), the tasks'
    /// (`task_list` over the wire, same shape as DialogPicker). ⏎ toggles a
    /// task, `g` returns with the picks merged into the form, Esc returns
    /// unchanged — the form is carried, never dropped (a closed picker can
    /// not eat keys; guard test esc_on_src_picker_returns_to_the_arm_form).
    SrcPicker(SrcPickerState),

    /// Send a message into a WORKING agent's context.
    SendForm {
        field: usize,
        to: TextEditor,
        topic: TextEditor,
        payload: TextEditor,
    },
    /// Set the model of (agent, kind): pick from the CLI's LIVE model list
    /// (`opencode models`), not type blind. Empty list = free-text fallback.
    /// BACKLOG #15: `job: Some(_)` = the list is still loading on a detached
    /// worker (the two wire reads used to park the console up to 60 s on a
    /// silent host); `drain_jobs` fills it when the reply lands.
    ModelPicker {
        agent: String,
        kind: AgentKind,
        models: Vec<String>,
        current: Option<String>,
        cursor: usize,
        job: Option<u64>,
    },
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
    /// scan — SessionList over the wire): pick one to resume.
    DialogPicker {
        agent: String,
        sessions: Vec<drover_core::remote_agents_shared::SessionMeta>,
        active: Vec<String>,
        cursor: usize,
    },
    /// Continue one existing dialog on its own host (SessionResume — the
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
    /// Ranked hits of a history search; ⏎ opens the cited context window.
    SearchHits {
        agent: String,
        hits: Vec<drover_core::remote_agents_shared::SessionSearchHit>,
        cursor: usize,
    },
    /// A windowed transcript around one hit; Esc goes back to the hits.
    TranscriptView {
        agent: String,
        hits: Vec<drover_core::remote_agents_shared::SessionSearchHit>,
        cursor: usize,
        messages: Vec<drover_core::remote_agents_shared::SessionMessage>,
    },
    /// Yes/no confirm.
    Confirm {
        question: String,
        then_do: Box<Action>,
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
        /// The loading job this modal waits on, if any.
        job: Option<u64>,
    },
    /// The console's inbox (P2 parity): the envelopes `s` sent — state
    /// marks, the reply previews, ⏎ opens the full detail of the selection.
    /// Data rides the board (`publish` copies the store) — no wire.
    Inbox {
        /// The envelopes, newest first.
        mail: Vec<drover_core::envelope::Envelope>,
        /// The row under the cursor.
        cursor: usize,
        /// Type-to-filter (the journal's pattern): host/topic/reply text.
        query: String,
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
        /// The inbox row the reader came from — esc returns to it (the
        /// place, not the top of the list).
        row: usize,
        /// The inbox filter as it was — esc restores the view as left.
        query: String,
    },
    /// P2 #5 command palette (`ctrl+k`, workflows+hosts views): a
    /// context-aware, type-to-filter menu of the view's commands. Each item
    /// maps to the SAME key the view handler implements, so ⏎ on an item just
    /// clears the modal and re-routes that key (`handle_key`) — discovery
    /// without reimplementing any action.
    Palette {
        /// The full command list for the view the palette was opened in.
        items: Vec<Cmd>,
        /// The filter the user types ("N of M" shown).
        query: String,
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
        /// The filter the user types (against host + line).
        query: String,
        /// Index into the FILTERED (visible) list.
        cursor: usize,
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
/// its result — a closed modal is never resurrected.
enum JobDone {
    /// The `m` model picker's payload: the current model + the live list.
    /// `err` = the `inspect` probe never answered (silent host) — toast and
    /// close; the free-text fallback is for a host that IS there.
    Models {
        job: u64,
        current: Option<String>,
        list: Vec<String>,
        err: Option<String>,
    },
    /// The `t` transcript payload. `Ok(None)` = the task vanished on the
    /// host (restarted?); `Err` = the wire call failed.
    Task {
        job: u64,
        task:
            std::result::Result<Option<drover_core::remote_agents_shared::AutonomousTask>, String>,
    },
}

/// Job ids are globally unique: a stale drain result can never match a newer
/// modal opened for the same verb (m → esc → m must not fill the new picker
/// with the old host's list).
fn next_job_id() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1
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
}

/// Pane CLI templates: what a "wrap an agent" pane runs. The first that
/// resolves on the host wins (checked per host at modal open).
const CLI_TEMPLATES: &[(&str, &str)] = &[
    ("shell", ""), // plain bash — you type the rest
    ("opencode", "opencode"),
    ("claude", "claude"),
    ("codex", "codex"),
];

/// Which templates actually exist on `agent` (by PATH probe through the wire).
fn detect_cli_templates(cmd: &models::ReqCmd<'_>, agent: &str) -> Vec<usize> {
    use drover_core::models::Cmd;
    let probe = CLI_TEMPLATES
        .iter()
        .enumerate()
        .skip(1) // shell always offered
        .map(|(i, (_, bin))| format!("command -v {bin} >/dev/null 2>&1 && echo yes_{i}"))
        .collect::<Vec<_>>()
        .join("; ");
    let mut out = vec![0usize];
    if let Ok(drover_core::remote_agents_shared::CommandResult::Exec { stdout, .. }) = cmd.run(
        agent,
        drover_core::remote_agents_shared::Command::Exec {
            command: format!("{{ {probe}; }} 2>/dev/null"),
            timeout_ms: Some(10_000),
            cwd: None,
        },
    ) {
        for (i, _) in CLI_TEMPLATES.iter().enumerate().skip(1) {
            if stdout.contains(&format!("yes_{i}")) {
                out.push(i);
            }
        }
    }
    out
}

#[derive(Debug, Clone)]
pub(crate) enum Action {
    KillPane { agent: String, target: String },
    CancelWorkflow { id: String },
}

// === toasts ===============================================================

#[derive(Debug, Clone)]
struct Toast {
    text: String,
    added: std::time::Instant,
    err: bool,
}

impl Toast {
    fn age(&self) -> std::time::Duration {
        self.added.elapsed()
    }
}

// === UI state =============================================================

#[derive(Clone, Debug)]
enum Detail {
    Workflow(String),
}

struct Ui {
    board: SharedBoard,
    store: Arc<Store>,
    /// The console's OWN tmux session, when it runs inside one. Panes of
    /// this session are the console's own pty — offering them turns a
    /// compose ⏎ into a mirror loop (text lands back in the console,
    /// wave 31). `None` = not in tmux (or detection failed): filter no-op.
    own_session: Option<String>,
    wake: mpsc::Sender<()>,
    /// Wire-command channel into the engine's live peer.
    req: mpsc::Sender<UiRequest>,
    /// Async user-verb jobs (BACKLOG #15): workers spawned for modal-opening
    /// verbs (`m`, `t`) send their results here; the app loop drains
    /// `jobs` every frame and fills the modal that started the job.
    job_tx: std::sync::mpsc::Sender<JobDone>,
    /// The receiving half of the job channel — owned by the console thread.
    jobs: std::sync::mpsc::Receiver<JobDone>,

    view: View,
    /// Sidebar agent selection (index into board.agents).
    agent_idx: usize,
    /// Panes of the selected agent (from `pane_list`).
    panes: Vec<drover_core::remote_agents_shared::PaneInfo>,
    pane_idx: usize,
    /// Last pane screen (from `pane_read`), rendered as-is.
    screen: String,
    /// Lines scrolled UP from the live bottom (0 = follow the agent).
    scroll: u16,
    /// Screen viewport height in lines, set by the renderer — PageUp and the
    /// scrollbar need it, and the renderer is the only one that knows it.
    screen_h: u16,
    /// Scrollback lines the last `pane_read` asked for (0 = visible only).
    history: u32,
    /// Composing input line (sent into the pane on ⏎).
    input: String,
    /// Direct mode: every key goes to the pane (Tab completion, arrows,
    /// ctrl+c, Esc) instead of composing a local line. Protocol: the pure
    /// mapping lives in `keys.rs`; this flag only says "we are in it".
    direct: bool,
    /// Printable keys typed in direct mode, coalesced into one send.
    direct_buf: String,
    /// Tick counter for the screen poll (every ~1 s).
    ticks: u32,

    wf_idx: usize,
    /// P2 #6 live filter on the workflows board (`/` to type, Esc to clear).
    wf_filter: crate::wf_filter::WfFilter,
    model_idx: usize,
    /// Last seen workflow states — the console turns transitions into
    /// toasts (a workflow that needs you or ends must not go unnoticed).
    seen_wf: std::collections::HashMap<String, String>,
    /// The envelope states already toasted (the mail lifecycle, once per
    /// transition — the needs-you pattern).
    seen_env: std::collections::HashMap<String, String>,
    /// Rectangles of the last frame, for the mouse hit-testing.
    hit: Hit,
    /// Map from workflow index to board item index (group headers are items).
    wf_item_of: Vec<usize>,
    /// Hosts view: the tree row under the cursor.
    tree_idx: usize,
    /// First tree row painted (manual windowing → click mapping stays exact).
    tree_offset: usize,
    /// Open tree branches ("host:<id>" / "cli:<id>:<label>").
    expanded: std::collections::HashSet<String>,

    /// Per-pane activity (P1.2): last seen screen + detected state,
    /// keyed `agent\0target`. Fed by `refresh_screen` + `peek_panes`.
    pane_activity: std::collections::HashMap<String, PaneActivity>,
    /// Copy mode (P1.1): read-only cursor + selection over `screen`;
    /// keyboard is routed here while `Some`; screen re-reads are paused.
    copy: Option<CopyState>,
    /// Copy search (P1.1 dobor): the `/` prompt buffer while editing.
    copy_search: Option<String>,
    /// Last committed search query — what `n`/`N` repeat.
    copy_last: Option<String>,
    /// Where the last search jump landed: (0-based index, total matches) for
    /// the footer `⌕ i/n`. Computed at jump time (copy mode pauses screen
    /// re-reads, so the lines cannot drift under a live indicator).
    copy_hit: Option<(usize, usize)>,
    modal: Option<Modal>,
    detail: Option<Detail>,
    toasts: Vec<Toast>,

    /// P1.3 terminal notifications on NEEDS YOU transitions.
    notify_mode: crate::notify::NotifyMode,
    /// P3 #11: resolved `[ui]` settings (config.toml + CLI overrides) — the
    /// F4 settings modal shows the effective values and their source.
    cfg: drover_core::config::UiConfig,
    /// Effective scrollback lines (from `cfg`): how far back a scrolled read
    /// may reach. Copied in so the hot loop never re-reads the config.
    scrollback: u32,
    /// Screen refresh cadence in TICKS (derived from `cfg.poll_ms`): how
    /// often the no-key loop re-reads the agent screen.
    poll_ticks: u32,
    /// Detected terminal capabilities (OSC 9 / tmux passthrough).
    term_caps: crate::notify::TermCaps,
    /// Last seen states for notification edge detection (id → state),
    /// `None` = first snapshot (seed only). Independent of toast seeding.
    notif_prev: Option<crate::notify::SeenStates>,
}

/// Last frame's interactive areas, so a mouse click can be mapped back to
/// "that agent" / "that pane" / "that workflow" (herdr-style directness).
#[derive(Debug, Default, Clone, Copy)]
struct Hit {
    agents: Rect,
    needs: Rect,
    panes: Rect,
    screen: Rect,
    wf_list: Rect,
}

impl Hit {
    fn has(&self, r: Rect, col: u16, row: u16) -> bool {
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

impl Ui {
    fn agents(&self) -> Vec<drover_core::AgentInfo> {
        self.board.blocking_read().agents.clone()
    }
    fn agent(&self) -> Option<drover_core::AgentInfo> {
        self.agents().get(self.agent_idx).cloned()
    }
    fn agent_name(&self) -> String {
        self.agent().map(|a| a.name).unwrap_or_default()
    }
    fn pane(&self) -> Option<drover_core::remote_agents_shared::PaneInfo> {
        self.panes.get(self.pane_idx).cloned()
    }
    /// Detected state of a pane (P1.2), if we have seen its screen.
    fn pane_state(&self, agent: &str, target: &str) -> Option<AgentState> {
        if target.is_empty() {
            return None;
        }
        self.pane_activity
            .get(&pane_key(agent, target))
            .map(|a| a.state)
    }
    /// Record a freshly read screen for a pane and re-detect its state.
    fn note_pane_text(&mut self, agent: &str, target: &str, command: &str, text: &str, dead: bool) {
        let key = pane_key(agent, target);
        let changed = self
            .pane_activity
            .get(&key)
            .map(|a| a.last_text != text)
            .unwrap_or(false);
        let state = agent_state::detect_active(text, command, dead, changed);
        self.pane_activity.insert(
            key,
            PaneActivity {
                state,
                last_text: text.to_string(),
            },
        );
    }
    /// 1 Hz peek at every pane of the selected agent (not just the visible
    /// one), so `● working / ◐ waiting / ✓ idle` is honest across the strip
    /// and the tree. Same wired `PaneRead` as the screen view, through
    /// `Ui::cmd_bg` (send-only peers fail fast; every call is time-bounded).
    /// PACED: one pass touches at most [`Self::PEEK_PER_TICK`] panes,
    /// round-robin from `ticks` — a silent host costs the console at most
    /// `PEEK_PER_TICK × BG_CMD_TIMEOUT` per pass (it used to sweep every
    /// pane serially at the full 30 s bound each: minutes of frozen UI,
    /// wave 21).
    const PEEK_PER_TICK: usize = 2;

    fn peek_panes(&mut self) {
        let name = self.agent_name();
        if name.is_empty() {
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
            if let Ok(drover_core::remote_agents_shared::CommandResult::PaneText { text }) = self
                .cmd_bg(
                    &name,
                    drover_core::remote_agents_shared::Command::PaneRead {
                        target: p.target.clone(),
                        history: 0,
                    },
                )
            {
                self.note_pane_text(&name, &p.target, &p.command, &text, p.dead);
            }
            peeked += 1;
        }
    }
    /// A host that accepts no commands never answers a wire call, so waiting
    /// would freeze the console for the reply bound. Fail fast instead:
    /// selecting such a host is a no-op, not a hang. Found live: clicking
    /// drover in the sidebar deadlocked the UI for a minute.
    fn send_only_check(&self, agent: &str) -> Result<()> {
        if let Some(a) = self
            .agents()
            .into_iter()
            .find(|a| a.name == agent || a.id == agent)
        {
            if !a.accepts_commands {
                return Err(anyhow!("{} is send-only (it runs nothing)", a.name));
            }
        }
        Ok(())
    }
    /// Issue one wire command and await its reply (bounded, user-initiated:
    /// a modal opening, a transcript, a pane start — the 30 s
    /// [`drover_core::models::CMD_REPLY_TIMEOUT`]).
    fn cmd(
        &self,
        agent: &str,
        cmd: drover_core::remote_agents_shared::Command,
    ) -> Result<drover_core::remote_agents_shared::CommandResult> {
        self.send_only_check(agent)?;
        use drover_core::models::Cmd;
        models::ReqCmd(&self.req).run(agent, cmd)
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
    fn cmd_bg(
        &self,
        agent: &str,
        cmd: drover_core::remote_agents_shared::Command,
    ) -> Result<drover_core::remote_agents_shared::CommandResult> {
        self.send_only_check(agent)?;
        models::run_bounded(&self.req, agent, cmd, BG_CMD_TIMEOUT)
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
                JobDone::Task { job, task } => self.fill_task(job, task),
            }
        }
    }

    /// Fill the open model picker from its job. The picker that started the
    /// job upgrades; anything else (esc'd, swapped, a NEWER picker) drops the
    /// result.
    fn fill_models(
        &mut self,
        job: u64,
        current: Option<String>,
        list: Vec<String>,
        err: Option<String>,
    ) {
        let Some(Modal::ModelPicker {
            job: j,
            agent,
            kind,
            ..
        }) = self.modal.clone()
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
                value: TextEditor::from(current.as_deref().unwrap_or("")),
            });
        } else {
            let cursor = current
                .as_ref()
                .and_then(|c| list.iter().position(|m| m == c))
                .unwrap_or(0);
            self.modal = Some(Modal::ModelPicker {
                agent,
                kind,
                job: None,
                models: list,
                current,
                cursor,
            });
        }
    }

    /// Fill the open task transcript from its job: the task, a "task not
    /// found" toast, or the wire error — only for the modal that started it.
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
                    job: None,
                });
            }
            Ok(None) => {
                self.modal = None;
                toast(
                    self,
                    format!("task not found on {agent} (host restarted?)"),
                    true,
                );
            }
            Err(e) => {
                self.modal = None;
                toast(self, format!("transcript: {e}"), true);
            }
        }
    }
    /// Select an agent by index: rebinds panes/screen, always back to live.
    fn select_agent(&mut self, idx: usize) {
        // Direct mode is bound to the pane you aimed at: flush what was typed
        // into it, then leave the mode before the target changes.
        self.flush_direct();
        self.direct = false;
        self.agent_idx = idx;
        self.copy = None; // copy mode pins a snapshot; a new pane isn't it
        self.scroll = 0;
        self.history = 0;
        self.pane_idx = 0;
        self.refresh_panes();
        self.refresh_screen();
    }

    /// Select a pane of the current agent: new screen, back to live.
    fn select_pane(&mut self, idx: usize) {
        self.flush_direct();
        self.direct = false;
        self.pane_idx = idx;
        self.copy = None; // copy mode pins a snapshot; a new pane isn't it
        self.scroll = 0;
        self.history = 0;
        self.screen.clear();
        self.refresh_screen();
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
        // needs_human — once per transition; pure edge detection in notify.rs.
        let cur_views: Vec<crate::notify::WfSnapshot> = b
            .workflows
            .iter()
            .map(|w| crate::notify::WfSnapshot {
                id: &w.id,
                name: &w.name,
                state: &w.state,
            })
            .collect();
        let edges = crate::notify::needs_you_transitions(self.notif_prev.as_ref(), &cur_views);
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
                    events.push((format!("!! {} needs you — [2] then y", w.name), true));
                }
                continue;
            };
            if *prev == w.state {
                continue;
            }
            if w.is_needs_human() {
                events.push((format!("!! {} needs you — [2] then y", w.name), true));
            } else if let Some(state) = w.state_of() {
                match state {
                    WfState::Ended { ending } => {
                        let ok = matches!(ending, drover_core::workflow::Ending::Done);
                        events.push((format!("{} ended: {}", w.name, ending.as_str()), !ok));
                    }
                    WfState::Verifying => {
                        events.push((format!("{} fired → verifying", w.name), false))
                    }
                    _ => {}
                }
            }
        }
        for (text, err) in events {
            toast(self, text, err);
        }
        self.seen_wf = now;
    }

    /// The mail lifecycle (queued → delivered → replied | failed) toasts
    /// once per transition — the FAILED one is loud (audit: envelope
    /// failures were silent; the operator's message could vanish unheard).
    fn note_envelopes(&mut self, b: &Board) {
        let (events, seen) = crate::notify::envelope_transitions(&self.seen_env, &b.envelopes);
        self.seen_env = seen;
        for (text, err) in events {
            toast(self, text, err);
        }
    }

    /// Refresh the pane list for the selected agent.
    fn refresh_panes(&mut self) {
        let name = self.agent_name();
        if name.is_empty() {
            self.panes.clear();
            self.pane_idx = 0;
            self.screen.clear();
            return;
        }
        match self.cmd_bg(&name, drover_core::remote_agents_shared::Command::PaneList) {
            Ok(drover_core::remote_agents_shared::CommandResult::PaneList { panes }) => {
                self.pane_idx = self.pane_idx.min(panes.len().saturating_sub(1));
                self.panes = filter_own_panes(panes, self.own_session.as_deref());
            }
            _ => {
                self.panes.clear();
            }
        }
        // P1.2: forget activity for panes that vanished; dead panes say so.
        let prefix = format!("{name}\u{0}");
        let live: std::collections::HashSet<&str> =
            self.panes.iter().map(|p| p.target.as_str()).collect();
        self.pane_activity
            .retain(|k, _| !k.starts_with(&prefix) || live.contains(&k[prefix.len()..]));
        for p in &self.panes {
            if p.dead {
                self.pane_activity.insert(
                    pane_key(&name, &p.target),
                    PaneActivity {
                        state: AgentState::Dead,
                        last_text: String::new(),
                    },
                );
            }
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
    /// screen only; scrolled reads reach back into scrollback so PageUp can
    /// actually show what happened before.
    fn refresh_screen(&mut self) {
        let Some(p) = self.pane() else { return };
        let name = self.agent_name();
        // Copy mode reads history too: you copy from scrollback, not just
        // the visible screen. (Nothing re-reads while copying; pinned.)
        let want = if self.scroll > 0 || self.copy.is_some() {
            self.scrollback
        } else {
            0
        };
        if let Ok(drover_core::remote_agents_shared::CommandResult::PaneText { text }) = self
            .cmd_bg(
                &name,
                drover_core::remote_agents_shared::Command::PaneRead {
                    target: p.target.clone(),
                    history: want,
                },
            )
        {
            self.note_pane_text(&name, &p.target, &p.command, &text, p.dead);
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
    fn scroll_by(&mut self, delta: i32) {
        let was = self.scroll;
        let max = self.max_scroll() as i32;
        self.scroll = (self.scroll as i32 + delta).clamp(0, max) as u16;
        if self.scroll != was {
            // Crossing the live boundary changes what we must ask for.
            if (was == 0) != (self.scroll == 0) {
                self.refresh_screen();
            }
        }
    }
    /// Enter copy mode (P1.1): pin a snapshot, put the cursor on the last
    /// visible line, and pull scrollback so history is copyable. Screen
    /// re-reads pause while copying. No pane → nothing to copy.
    fn enter_copy_mode(&mut self) {
        if self.pane().is_none() {
            return;
        }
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
            toast(
                self,
                "no pane to type into — ctrl+p starts one".into(),
                true,
            );
            return;
        }
        self.direct = true;
        self.direct_buf.clear();
        self.scroll = 0;
        self.refresh_screen();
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
        let name = self.agent_name();
        match self.cmd_bg(
            &name,
            drover_core::remote_agents_shared::Command::PaneSend {
                target: p.target.clone(),
                text,
                enter: false,
                keys: None,
            },
        ) {
            Ok(_) => {}
            Err(e) => {
                toast(self, format!("direct: {e}"), true);
                self.direct = false;
            }
        }
    }

    /// Send one tmux key name to the pane. Bounded like `flush_direct`
    /// (BACKLOG #15): direct-mode keys must not serially eat 30 s each on a
    /// silent host.
    fn send_pane_keys(&mut self, keys: String) {
        let Some(p) = self.pane() else { return };
        let name = self.agent_name();
        match self.cmd_bg(
            &name,
            drover_core::remote_agents_shared::Command::PaneSend {
                target: p.target.clone(),
                text: String::new(),
                enter: false,
                keys: Some(keys),
            },
        ) {
            Ok(_) => {}
            Err(e) => {
                toast(self, format!("direct: {e}"), true);
                self.direct = false;
            }
        }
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

    /// Send the input line into the selected pane. Bounded send (BACKLOG
    /// #15): compose ⏎ must not park the console on a silent host.
    fn send_input(&mut self) {
        let Some(p) = self.pane() else { return };
        let name = self.agent_name();
        let text = std::mem::take(&mut self.input);
        if name.is_empty() || text.is_empty() {
            return;
        }
        match self.cmd_bg(
            &name,
            drover_core::remote_agents_shared::Command::PaneSend {
                target: p.target.clone(),
                text,
                enter: true,
                keys: None,
            },
        ) {
            Ok(_) => {}
            Err(e) => toast(self, format!("send: {e}"), true),
        }
        self.refresh_screen();
    }
}

fn app(
    terminal: &mut ratatui::DefaultTerminal,
    board: SharedBoard,
    store: Arc<Store>,
    wake: mpsc::Sender<()>,
    req: mpsc::Sender<UiRequest>,
    cfg: drover_core::config::UiConfig,
) -> Result<()> {
    let notify_mode = crate::notify::NotifyMode::parse(&cfg.notify).unwrap_or_default();
    let scrollback = cfg.scrollback;
    let poll_ticks = (cfg.poll_ms.max(250) / 250).max(1) as u32;
    let (job_tx, jobs) = std::sync::mpsc::channel::<JobDone>();
    let mut ui = Ui {
        own_session: detect_own_session(),
        board,
        store,
        wake,
        req,
        job_tx,
        jobs,
        view: View::Screen,
        agent_idx: 0,
        panes: Vec::new(),
        pane_idx: 0,
        screen: String::new(),
        scroll: 0,
        screen_h: 0,
        history: 0,
        input: String::new(),
        direct: false,
        direct_buf: String::new(),
        ticks: 0,
        wf_idx: 0,
        wf_filter: crate::wf_filter::WfFilter::default(),
        model_idx: 0,
        seen_wf: std::collections::HashMap::new(),
        seen_env: std::collections::HashMap::new(),
        hit: Hit::default(),
        wf_item_of: Vec::new(),
        tree_idx: 0,
        tree_offset: 0,
        expanded: std::collections::HashSet::new(),
        pane_activity: std::collections::HashMap::new(),
        copy: None,
        copy_search: None,
        copy_last: None,
        copy_hit: None,
        modal: None,
        detail: None,
        toasts: Vec::new(),
        notify_mode,
        term_caps: crate::notify::detect_caps_env(),
        notif_prev: None,
        cfg,
        scrollback,
        poll_ticks,
    };
    // First paint: prime the pane list for the top agent.
    ui.refresh_panes();
    ui.refresh_screen();
    loop {
        let snapshot: Board = ui.board.blocking_read().clone();
        // Deliver finished async user-verb jobs (model lists, transcripts)
        // into the modal that started them — BEFORE the draw, so a reply
        // that landed during the last poll paints immediately.
        ui.drain_jobs();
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
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    handle_key(&mut ui, &snapshot, key)?;
                }
                Event::Mouse(m) => handle_mouse(&mut ui, &snapshot, m),
                _ => {}
            }
        } else {
            // No key. In direct mode the user is typing INTO the agent: the
            // screen must answer at the poll rate (4 Hz) and the typed burst
            // is flushed once the keyboard goes quiet. Otherwise ~1 Hz.
            ui.ticks = ui.ticks.wrapping_add(1);
            if ui.direct && ui.modal.is_none() && ui.detail.is_none() {
                ui.flush_direct();
                ui.refresh_screen();
                ui.peek_panes();
            } else if ui.ticks % ui.poll_ticks.max(1) == 0 {
                match ui.view {
                    // No key: poll the agent screen at ~1 Hz in the screen view…
                    View::Screen
                        if ui.modal.is_none() && ui.copy.is_none() && ui.detail.is_none() =>
                    {
                        ui.refresh_screen();
                        ui.peek_panes(); // …and the rest of the strip (P1.2)
                    }
                    // …and peek every pane on the selected host in the tree.
                    View::Hosts if ui.modal.is_none() && ui.detail.is_none() => {
                        ui.peek_panes();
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

fn handle_key(ui: &mut Ui, board: &Board, key: KeyEvent) -> Result<()> {
    let code = key.code;
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);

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
        return copy_key(ui, &key);
    }
    // A modal swallows the rest.
    if let Some(modal) = ui.modal.clone() {
        return modal_key(ui, board, modal, &key);
    }
    // A detail screen: Esc/⏎ back.
    if ui.detail.is_some() {
        // The workflow detail answers its verbs (wave 47's live trap: `y`
        // with the detail open died silently — the operator reads the full
        // contract, then approves/cancels right there).
        if let Some(Detail::Workflow(id)) = ui.detail.clone() {
            match code {
                KeyCode::Char('y') => match ui.store.approve(&id) {
                    Ok(true) => {
                        toast(ui, "approved".into(), false);
                        let _ = ui.wake.try_send(());
                    }
                    _ => toast(ui, "not parked at a gate".into(), true),
                },
                // `t`: the fired task's transcript, right from the detail.
                KeyCode::Char('t') => {
                    let wf = ui
                        .board
                        .blocking_read()
                        .workflows
                        .iter()
                        .find(|w| w.id == *id)
                        .cloned();
                    if let Some(wf) = wf {
                        open_task_transcript(ui, &wf);
                    }
                    return Ok(());
                }
                // `R`: re-arm (ended only) — the form replaces the detail.
                KeyCode::Char('R') => {
                    let wf = ui
                        .board
                        .blocking_read()
                        .workflows
                        .iter()
                        .find(|w| w.id == *id)
                        .cloned();
                    if let Some(wf) = wf {
                        open_rearm_form(ui, &wf);
                    }
                    return Ok(());
                }
                KeyCode::Char('x') => {
                    let name = ui
                        .board
                        .blocking_read()
                        .workflows
                        .iter()
                        .find(|w| w.id == *id)
                        .map(|w| w.name.clone())
                        .unwrap_or_else(|| id.to_string());
                    ui.detail = None;
                    ui.modal = Some(Modal::Confirm {
                        question: format!("cancel workflow '{name}'?"),
                        then_do: Box::new(Action::CancelWorkflow { id }),
                    });
                    return Ok(());
                }
                _ => {}
            }
        }
        if matches!(code, KeyCode::Esc | KeyCode::Enter) {
            ui.detail = None;
        }
        return Ok(());
    }

    // Direct mode: the agent owns the keyboard. Only ctrl+t (out) and ctrl+q
    // (quit, checked above) are drover's.
    if ui.direct && ui.view == View::Screen && ui.copy.is_none() {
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
                body: HELP.into(),
                scroll: 0,
            });
            return Ok(());
        }
        // P2 #9: F3 — the orchestrator event journal: the peer/engine tail
        // the board collected but nothing showed until now. Works from any
        // view; read-only, type to filter, esc closes.
        KeyCode::F(3) => {
            ui.modal = Some(Modal::Journal {
                entries: board.journal.clone(),
                query: String::new(),
                cursor: 0,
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
            return Ok(());
        }
        KeyCode::Char('r') if ui.view != View::Screen => {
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
                query: String::new(),
                cursor: 0,
            });
            return Ok(());
        }
        // `M` (mail): the inbox from ANY list view (the screen view is a
        // typing context — `M` types there).
        KeyCode::Char('M') if ui.view != View::Screen => {
            ui.modal = Some(Modal::Inbox {
                mail: crate::inbox::sorted_newest_first(&board.envelopes),
                cursor: 0,
                query: String::new(),
                typing: false,
            });
            return Ok(());
        }
        // Digit jumps work in the LIST views; the screen view is a typing
        // context (digits go into the input line — it IS the agent's
        // keyboard). Tab cycles views from anywhere.
        KeyCode::Char('1') | KeyCode::Char('2') | KeyCode::Char('3') if ui.view != View::Screen => {
            ui.view = match code {
                KeyCode::Char('1') => View::Screen,
                KeyCode::Char('2') => View::Workflows,
                _ => View::Hosts,
            };
            if ui.view == View::Screen {
                ui.refresh_panes();
                ui.refresh_screen();
            }
            return Ok(());
        }
        _ => {}
    }

    match ui.view {
        View::Screen => screen_keys(ui, board, key),
        View::Workflows => workflow_keys(ui, board, key),
        View::Hosts => host_keys(ui, board, key),
    }
}

/// Mouse: direct manipulation (herdr-style). Click a host to select it, click
/// a workflow row to focus it, click "needs you" to jump there, wheel to
/// scroll the terminal. Modals keep the keyboard contract (Esc), so clicks
/// are ignored while one is open.
fn handle_mouse(ui: &mut Ui, board: &Board, m: crossterm::event::MouseEvent) {
    use crossterm::event::{MouseButton, MouseEventKind};
    if ui.modal.is_some() || ui.detail.is_some() {
        return;
    }
    let (col, row) = (m.column, m.row);
    match m.kind {
        MouseEventKind::ScrollUp => {
            if ui.view == View::Screen {
                ui.scroll_by(3);
            } else if ui.view == View::Workflows {
                ui.wf_idx = ui.wf_idx.saturating_sub(1);
            } else {
                ui.model_idx = ui.model_idx.saturating_sub(1);
                ui.agent_idx = ui.model_idx;
            }
        }
        MouseEventKind::ScrollDown => {
            if ui.view == View::Screen {
                ui.scroll_by(-3);
            } else if ui.view == View::Workflows {
                let n = board_rows(board).len();
                if n > 0 {
                    ui.wf_idx = (ui.wf_idx + 1).min(n - 1);
                }
            } else {
                let n = ui.agents().len();
                if n > 0 {
                    ui.model_idx = (ui.model_idx + 1).min(n - 1);
                    ui.agent_idx = ui.model_idx;
                }
            }
        }
        MouseEventKind::Down(MouseButton::Left) => {
            // Hosts sidebar → the clicked tree row.
            if ui.hit.has(ui.hit.agents, col, row) {
                if ui.view == View::Hosts {
                    let line = (row.saturating_sub(ui.hit.agents.y + 1)) as usize;
                    let idx = ui.tree_offset + line;
                    let rows = hosts_tree(board, ui);
                    if idx < rows.len() {
                        ui.tree_idx = idx;
                        let r = rows[idx].clone();
                        // Click = select, and open the branch if there is one
                        // (the compozy "click a parent → its children drop
                        // down" behaviour). Clicking a pane row dives into it.
                        if r.agent_idx != ui.agent_idx {
                            let a = ui.agents();
                            if let Some(a) = a.get(r.agent_idx) {
                                if a.accepts_commands {
                                    ui.select_agent(r.agent_idx);
                                } else {
                                    ui.agent_idx = r.agent_idx;
                                    ui.panes.clear();
                                    ui.screen.clear();
                                }
                            }
                        }
                        let key = tree_key(&r, board);
                        match r.kind {
                            TreeKind::Host | TreeKind::Cli => {
                                if r.caret.trim() != " " && !ui.expanded.remove(&key) {
                                    ui.expanded.insert(key);
                                }
                            }
                            TreeKind::Pane => {
                                ui.view = View::Screen;
                                if let Some(pi) = r.pane_idx {
                                    ui.select_pane(pi);
                                }
                            }
                            TreeKind::More => {
                                if let Some(k) = &r.more_key {
                                    ui.expanded.insert(k.clone());
                                }
                            }
                        }
                    }
                } else {
                    let idx = (row.saturating_sub(ui.hit.agents.y + 1)) as usize;
                    if idx < ui.agents().len() {
                        ui.select_agent(idx);
                    }
                }
                return;
            }
            // "needs you" → jump to the board on that workflow.
            if ui.hit.has(ui.hit.needs, col, row) {
                let idx = (row.saturating_sub(ui.hit.needs.y + 1)) as usize;
                let needs: Vec<String> = board
                    .workflows
                    .iter()
                    .filter(|w| w.is_needs_human())
                    .map(|w| w.id.clone())
                    .collect();
                if let Some(id) = needs.get(idx) {
                    ui.view = View::Workflows;
                    let rows = board_rows(board);
                    ui.wf_idx = rows.iter().position(|(w, _)| &w.id == id).unwrap_or(0);
                }
                return;
            }
            // Workflow rows: the clicked LIST ITEM maps back to a workflow
            // (group headers are items too, so the index spaces differ).
            if ui.view == View::Workflows && ui.hit.has(ui.hit.wf_list, col, row) {
                let item = (row.saturating_sub(ui.hit.wf_list.y + 1)) as usize;
                if let Some(idx) = ui.wf_item_of.iter().position(|&x| x == item) {
                    ui.wf_idx = idx;
                }
                return;
            }
            // Panes strip: pick by horizontal position (segments of ~14 cols).
            if ui.view == View::Screen && ui.hit.has(ui.hit.panes, col, row) && !ui.panes.is_empty()
            {
                let rel = col.saturating_sub(ui.hit.panes.x) as usize;
                let idx = if ui.panes.is_empty() {
                    0
                } else {
                    (rel / 14).min(ui.panes.len() - 1)
                };
                ui.select_pane(idx);
            }
        }
        _ => {}
    }
}

// === copy mode (P1.1) =====================================================

/// Route a key inside copy mode. All movement/selection logic is the pure
/// `copy_mode` layer; this applies it, keeps the cursor on screen (adjusting
/// `scroll`, no re-read needed — scrollback is already captured), and yanks.
fn copy_key(ui: &mut Ui, key: &KeyEvent) -> Result<()> {
    let Some(cp) = ui.copy else { return Ok(()) };
    // The search prompt swallows keys FIRST (herdr's route_copy_search_prompt_key):
    // Esc cancels the PROMPT (copy mode stays), Enter commits the jump.
    if ui.copy_search.is_some() {
        match key.code {
            KeyCode::Esc => ui.copy_search = None,
            KeyCode::Enter => {
                let q = ui.copy_search.take().unwrap_or_default();
                if !q.is_empty() {
                    ui.copy_last = Some(q);
                    copy_search_jump(ui, &cp, true);
                }
            }
            KeyCode::Backspace => {
                if let Some(q) = ui.copy_search.as_mut() {
                    q.pop();
                }
            }
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                if let Some(q) = ui.copy_search.as_mut() {
                    q.push(c);
                }
            }
            _ => {}
        }
        return Ok(());
    }
    let lines: Vec<String> = ui.screen.lines().map(str::to_string).collect();
    let page = ui.screen_h.max(1) as usize;
    match copy_mode::classify_copy_key(key.code, key.modifiers) {
        CopyKey::Ignore => {}
        CopyKey::Exit => exit_copy(ui),
        CopyKey::ToggleAnchor => ui.copy = Some(copy_mode::toggle_anchor(&cp)),
        CopyKey::Linewise => ui.copy = Some(copy_mode::toggle_linewise(&cp)),
        CopyKey::Move(m) => {
            ui.copy = Some(copy_mode::apply_motion(&cp, &lines, m, page));
            sync_copy_scroll(ui, lines.len());
        }
        CopyKey::Extend(m) => {
            ui.copy = Some(copy_mode::extend(&cp, &lines, m, page));
            sync_copy_scroll(ui, lines.len());
        }
        CopyKey::Yank => yank_copy(ui, &cp, &lines),
        CopyKey::SearchStart => ui.copy_search = Some(String::new()),
        CopyKey::SearchNext => copy_search_jump(ui, &cp, true),
        CopyKey::SearchPrev => copy_search_jump(ui, &cp, false),
    }
    Ok(())
}

/// Leave copy mode for real: the prompt, the last query and the footer
/// indicator must not survive it. A stale `copy_search` would keep eating
/// keys on the screen view — the same class as a resurrected modal.
fn exit_copy(ui: &mut Ui) {
    ui.copy = None;
    ui.copy_search = None;
    ui.copy_last = None;
    ui.copy_hit = None;
}

/// Jump to the last query's match (`n`/`N`, or the commit of a fresh one).
/// The footer indicator `⌕ i/n` is recomputed AT the jump so it always
/// describes the landed cursor; no query / no match → say so in a toast.
fn copy_search_jump(ui: &mut Ui, cp: &CopyState, forward: bool) {
    let Some(q) = ui.copy_last.clone() else {
        toast(ui, "no search yet — / first".into(), true);
        return;
    };
    let lines: Vec<String> = ui.screen.lines().map(str::to_string).collect();
    let hit = if forward {
        copy_mode::find_next(&lines, cp.cursor, &q)
    } else {
        copy_mode::find_prev(&lines, cp.cursor, &q)
    };
    let Some(pos) = hit else {
        ui.copy_hit = None;
        toast(ui, format!("no match: {q}"), true);
        return;
    };
    let matches = copy_mode::all_matches(&lines, &q);
    let idx = copy_mode::match_index(&matches, pos).unwrap_or(0);
    ui.copy = Some(copy_mode::search_jump(cp, &lines, &q, forward));
    ui.copy_hit = Some((idx, matches.len()));
    sync_copy_scroll(ui, lines.len());
}

/// Keep the copy cursor inside the visible window by nudging `scroll`.
fn sync_copy_scroll(ui: &mut Ui, total: usize) {
    let inner_h = ui.screen_h.max(1) as usize;
    if let Some(c) = ui.copy {
        ui.scroll = copy_mode::scroll_to_show(ui.scroll, total, inner_h, c.cursor.row);
    }
}

/// `y`: OSC52 the selection (or current line), exit copy mode, say so.
fn yank_copy(ui: &mut Ui, cp: &CopyState, lines: &[String]) {
    // Nothing selected and the cursor sits on a blank line: emitting an empty
    // OSC52 would CLEAR the clipboard. Say so and stay in copy mode.
    let Some(text) = copy_mode::yankable(cp, lines) else {
        toast(ui, "nothing to copy on this line".into(), true);
        return;
    };
    let n = text.chars().count();
    emit_osc52(&text, ui.term_caps.tmux);
    exit_copy(ui);
    toast(ui, format!("copied {n} chars · OSC52"), false);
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

fn emit_osc52(text: &str, in_tmux: bool) {
    use std::io::Write;
    let bytes = osc52_bytes(text, in_tmux);
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(&bytes);
    let _ = out.flush();
}

// === screen view (the agent wrapper) =====================================

fn screen_keys(ui: &mut Ui, _board: &Board, key: KeyEvent) -> Result<()> {
    let code = key.code;
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    match code {
        // Agent / pane selection.
        KeyCode::Up => {
            let n = ui.agents().len();
            if n > 0 {
                ui.agent_idx = ui.agent_idx.saturating_sub(1).min(n - 1);
                ui.select_agent(ui.agent_idx);
            }
        }
        KeyCode::Down => {
            let n = ui.agents().len();
            if n > 0 && ui.agent_idx + 1 < n {
                ui.select_agent(ui.agent_idx + 1);
            }
        }
        KeyCode::Left => {
            if !ui.panes.is_empty() {
                ui.select_pane(ui.pane_idx.saturating_sub(1));
            }
        }
        KeyCode::Right => {
            if ui.pane_idx + 1 < ui.panes.len() {
                ui.select_pane(ui.pane_idx + 1);
            }
        }
        // The input line.
        KeyCode::Enter => ui.send_input(),
        KeyCode::Backspace => {
            ui.input.pop();
        }
        KeyCode::Esc => {
            ui.input.clear();
        }
        // Scrollback (the herdr lesson: the terminal IS the screen, so it
        // must scroll). Wheel does the same; End/ctrl+e snaps back to live.
        KeyCode::PageUp => ui.scroll_by(ui.screen_h.max(1) as i32),
        KeyCode::PageDown => ui.scroll_by(-(ui.screen_h.max(1) as i32)),
        KeyCode::Char('u') if ctrl => ui.scroll_by((ui.screen_h / 2).max(1) as i32),
        KeyCode::Char('d') if ctrl => ui.scroll_by(-((ui.screen_h / 2).max(1) as i32)),
        KeyCode::Char('e') if ctrl => ui.scroll_by(-(ui.max_scroll() as i32)),
        KeyCode::Char(c) if !ctrl => {
            // Typing while scrolled = you want to write: snap to live first.
            if ui.scroll > 0 {
                ui.scroll_by(-(ui.max_scroll() as i32));
            }
            ui.input.push(c);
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
            let agent = ui.agent_name();
            if ui.agent().is_some_and(|a| !a.accepts_commands) {
                toast(
                    ui,
                    format!("{agent} is send-only — pick a host that runs things"),
                    true,
                );
                return Ok(());
            }
            // Which CLIs exist on the picked host (shell always offered).
            let clis = detect_cli_templates(&models::ReqCmd(&ui.req), &agent);
            ui.modal = Some(Modal::PaneForm {
                field: 0,
                agent: TextEditor::from(agent.as_str()),
                name: TextEditor::new("", true),
                cli_idx: clis.first().copied().unwrap_or(0),
            });
        }
        KeyCode::Char('k') if ctrl => {
            if let Some(p) = ui.pane() {
                let target = p.target.clone();
                let agent = ui.agent_name();
                ui.modal = Some(Modal::Confirm {
                    question: format!("kill pane {target} on {agent}?"),
                    then_do: Box::new(Action::KillPane { agent, target }),
                });
            }
        }
        _ => {}
    }
    Ok(())
}

// === workflows view (the board) ==========================================

fn workflow_keys(ui: &mut Ui, board: &Board, key: KeyEvent) -> Result<()> {
    let code = key.code;

    // P2 #6: while a filter is being typed, printable + Backspace edit the
    // query and j/k still move within the SHOWN rows; every other board
    // action is frozen until the user exits with Esc (clear) or Enter (keep).
    if ui.wf_filter.typing {
        return workflow_filter_keys(ui, board, key);
    }
    // Esc also clears an APPLIED (not typing) filter before it does anything
    // else — BACKLOG #6 "esc сброс". Only when the board is narrowed.
    if code == KeyCode::Esc && !ui.wf_filter.is_off() {
        ui.wf_filter.query.clear();
        ui.wf_idx = 0;
        return Ok(());
    }

    let rows = wf_rows(board, ui);
    let n = rows.len();
    match code {
        // P2 #6: `/` starts a board filter.
        KeyCode::Char('/') => {
            ui.wf_filter.typing = true;
            ui.wf_filter.query.clear();
            ui.wf_idx = 0;
        }
        KeyCode::Down | KeyCode::Char('j') => {
            if n > 0 {
                ui.wf_idx = (ui.wf_idx + 1).min(n - 1);
            }
        }
        KeyCode::Up | KeyCode::Char('k') => {
            ui.wf_idx = ui.wf_idx.saturating_sub(1);
        }
        // P2 #6-добор: page a long (filtered) board instead of row-by-row.
        // `screen_h` is the full console, the board list is shorter, so a
        // fixed page keeps the jump predictable with the List's auto-scroll.
        KeyCode::PageUp | KeyCode::PageDown => {
            ui.wf_idx = crate::wf_filter::page_cursor(
                ui.wf_idx,
                n,
                crate::wf_filter::WF_PAGE,
                code == KeyCode::PageDown,
            );
        }
        KeyCode::Enter => {
            if let Some((wf, _)) = rows.get(ui.wf_idx) {
                ui.detail = Some(Detail::Workflow(wf.id.clone()));
            }
        }
        KeyCode::Char('y') => {
            if let Some((wf, _)) = rows.get(ui.wf_idx) {
                if wf.is_needs_human() && ui.store.approve(&wf.id)? {
                    toast(ui, format!("approved {}", wf.name), false);
                    let _ = ui.wake.try_send(());
                } else {
                    toast(ui, "not parked at a gate".into(), true);
                }
            }
        }
        KeyCode::Char('x') => {
            if let Some((wf, _)) = rows.get(ui.wf_idx) {
                let id = wf.id.clone();
                let name = wf.name.clone();
                ui.modal = Some(Modal::Confirm {
                    question: format!("cancel workflow '{name}'?"),
                    then_do: Box::new(Action::CancelWorkflow { id }),
                });
            }
        }
        // P1.4 transcript: `t` on a fired workflow → full TaskGet output.
        KeyCode::Char('t') => {
            if let Some((wf, _)) = rows.get(ui.wf_idx) {
                open_task_transcript(ui, wf);
            }
        }
        KeyCode::Char('a') => {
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
        }
        // `R` (re-arm): pre-fill the arm form from the selected ENDED
        // workflow — name, dst, prompt, verify, gate and the sources as
        // `agent:task` text. Nothing re-typed, history kept (the new run
        // gets a fresh id).
        KeyCode::Char('R') => {
            if let Some((wf, _)) = rows.get(ui.wf_idx) {
                open_rearm_form(ui, wf);
            }
        }
        KeyCode::Char('s') => {
            let to = TextEditor::from(ui.agent_name().as_str());
            ui.modal = Some(Modal::SendForm {
                field: 0,
                to,
                topic: TextEditor::new("", true),
                payload: TextEditor::new("", true),
            });
        }
        KeyCode::Char('?') => {
            ui.modal = Some(Modal::Info {
                title: " help ".into(),
                body: HELP.into(),
                scroll: 0,
            });
        }
        KeyCode::Esc => {
            ui.view = View::Screen;
            ui.refresh_panes();
            ui.refresh_screen();
        }
        _ => {}
    }
    Ok(())
}

/// P2 #6: the board rows the user sees — the full board when the filter is
/// off, else only the matches. Keeps selection/actions/tooltips on the same
/// list the renderer paints (never the mismatch bug).
fn wf_rows(board: &Board, ui: &Ui) -> Vec<(Workflow, &'static str)> {
    crate::wf_filter::filter_rows(&board_rows(board), &ui.wf_filter.query)
}

/// Keys while a board filter is being typed (P2 #6): printable + Backspace
/// edit the query, j/k/↑/↓ move within the live matches, Enter keeps the
/// filter (closes typing), Esc clears and exits. Clamps the selection to the
/// shrinking result set on every edit.
fn workflow_filter_keys(ui: &mut Ui, board: &Board, key: KeyEvent) -> Result<()> {
    match key.code {
        KeyCode::Esc => {
            ui.wf_filter.query.clear();
            ui.wf_filter.typing = false;
            ui.wf_idx = 0;
        }
        KeyCode::Enter => {
            // Keep the filter applied; just stop typing.
            ui.wf_filter.typing = false;
            let n = wf_rows(board, ui).len();
            ui.wf_idx = crate::wf_filter::clamp_cursor(ui.wf_idx, n);
        }
        KeyCode::Down | KeyCode::Char('j') => {
            let n = wf_rows(board, ui).len();
            if n > 0 {
                ui.wf_idx = (ui.wf_idx + 1).min(n - 1);
            }
        }
        KeyCode::Up | KeyCode::Char('k') => {
            ui.wf_idx = ui.wf_idx.saturating_sub(1);
        }
        // P2 #6-добор: page the matches under an active filter too.
        KeyCode::PageUp | KeyCode::PageDown => {
            let n = wf_rows(board, ui).len();
            ui.wf_idx = crate::wf_filter::page_cursor(
                ui.wf_idx,
                n,
                crate::wf_filter::WF_PAGE,
                key.code == KeyCode::PageDown,
            );
        }
        KeyCode::Backspace => {
            ui.wf_filter.query.pop();
            let n = wf_rows(board, ui).len();
            ui.wf_idx = crate::wf_filter::clamp_cursor(ui.wf_idx, n);
        }
        KeyCode::Char(c) => {
            ui.wf_filter.query.push(c);
            let n = wf_rows(board, ui).len();
            ui.wf_idx = crate::wf_filter::clamp_cursor(ui.wf_idx, n);
        }
        _ => {}
    }
    Ok(())
}

/// P1.4: `t` on a board row → the FIRED task in full (`TaskGet` on the
/// destination host — through the UiRequest channel, with the send-only
/// guard; never a private wire connection) in a scrollable transcript.
/// BACKLOG #15: the modal opens IMMEDIATELY in a loading state and a
/// detached worker parks on the reply bound — a silent host costs the
/// console nothing (it used to eat the full 30 s `CMD_REPLY_TIMEOUT` before
/// the toast). A workflow that hasn't fired has nothing to show.
fn open_task_transcript(ui: &mut Ui, wf: &Workflow) {
    use drover_core::remote_agents_shared::{Command, CommandResult};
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
    // WHY behind the verdict, below the task's own output.
    let verify = match ui.store.events(&wf.id) {
        Ok(events) => crate::transcript::verify_journal_lines(&events),
        Err(_) => Vec::new(),
    };
    let job = next_job_id();
    let tx = ui.job_tx.clone();
    let req = ui.req.clone();
    let wire_agent = agent.clone();
    std::thread::spawn(move || {
        let res = models::run_bounded(
            &req,
            &wire_agent,
            Command::TaskGet { id: task_id },
            drover_core::models::CMD_REPLY_TIMEOUT,
        )
        .map_err(|e| e.to_string())
        .and_then(|out| match out {
            CommandResult::Task { task } => Ok(Some(task)),
            CommandResult::Ok => Ok(None),
            other => Err(format!("transcript: unexpected answer {other:?}")),
        });
        let _ = tx.send(JobDone::Task { job, task: res });
    });
    ui.modal = Some(Modal::TaskTranscript {
        wf_name: wf.name.clone(),
        agent,
        task: None,
        scroll: 0,
        hx: 0,
        verify,
        job: Some(job),
    });
}

/// `R` (re-arm): open the arm form pre-filled from an ENDED workflow's
/// contract. Shared by the board row and the workflow detail. An active
/// workflow refuses (it would fight its own loop).
fn open_rearm_form(ui: &mut Ui, wf: &Workflow) {
    if !drover_core::workflow::rearmable(&wf.state) {
        toast(ui, "re-arm (R) works on ended workflows only".into(), true);
        return;
    }
    let src = crate::src_picker::append_sources_to_text("", &wf.sources);
    ui.detail = None;
    ui.modal = Some(Modal::ArmForm(ArmFormData {
        field: 0,
        name: TextEditor::from(wf.name.as_str()),
        dst: TextEditor::from(wf.dst_agent.as_str()),
        prompt: TextEditor::from(wf.prompt.as_str()),
        verify: TextEditor::from(wf.verify.as_ref().map(|v| v.command.as_str()).unwrap_or("")),
        verify_on: TextEditor::from(wf.verify.as_ref().map(|v| v.agent.as_str()).unwrap_or("")),
        max_iter: TextEditor::from(wf.max_iterations.to_string().as_str()),
        join_any: matches!(wf.join, drover_core::Join::Any),
        // The wake carries the REMAINING seconds — a stale absolute
        // deadline would fire instantly.
        wake_in: TextEditor::from(
            wf.wake_at
                .map(|t| (t.saturating_sub(drover_core::now_ms()) / 1000).to_string())
                .unwrap_or_default()
                .as_str(),
        ),
        gate: wf.require_gate,
        src: TextEditor::from(src.as_str()),
    }));
}

/// P3 #10/37: the arm form's src row → open live autonomous tasks (dst
/// first; Tab cycles all command-capable hosts)
/// (`task_list` over the wire — through `Ui::cmd`, the UiRequest channel, with
/// the send-only guard; never a private connection). The form is carried in
/// the picker, so g/Esc return to it. An empty task list falls back to the
/// CLI's `--src a:t` text form.
fn open_src_picker(ui: &mut Ui, form: ArmFormData, dst: &str) {
    use drover_core::remote_agents_shared::{Command, CommandResult};
    // P3 #10-добор: the picker cycles ALL command-capable hosts, not just
    // dst — sources may live anywhere in the room.
    let hosts = crate::src_picker::src_hosts(&ui.agents());
    let host_idx = hosts.iter().position(|h| h == dst).unwrap_or(0);
    let start = hosts
        .get(host_idx)
        .cloned()
        .unwrap_or_else(|| dst.to_string());
    match ui.cmd(&start, Command::TaskList) {
        Ok(CommandResult::TaskList { tasks }) => {
            if tasks.is_empty() {
                toast(
                    ui,
                    format!("no tasks on {start} yet — arm via --src a:t"),
                    true,
                );
            } else {
                ui.modal = Some(Modal::SrcPicker(SrcPickerState {
                    form,
                    agent: start,
                    hosts,
                    host_idx,
                    tasks,
                    picked: Vec::new(),
                    cursor: 0,
                }));
            }
        }
        Ok(CommandResult::Ok) => toast(
            ui,
            format!("{dst}: no task list (old host?) — arm via --src a:t"),
            true,
        ),
        Ok(other) => toast(ui, format!("sources: unexpected answer {other:?}"), true),
        Err(e) => toast(ui, format!("sources: {e}"), true),
    }
}

// === hosts view: the fleet as a tree =====================================
//
// The compozy session-list lesson: things that belong to a host nest UNDER it
// and draw with tree rails (├─ / └─), collapsed until asked. Here a host
// opens into the CLIs found on it, and a CLI into the panes running it.

/// Per-pane activity (P1.2): last seen screen + detected state.
struct PaneActivity {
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
    agent_idx: usize,
    /// Host name / CLI label / pane title.
    pub(crate) label: String,
    /// The CLI this row is (or, for a pane, the CLI it runs under).
    cli: Option<AgentKind>,
    pub(crate) pane_idx: Option<usize>,
    /// "▾ " (open), "▸ " (has children, closed) or "  " (leaf).
    pub(crate) caret: &'static str,
    /// Indent + rail prefix, already sized for the depth ("  ├─ ").
    pub(crate) prefix: String,
    /// Counts shown dim on the right of the label (panes · dialogs).
    pub(crate) detail: String,
    /// Set on the synthetic "… N more" row: the expanded-key that, when added
    /// to `Ui::expanded`, reveals all of the CLI's panes at once (P2 #8).
    more_key: Option<String>,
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
fn tree_key(row: &TreeRow, board: &Board) -> String {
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

/// The `expanded` key that reveals the full pane list of an open CLI
/// (P2 #8). Distinct from the CLI's own open/close key.
fn show_all_key(agent_id: &str, cli_label: &str) -> String {
    format!("more:{agent_id}:{cli_label}")
}

/// The hosts tree for the console (thin wrapper: the UI's selection state).
fn hosts_tree(board: &Board, ui: &Ui) -> Vec<TreeRow> {
    build_tree(board, ui.agent_idx, &ui.panes, &ui.expanded)
}

/// Build the visible tree rows (only what is expanded). Pure — the console
/// passes its selection state in, tests pass their own.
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
        let dialogs = board.sessions.get(&a.id).map(|h| h.list.len()).unwrap_or(0);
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
            label: a.name.clone(),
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
fn rescan_selected(ui: &mut Ui) {
    let Some(a) = ui.agent() else { return };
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
            // BOUNDED wait: the engine serves the scan at its own pace (two
            // wire commands, each up to a minute on a dead host) and writes
            // the board directly — the console parks at most RESCAN_WAIT and
            // toasts honestly. The unbounded `blocking_recv` here was the
            // same freeze class as the background peeks (wave 21).
            match drover_core::models::recv_bounded(rx, RESCAN_WAIT) {
                Ok(Ok(())) => toast(ui, format!("re-scanned {}", a.name), false),
                Ok(Err(e)) => toast(ui, e, true),
                Err(_) => toast(
                    ui,
                    format!(
                        "scan of {} still running — board updates when it lands",
                        a.name
                    ),
                    false,
                ),
            }
        }
        Err(e) => toast(ui, e.to_string(), true),
    }
}

/// The detected CLIs of `agent` from the board's auto-scan. None = the scan
/// hasn't landed yet (host joined a moment ago).
fn board_detected<'b>(board: &'b Board, agent: &str) -> Option<&'b Vec<models::Detected>> {
    board.detected.get(agent)
}

/// The model picker for (agent, kind) — the `m` verb, shared by the host row
/// and the CLI row (on a CLI row it edits THAT CLI, not "the first editable").
/// BACKLOG #15: the picker opens IMMEDIATELY, empty, with a loading row —
/// the two wire reads (current model + live list, up to 60 s on a silent
/// host) park a detached worker, not the console thread. `drain_jobs` fills
/// the list, swaps to the free-text form when the host has none, or toasts
/// and closes when the host never answered.
fn model_picker_for(ui: &mut Ui, agent: &drover_core::AgentInfo, kind: AgentKind, home: &str) {
    // Send-only guard first (local roster check, no wire): never spawn a job
    // for a peer that runs nothing.
    if let Err(e) = ui.send_only_check(&agent.id) {
        toast(ui, format!("models: {e}"), true);
        return;
    }
    let det = models::Detected {
        kind,
        home: home.to_string(),
    };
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
    ui.modal = Some(Modal::ModelPicker {
        agent: agent.id.clone(),
        kind,
        models: Vec::new(),
        current: None,
        cursor: 0,
        job: Some(job),
    });
}

fn host_keys(ui: &mut Ui, board: &Board, key: KeyEvent) -> Result<()> {
    let rows = hosts_tree(board, ui);
    let n = rows.len();
    if n == 0 {
        return Ok(());
    }
    let idx = ui.tree_idx.min(n - 1);
    // Keep the card and the wire data on the host under the cursor.
    let focus_host = |ui: &mut Ui, ai: usize| {
        if ai != ui.agent_idx {
            let a = ui.agents();
            if let Some(a) = a.get(ai) {
                if a.accepts_commands {
                    ui.select_agent(ai);
                } else {
                    ui.agent_idx = ai;
                    ui.panes.clear();
                    ui.screen.clear();
                    ui.scroll = 0;
                }
            }
        }
    };
    let row = rows[idx].clone();
    let row_key = tree_key(&row, board);
    let toggle = |ui: &mut Ui, key: String| {
        if !ui.expanded.remove(&key) {
            ui.expanded.insert(key);
        }
    };
    match key.code {
        KeyCode::Down | KeyCode::Char('j') => {
            ui.tree_idx = (idx + 1).min(n - 1);
            if let Some(r) = rows.get(ui.tree_idx) {
                focus_host(ui, r.agent_idx);
            }
        }
        KeyCode::Up | KeyCode::Char('k') => {
            ui.tree_idx = idx.saturating_sub(1);
            if let Some(r) = rows.get(ui.tree_idx) {
                focus_host(ui, r.agent_idx);
            }
        }
        KeyCode::Right | KeyCode::Char('l') | KeyCode::Char(' ') => {
            // Open (or, if already open, step into the first child).
            if row.caret.trim() == "▸" {
                focus_host(ui, row.agent_idx);
                toggle(ui, row_key.clone());
            } else if row.caret.trim() == "▾" {
                ui.tree_idx = (idx + 1).min(n - 1);
                if let Some(r) = rows.get(ui.tree_idx) {
                    focus_host(ui, r.agent_idx);
                }
            }
        }
        KeyCode::Left | KeyCode::Char('h') => {
            if row.caret.trim() == "▾" {
                toggle(ui, row_key.clone());
            } else if row.prefix.len() > 3 {
                // Jump to the parent row (the nearest shallower one above).
                let depth = row.prefix.chars().count();
                for i in (0..idx).rev() {
                    if rows[i].prefix.chars().count() < depth {
                        ui.tree_idx = i;
                        focus_host(ui, rows[i].agent_idx);
                        break;
                    }
                }
            }
        }
        KeyCode::Char('d') => rescan_selected(ui),
        KeyCode::Char('m') | KeyCode::Enter if row.kind == TreeKind::Cli => {
            // On a CLI row both ⏎ and m edit THAT CLI's model — the row you
            // point at is the thing you mean.
            let Some(a) = ui.agents().get(row.agent_idx).cloned() else {
                return Ok(());
            };
            let Some(kind) = row.cli else {
                toast(ui, "shell panes have no model".into(), true);
                return Ok(());
            };
            let home = board_detected(board, &a.id)
                .and_then(|d| d.iter().find(|x| x.kind == kind).map(|x| x.home.clone()))
                .unwrap_or_default();
            model_picker_for(ui, &a, kind, &home);
        }
        KeyCode::Char('m') => {
            let Some(a) = ui.agent() else { return Ok(()) };
            let Some(dets) = board_detected(board, &a.id) else {
                toast(
                    ui,
                    "still scanning this host… (auto at startup)".into(),
                    true,
                );
                return Ok(());
            };
            let Some(d) = dets.iter().find(|d| d.kind.editable()) else {
                toast(ui, format!("no editable CLI on {}", a.name), true);
                return Ok(());
            };
            model_picker_for(ui, &a, d.kind, &d.home);
        }
        KeyCode::Char('K') => {
            let Some(a) = ui.agent() else { return Ok(()) };
            let Some(dets) = board_detected(board, &a.id) else {
                toast(
                    ui,
                    "still scanning this host… (auto at startup)".into(),
                    true,
                );
                return Ok(());
            };
            let kind = row
                .cli
                .or_else(|| dets.iter().find(|d| d.kind.editable()).map(|d| d.kind));
            let Some(kind) = kind else {
                toast(ui, format!("no editable CLI on {}", a.name), true);
                return Ok(());
            };
            let d = dets.iter().find(|d| d.kind == kind).cloned();
            let Some(d) = d else {
                toast(ui, format!("{} not detected here", kind.as_str()), true);
                return Ok(());
            };
            // Providers from the host's auth slots; default = openrouter,
            // or the first existing slot if openrouter is absent.
            // BOUNDED (BACKLOG #15): this sync verb opens the form NOW — a
            // silent host costs the 2 s bg budget + a toast, not 30 s of
            // parked console before the form appears.
            let mut providers = match models::list_providers(
                &models::BoundedCmd(&ui.req, BG_CMD_TIMEOUT),
                &a.id,
                &d,
            ) {
                Ok(v) => v,
                Err(e) => {
                    toast(ui, format!("providers: {e}"), true);
                    Vec::new()
                }
            };
            if !providers.contains(&models::DEFAULT_KEY_PROVIDER.to_string()) {
                providers.insert(0, models::DEFAULT_KEY_PROVIDER.into());
            }
            ui.modal = Some(Modal::KeyForm {
                agent: a.id.clone(),
                kind,
                provider: providers
                    .first()
                    .cloned()
                    .unwrap_or_else(|| models::DEFAULT_KEY_PROVIDER.into()),
                value: TextEditor::new("", true),
            });
        }
        KeyCode::Char('/') => {
            // Search the host's whole dialog history (the agent's own BM25
            // index — "search all the bases on the host", from drover).
            let Some(a) = ui.agents().get(row.agent_idx).cloned() else {
                return Ok(());
            };
            ui.modal = Some(Modal::SearchForm {
                agent: a.id.clone(),
                query: TextEditor::new("", true),
            });
        }
        KeyCode::Enter => match row.kind {
            TreeKind::More => {
                // Reveal the hidden panes of this CLI.
                if let Some(k) = row.more_key {
                    ui.expanded.insert(k);
                }
            }
            TreeKind::Pane => {
                // A pane row is a door into the screen view on that pane.
                ui.agent_idx = row.agent_idx;
                if let Some(pi) = row.pane_idx {
                    ui.view = View::Screen;
                    ui.select_pane(pi);
                }
            }
            _ => {
                // The host's indexed dialogs: pick one → resume it in place.
                let Some(a) = ui.agents().get(row.agent_idx).cloned() else {
                    return Ok(());
                };
                focus_host(ui, row.agent_idx);
                match board.sessions.get(&a.id) {
                    Some(hs) if !hs.list.is_empty() => {
                        ui.modal = Some(Modal::DialogPicker {
                            agent: a.id.clone(),
                            sessions: hs.list.clone(),
                            active: hs.active.clone(),
                            cursor: 0,
                        });
                    }
                    Some(_) => toast(ui, "no dialogs indexed on this host".into(), true),
                    None => toast(ui, "still indexing this host's dialogs…".into(), true),
                }
            }
        },
        KeyCode::Char('?') => {
            ui.modal = Some(Modal::Info {
                title: " help ".into(),
                body: HELP.into(),
                scroll: 0,
            });
        }
        KeyCode::Esc => {
            ui.view = View::Screen;
            ui.refresh_panes();
            ui.refresh_screen();
        }
        _ => {}
    }
    Ok(())
}

// === modal handling ======================================================

/// Route a key inside a form: Tab/↓/↑ move, Esc cancels, ⏎ submits,
/// everything else edits the focused field.
fn form3(field: &mut usize, fields: &mut [&mut TextEditor], key: &KeyEvent) -> Option<()> {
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
    let code = key.code;
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    match modal {
        Modal::EnvelopeDetail {
            env,
            mut scroll,
            row,
            query,
        } => {
            // Scroll keys, `y` yank; Esc returns to the INBOX at the row
            // the reader came from (the mail list re-derives from the
            // board, the filter and the place are preserved).
            match key.code {
                KeyCode::Esc => {
                    ui.modal = Some(Modal::Inbox {
                        mail: crate::inbox::sorted_newest_first(&board.envelopes),
                        cursor: row,
                        query,
                        typing: false,
                    });
                    return Ok(());
                }
                KeyCode::Char('y') => match crate::inbox::yankable(&env) {
                    Some(text) => {
                        let n = text.chars().count();
                        emit_osc52(&text, ui.term_caps.tmux);
                        toast(ui, format!("copied {n} chars · OSC52"), false);
                    }
                    None => toast(ui, "nothing to copy".into(), true),
                },
                KeyCode::Down | KeyCode::Char('j') => scroll = scroll.saturating_add(1),
                KeyCode::Up | KeyCode::Char('k') => scroll = scroll.saturating_sub(1),
                KeyCode::PageDown | KeyCode::Char(' ') => {
                    scroll = scroll.saturating_add(crate::transcript::TRANSCRIPT_PAGE)
                }
                KeyCode::PageUp => {
                    scroll = scroll.saturating_sub(crate::transcript::TRANSCRIPT_PAGE)
                }
                KeyCode::Home | KeyCode::Char('g') => scroll = 0,
                KeyCode::End | KeyCode::Char('G') => scroll = usize::MAX,
                _ => {}
            }
            ui.modal = Some(Modal::EnvelopeDetail {
                env,
                scroll,
                row,
                query,
            });
            Ok(())
        }
        Modal::Inbox {
            mail,
            mut cursor,
            mut query,
            mut typing,
        } => {
            // While typing, letters feed the filter (the journal's pattern);
            // Enter keeps it. Otherwise: j/k move, g/G ends, Esc closes
            // (Inbox is in modals()). The render draws the filtered rows and
            // the selected envelope's detail below.
            let visible = crate::inbox::inbox_filtered(&mail, &query);
            let n = visible.len();
            match key.code {
                KeyCode::Esc => {
                    ui.modal = None;
                    return Ok(());
                }
                KeyCode::Enter => {
                    if typing {
                        typing = false;
                    } else {
                        // ⏎ on a row: the full-screen detail (long replies
                        // read whole, scrollable — the transcript pattern).
                        if let Some(e) = visible.get(cursor) {
                            ui.modal = Some(Modal::EnvelopeDetail {
                                env: e.clone(),
                                scroll: 0,
                                row: cursor,
                                query: query.clone(),
                            });
                            return Ok(());
                        }
                    }
                }
                KeyCode::Backspace if typing => {
                    query.pop();
                }
                KeyCode::Char(c) if typing && !key.modifiers.contains(KeyModifiers::CONTROL) => {
                    query.push(c);
                }
                KeyCode::Down | KeyCode::Char('j') if !typing => {
                    cursor = (cursor + 1).min(n.saturating_sub(1));
                }
                KeyCode::Up | KeyCode::Char('k') if !typing => cursor = cursor.saturating_sub(1),
                KeyCode::Home | KeyCode::Char('g') if !typing => cursor = 0,
                KeyCode::End | KeyCode::Char('G') if !typing => cursor = n.saturating_sub(1),
                // `y`: yank the selected envelope's reply (or payload) via
                // OSC52 — copy the agent's answer into your editor.
                KeyCode::Char('y') if !typing => {
                    if let Some(e) = visible.get(cursor) {
                        match crate::inbox::yankable(e) {
                            Some(text) => {
                                let n = text.chars().count();
                                emit_osc52(&text, ui.term_caps.tmux);
                                toast(ui, format!("copied {n} chars · OSC52"), false);
                            }
                            None => toast(ui, "nothing to copy on this line".into(), true),
                        }
                    }
                }
                KeyCode::PageDown if !typing => {
                    cursor =
                        crate::wf_filter::page_cursor(cursor, n, crate::inbox::INBOX_PAGE, true);
                }
                KeyCode::PageUp if !typing => {
                    cursor =
                        crate::wf_filter::page_cursor(cursor, n, crate::inbox::INBOX_PAGE, false);
                }
                KeyCode::Char('/') if !typing => typing = true,
                _ => {}
            }
            let cursor = cursor.min(visible.len().saturating_sub(1));
            ui.modal = Some(Modal::Inbox {
                mail,
                cursor,
                query,
                typing,
            });
            Ok(())
        }
        Modal::Palette {
            items,
            mut query,
            mut cursor,
        } => {
            let filtered = palette::cmd_filter(&items, &query);
            let n = filtered.len();
            cursor = palette::clamp_cursor(cursor, n);
            // Re-open (write the mutated state back) after filter/nav edits.
            let reopen = |ui: &mut Ui, items: Vec<Cmd>, query: String, cursor: usize| {
                ui.modal = Some(Modal::Palette {
                    items,
                    query,
                    cursor,
                });
            };
            match key.code {
                // Type-to-filter (the palette's point — the typed char filters
                // a list, it is NOT dispatched as a shortcut).
                KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                    query.push(c);
                    reopen(ui, items, query, 0);
                    Ok(())
                }
                KeyCode::Backspace => {
                    query.pop();
                    reopen(ui, items, query, cursor);
                    Ok(())
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    reopen(ui, items, query, (cursor + 1).min(n.saturating_sub(1)));
                    Ok(())
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    reopen(ui, items, query, cursor.saturating_sub(1));
                    Ok(())
                }
                KeyCode::Enter => {
                    // Run the highlighted command: clear the palette and
                    // re-route its key through the view handler. That (not a
                    // private reimplementation) is what makes the palette
                    // discoverability-only.
                    ui.modal = None;
                    if let Some(cmd) = filtered.get(cursor).cloned() {
                        handle_key(ui, board, cmd.key)
                    } else {
                        Ok(())
                    }
                }
                _ => {
                    // Esc and anything else: close (the esc guard covers it).
                    ui.modal = None;
                    Ok(())
                }
            }
        }
        Modal::Journal {
            entries,
            mut query,
            mut cursor,
            hx,
        } => {
            let n = crate::journal::visible(&entries, &query).len();
            cursor = crate::journal::clamp_cursor(cursor, n);
            // Write the mutated state back after every edit; the Esc/Enter
            // arms close outright and never re-create the modal. Navigation
            // (j/k, PgUp/PgDn, g/G) is dispatched BEFORE the printable arm —
            // same order as the workflows-board filter, so j/k stay moves
            // while a query is being typed. ←/→ scroll long lines
            // horizontally (P2 #9 dobór).
            let reopen = |ui: &mut Ui,
                          entries: Vec<drover_core::board::JournalLine>,
                          query: String,
                          cursor: usize,
                          hx: usize| {
                ui.modal = Some(Modal::Journal {
                    entries,
                    query,
                    cursor,
                    hx,
                });
            };
            match key.code {
                KeyCode::Left => {
                    reopen(ui, entries, query, cursor, hx.saturating_sub(1));
                    Ok(())
                }
                KeyCode::Right => {
                    reopen(ui, entries, query, cursor, hx.saturating_add(1));
                    Ok(())
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    reopen(
                        ui,
                        entries,
                        query,
                        crate::journal::move_cursor(cursor, n, 1),
                        hx,
                    );
                    Ok(())
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    reopen(
                        ui,
                        entries,
                        query,
                        crate::journal::move_cursor(cursor, n, -1),
                        hx,
                    );
                    Ok(())
                }
                KeyCode::PageDown => {
                    reopen(
                        ui,
                        entries,
                        query,
                        crate::journal::move_cursor(cursor, n, crate::journal::JOURNAL_PAGE as i64),
                        hx,
                    );
                    Ok(())
                }
                KeyCode::PageUp => {
                    reopen(
                        ui,
                        entries,
                        query,
                        crate::journal::move_cursor(
                            cursor,
                            n,
                            -(crate::journal::JOURNAL_PAGE as i64),
                        ),
                        hx,
                    );
                    Ok(())
                }
                KeyCode::Home | KeyCode::Char('g') => {
                    reopen(ui, entries, query, 0, hx);
                    Ok(())
                }
                KeyCode::End | KeyCode::Char('G') => {
                    reopen(ui, entries, query, n.saturating_sub(1), hx);
                    Ok(())
                }
                KeyCode::Backspace => {
                    query.pop();
                    let n = crate::journal::visible(&entries, &query).len();
                    reopen(
                        ui,
                        entries,
                        query,
                        crate::journal::clamp_cursor(cursor, n),
                        hx,
                    );
                    Ok(())
                }
                KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                    query.push(c);
                    let n = crate::journal::visible(&entries, &query).len();
                    reopen(
                        ui,
                        entries,
                        query,
                        crate::journal::clamp_cursor(cursor, n),
                        hx,
                    );
                    Ok(())
                }
                KeyCode::Enter => {
                    // Read-only: Enter is just another way to close.
                    ui.modal = None;
                    Ok(())
                }
                KeyCode::Esc => {
                    ui.modal = None;
                    Ok(())
                }
                _ => {
                    // Unknown key: modal stays open (unchanged).
                    reopen(ui, entries, query, cursor, hx);
                    Ok(())
                }
            }
        }
        Modal::Confirm { question, then_do } => {
            if matches!(key.code, KeyCode::Char('y') | KeyCode::Enter) {
                ui.modal = None;
                do_action(ui, *then_do);
            } else {
                ui.modal = None;
                let _ = question;
            }
            Ok(())
        }
        Modal::DialogPicker {
            agent,
            sessions,
            active,
            cursor,
        } => {
            let n = sessions.len();
            let mut c = cursor;
            // Whether the modal was REPLACED (resume form) or closed — in
            // both cases the picker must not be re-created below.
            let mut left = false;
            match key.code {
                KeyCode::Esc => {
                    ui.modal = None;
                    left = true;
                }
                KeyCode::Down | KeyCode::Char('j') => c = (c + 1).min(n - 1),
                KeyCode::Up | KeyCode::Char('k') => c = c.saturating_sub(1),
                KeyCode::Enter => {
                    left = true;
                    let Some(s) = sessions.get(c) else {
                        ui.modal = None;
                        return Ok(());
                    };
                    if !s.resumable {
                        toast(
                            ui,
                            format!("{} history is view-only on this host", s.provider),
                            true,
                        );
                    } else {
                        ui.modal = Some(Modal::ResumeForm {
                            agent: agent.clone(),
                            provider: s.provider.clone(),
                            id: s.id.clone(),
                            title: s.title.clone(),
                            prompt: TextEditor::new("", true),
                        });
                    }
                }
                _ => {}
            }
            if !left {
                let a = agent.clone();
                let s = sessions.clone();
                let act = active.clone();
                ui.modal = Some(Modal::DialogPicker {
                    agent: a,
                    sessions: s,
                    active: act,
                    cursor: c,
                });
            }
            Ok(())
        }
        Modal::ResumeForm {
            agent,
            provider,
            id,
            title,
            prompt,
        } => {
            let mut p = prompt;
            match key.code {
                KeyCode::Esc => ui.modal = None,
                // An empty prompt would resume the dialog with NOTHING to
                // continue — a wasted dispatch. Honest toast, the form
                // stays (the wave-68 contract: no silent no-ops).
                KeyCode::Enter if p.trim().is_empty() => {
                    toast(
                        ui,
                        "prompt is empty — what should the host continue with?".into(),
                        true,
                    );
                }
                KeyCode::Enter if !p.trim().is_empty() => {
                    ui.modal = None;
                    // Resume in place: the host continues its own dialog with
                    // full context (SessionResume → an autonomous task).
                    match ui.cmd(
                        &agent,
                        drover_core::remote_agents_shared::Command::SessionResume {
                            provider: provider.clone(),
                            id: id.clone(),
                            prompt: p.trim().to_string(),
                        },
                    ) {
                        Ok(drover_core::remote_agents_shared::CommandResult::TaskQueued {
                            id: task,
                        }) => toast(
                            ui,
                            format!(
                                "resumed \"{}\" on {agent} → task {}",
                                shorten(&title, 30),
                                task.chars().take(8).collect::<String>()
                            ),
                            false,
                        ),
                        Ok(_) => toast(ui, "resume queued".into(), false),
                        Err(e) => toast(ui, format!("resume: {e}"), true),
                    }
                }
                _ => {
                    p.handle_key(key);
                    ui.modal = Some(Modal::ResumeForm {
                        agent,
                        provider,
                        id,
                        title,
                        prompt: p,
                    });
                }
            }
            Ok(())
        }
        Modal::SearchForm { agent, query } => {
            let mut q = query;
            match key.code {
                KeyCode::Esc => ui.modal = None,
                KeyCode::Enter if !q.trim().is_empty() => {
                    // The host's own BM25 index answers — ranked, snippeted.
                    let hits = match ui.cmd(
                        &agent,
                        drover_core::remote_agents_shared::Command::SessionSearch {
                            query: q.trim().to_string(),
                            providers: Vec::new(),
                            limit: Some(30),
                        },
                    ) {
                        Ok(drover_core::remote_agents_shared::CommandResult::SessionSearch {
                            hits,
                        }) => hits,
                        Ok(_) => Vec::new(),
                        Err(e) => {
                            toast(ui, format!("search: {e}"), true);
                            return Ok(());
                        }
                    };
                    if hits.is_empty() {
                        ui.modal = Some(Modal::Info {
                            title: " history search ".into(),
                            body: format!("no hits for {:?} on {agent}", q.trim()),
                            scroll: 0,
                        });
                    } else {
                        ui.modal = Some(Modal::SearchHits {
                            agent: agent.clone(),
                            hits,
                            cursor: 0,
                        });
                    }
                }
                _ => {
                    q.handle_key(key);
                    ui.modal = Some(Modal::SearchForm { agent, query: q });
                }
            }
            Ok(())
        }
        Modal::SearchHits {
            agent,
            hits,
            cursor,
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
                KeyCode::Enter => {
                    left = true;
                    // Jump to the cited context: a window around the hit.
                    let Some(h) = hits.get(c) else {
                        ui.modal = None;
                        return Ok(());
                    };
                    match ui.cmd(
                        &agent,
                        drover_core::remote_agents_shared::Command::SessionGet {
                            provider: h.provider.clone(),
                            id: h.session_id.clone(),
                            around_seq: Some(h.seq),
                            window: Some(6),
                        },
                    ) {
                        Ok(
                            drover_core::remote_agents_shared::CommandResult::SessionTranscript {
                                messages,
                            },
                        ) => {
                            let (a, hs) = (agent.clone(), hits.clone());
                            ui.modal = Some(Modal::TranscriptView {
                                agent: a,
                                hits: hs,
                                cursor: c,
                                messages,
                            });
                        }
                        Ok(_) => {}
                        Err(e) => toast(ui, format!("transcript: {e}"), true),
                    }
                }
                _ => {}
            }
            if !left {
                let (a, hs) = (agent.clone(), hits.clone());
                ui.modal = Some(Modal::SearchHits {
                    agent: a,
                    hits: hs,
                    cursor: c,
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
            job,
        } => {
            let mut sc = scroll;
            let mut hh = hx;
            let mut left = false;
            match key.code {
                KeyCode::Esc => {
                    ui.modal = None;
                    left = true;
                }
                KeyCode::Down | KeyCode::Char('j') => sc = sc.saturating_add(1),
                KeyCode::Up | KeyCode::Char('k') => sc = sc.saturating_sub(1),
                KeyCode::PageDown | KeyCode::Char(' ') => {
                    sc = sc.saturating_add(crate::transcript::TRANSCRIPT_PAGE)
                }
                KeyCode::PageUp => sc = sc.saturating_sub(crate::transcript::TRANSCRIPT_PAGE),
                KeyCode::Home | KeyCode::Char('g') => sc = 0,
                // Render clamps against the real total; usize::MAX lands on the last page.
                KeyCode::End | KeyCode::Char('G') => sc = usize::MAX,
                KeyCode::Left => hh = hh.saturating_sub(1),
                KeyCode::Right => hh = hh.saturating_add(1),
                _ => {}
            }
            if !left {
                ui.modal = Some(Modal::TaskTranscript {
                    wf_name,
                    agent,
                    task,
                    scroll: sc,
                    hx: hh,
                    verify,
                    job,
                });
            }
            Ok(())
        }
        Modal::Info {
            title,
            body,
            mut scroll,
        } => {
            // The help is LONGER than the modal: j/k/PgUp/PgDn/g/G scroll
            // it (the transcript's pattern); esc still closes for real —
            // the close arms RETURN (the invisible-modal class: a closed
            // modal must never be re-created).
            let max = body.lines().count().saturating_sub(INFO_VISIBLE);
            match key.code {
                KeyCode::Esc => {
                    ui.modal = None;
                    return Ok(());
                }
                KeyCode::Down | KeyCode::Char('j') => scroll = (scroll + 1).min(max),
                KeyCode::Up | KeyCode::Char('k') => scroll = scroll.saturating_sub(1),
                KeyCode::PageDown => scroll = (scroll + 10).min(max),
                KeyCode::PageUp => scroll = scroll.saturating_sub(10),
                KeyCode::Home | KeyCode::Char('g') => scroll = 0,
                KeyCode::End | KeyCode::Char('G') => scroll = max,
                _ => {
                    ui.modal = None;
                    return Ok(());
                }
            }
            ui.modal = Some(Modal::Info {
                title: title.clone(),
                body: body.clone(),
                scroll,
            });
            Ok(())
        }
        Modal::Settings { .. } => {
            // Read-only: any key (esc, enter, an arrow — anything) closes,
            // and never re-creates the modal (guard: key_close_tests).
            ui.modal = None;
            Ok(())
        }
        Modal::PaneForm {
            field,
            agent,
            name,
            cli_idx,
        } => {
            let (mut f, mut a, mut n, mut ci) = (field, agent, name, cli_idx);
            let clis = detect_cli_templates(&models::ReqCmd(&ui.req), a.trim());
            let mut fields: [&mut TextEditor; 2] = [&mut a, &mut n];
            let n_rows = 3usize; // agent, name, cli picker
            let mut action = None;
            match key.code {
                KeyCode::Down | KeyCode::Tab => f = (f + 1) % n_rows,
                KeyCode::Up | KeyCode::BackTab => f = f.saturating_sub(1),
                KeyCode::Left if f == 2 => {
                    // previous offered CLI
                    let pos = clis.iter().position(|&x| x == ci).unwrap_or(0);
                    ci = clis[pos.saturating_sub(1)];
                }
                KeyCode::Right if f == 2 => {
                    let pos = clis.iter().position(|&x| x == ci).unwrap_or(0);
                    ci = *clis.get((pos + 1).min(clis.len() - 1)).unwrap_or(&0);
                }
                KeyCode::Char(' ') if f == 2 => {
                    let pos = clis.iter().position(|&x| x == ci).unwrap_or(0);
                    ci = *clis.get((pos + 1) % clis.len().max(1)).unwrap_or(&0);
                }
                KeyCode::Esc => {
                    ui.modal = None;
                }
                KeyCode::Enter => {
                    ui.modal = None;
                    action = Some((a.trim().to_string(), n.trim().to_string(), ci));
                }
                _ => {
                    if let Some(b) = fields.get_mut(f) {
                        b.handle_key(key);
                    }
                }
            }
            if let Some((agent_s, name_s, ci)) = action {
                // Default name = the CLI's name (typing one is optional).
                let name_s = if name_s.is_empty() {
                    CLI_TEMPLATES
                        .get(ci)
                        .map(|(n, _)| n.to_string())
                        .unwrap_or_else(|| "pane".into())
                } else {
                    name_s
                };
                let command = CLI_TEMPLATES
                    .get(ci)
                    .map(|(_, c)| c.to_string())
                    .unwrap_or_default();
                let cmd_opt = if command.is_empty() {
                    None
                } else {
                    Some(command)
                };
                match ui.cmd(
                    &agent_s,
                    drover_core::remote_agents_shared::Command::PaneStart {
                        name: name_s.clone(),
                        command: cmd_opt,
                        cwd: None,
                    },
                ) {
                    Ok(_) => {
                        toast(
                            ui,
                            format!("pane '{name_s}' ({}) on {agent_s}", cli_label(ci)),
                            false,
                        );
                        ui.refresh_panes();
                        ui.refresh_screen();
                    }
                    Err(e) => toast(ui, format!("start pane: {e}"), true),
                }
            } else if ui.modal.is_some() {
                ui.modal = Some(Modal::PaneForm {
                    field: f,
                    agent: a,
                    name: n,
                    cli_idx: ci,
                });
            }
            Ok(())
        }
        Modal::ArmForm(f) => {
            let (
                mut fld,
                mut nm,
                mut ds,
                mut pr,
                mut vf,
                mut vo,
                mut mi,
                mut wk,
                mut ja,
                mut g,
                mut sr,
            ) = (
                f.field,
                f.name,
                f.dst,
                f.prompt,
                f.verify,
                f.verify_on,
                f.max_iter,
                f.wake_in,
                f.join_any,
                f.gate,
                f.src,
            );
            // name · dst · prompt · verify · verify-on · max-iter · wake-in ·
            // src are TextEditors; join (7) and gate (9) toggle.
            let mut fields: [&mut TextEditor; 8] = [
                &mut nm, &mut ds, &mut pr, &mut vf, &mut vo, &mut mi, &mut wk, &mut sr,
            ];
            let n_fields = 10usize; // name · dst · prompt · verify · verify-on · max-iter · wake-in · join · src · gate
                                    // ctrl+n: jump to the GATE row from anywhere — the submit-
                                    // adjacent, always-actionable row. Wave 52's friction: counting
                                    // Tabs across 9 fields.
            if ctrl && code == KeyCode::Char('n') {
                fld = 9;
            }
            match key.code {
                KeyCode::Down | KeyCode::Tab => fld = (fld + 1) % n_fields,
                KeyCode::Up | KeyCode::BackTab => fld = fld.saturating_sub(1),
                KeyCode::Char(' ') | KeyCode::Left | KeyCode::Right if fld == 7 => {
                    ja = !ja;
                }
                KeyCode::Char(' ') if fld == 9 => {
                    g = !g;
                }
                // P3 #10/37: the src row opens live tasks; Tab cycles hosts.
                KeyCode::Char('p') if fld == 8 => {
                    let dst = ds.trim().to_string();
                    if dst.is_empty() {
                        toast(
                            ui,
                            "set dst first — pick sources from its tasks".into(),
                            true,
                        );
                    } else {
                        open_src_picker(
                            ui,
                            ArmFormData {
                                field: fld,
                                name: nm,
                                dst: ds,
                                prompt: pr,
                                verify: vf,
                                verify_on: vo,
                                max_iter: mi,
                                wake_in: wk,
                                join_any: ja,
                                gate: g,
                                src: sr,
                            },
                            &dst,
                        );
                    }
                    return Ok(());
                }
                KeyCode::Esc => {
                    ui.modal = None;
                    return Ok(());
                }
                KeyCode::Enter => {
                    // CLI parity (`--max-iter`): the verify-loop budget;
                    // empty = 1 (single pass). Garbage stays in the form.
                    let mi_text = mi.to_string().trim().to_string();
                    let max_iter = if mi_text.is_empty() {
                        Some(1u32)
                    } else {
                        match mi_text.parse::<u32>() {
                            Ok(n) if n >= 1 => Some(n),
                            _ => {
                                toast(
                                    ui,
                                    "max iter: a number ≥ 1 (empty = single pass)".into(),
                                    true,
                                );
                                return Ok(());
                            }
                        }
                    };
                    // CLI parity (`--wake-in`): seconds until the deadline;
                    // empty = no timer. Garbage stays in the form, honestly.
                    let wake_secs = wk.to_string().trim().to_string();
                    let wake_in = if wake_secs.is_empty() {
                        Some(0u64)
                    } else {
                        match wake_secs.parse::<u64>() {
                            Ok(s) => Some(s),
                            Err(_) => {
                                toast(ui, "wake in: seconds (empty = no timer)".into(), true);
                                return Ok(());
                            }
                        }
                    };
                    // submit — the src buffer becomes Workflow.sources.
                    ui.modal = None;
                    let src_text = sr.to_string();
                    // P3 #10-dobor: don't drop malformed src tokens silently.
                    let skipped = crate::src_picker::skipped_tokens(&src_text);
                    let sources = crate::src_picker::parse_sources_text(&src_text);
                    let wf = Workflow {
                        id: uuid::Uuid::new_v4().to_string(),
                        name: nm.trim().to_string(),
                        sources,
                        join: if ja {
                            drover_core::Join::Any
                        } else {
                            drover_core::Join::All
                        },
                        dst_agent: ds.trim().to_string(),
                        prompt: pr.trim().to_string(),
                        verify: if vf.trim().is_empty() {
                            None
                        } else {
                            Some(drover_core::VerifyStep {
                                // Empty verify-on = the dst host (the CLI's
                                // default too).
                                agent: if vo.trim().is_empty() {
                                    ds.trim().to_string()
                                } else {
                                    vo.trim().to_string()
                                },
                                command: vf.trim().to_string(),
                            })
                        },
                        max_iterations: max_iter.unwrap_or(1),
                        require_gate: g,
                        state: "armed".into(),
                        iterations: 0,
                        fired_task: None,
                        note: None,
                        created_at: drover_core::now_ms(),
                        state_changed_at: drover_core::now_ms(),
                        // The CLI's `--wake-in`: fire at now + seconds even
                        // with the join unmet (0 → the next tick).
                        wake_at: wake_in.map(|s| {
                            drover_core::workflow::wake_deadline(drover_core::now_ms(), s)
                        }),
                    };
                    match ui.store.insert(&wf) {
                        Ok(true) => {
                            toast(ui, format!("armed '{}'", wf.name), false);
                            if !skipped.is_empty() {
                                toast(
                                    ui,
                                    format!(
                                        "skipped malformed sources: {} — use agent:task",
                                        skipped.join(" ")
                                    ),
                                    true,
                                );
                            }
                            let _ = ui.wake.try_send(());
                        }
                        Ok(false) => toast(ui, "workflow id exists".into(), true),
                        Err(e) => toast(ui, format!("arm: {e}"), true),
                    }
                    return Ok(());
                }
                KeyCode::Char(' ') => {
                    // The join (7) and gate (9) rows have no editor: map
                    // the field index onto the 8-slot editor array. The
                    // unmapped rows (ctrl+n's gate jump) skip the editor
                    // but still reconstruct below — the field change (the
                    // jump itself) must survive the key.
                    let ai = match fld {
                        0..=6 => Some(fld),
                        8 => Some(7),
                        _ => None,
                    };
                    if let Some(ai) = ai {
                        if let Some(b) = fields.get_mut(ai) {
                            b.insert(" ");
                        }
                    }
                }
                _ => {
                    let ai = match fld {
                        0..=6 => Some(fld),
                        8 => Some(7),
                        _ => None,
                    };
                    if let Some(ai) = ai {
                        if let Some(b) = fields.get_mut(ai) {
                            b.handle_key(key);
                        }
                    }
                }
            }
            ui.modal = Some(Modal::ArmForm(ArmFormData {
                field: fld,
                name: nm,
                dst: ds,
                prompt: pr,
                verify: vf,
                verify_on: vo,
                max_iter: mi,
                wake_in: wk,
                join_any: ja,
                gate: g,
                src: sr,
            }));
            Ok(())
        }
        Modal::SrcPicker(mut p) => {
            let n = p.tasks.len();
            // Return path: Some(form) = back to the arm form (which is VISIBLE
            // again — the picker is gone, so it can never eat keys); None =
            // stay in the picker. `g` merges the picks, Esc returns unchanged.
            let mut back: Option<ArmFormData> = None;
            match key.code {
                KeyCode::Esc => back = Some(p.form.clone()),
                KeyCode::Down | KeyCode::Char('j') => {
                    p.cursor = (p.cursor + 1).min(n.saturating_sub(1));
                }
                KeyCode::Up | KeyCode::Char('k') => p.cursor = p.cursor.saturating_sub(1),
                KeyCode::Enter | KeyCode::Char(' ') => {
                    if let Some(t) = p.tasks.get(p.cursor) {
                        let src = drover_core::SourceRef {
                            agent: p.agent.clone(),
                            task: t.id.clone(),
                        };
                        p.picked = crate::src_picker::toggle_source(&p.picked, &src);
                    }
                }
                KeyCode::Char('g') => {
                    let mut f = p.form.clone();
                    let merged =
                        crate::src_picker::append_sources_to_text(&f.src.to_string(), &p.picked);
                    f.src = TextEditor::from(merged.as_str());
                    back = Some(f);
                }
                // P3 #10-добор: cycle to the next command-capable host and
                // list ITS live tasks. Same sync wire call as the open path.
                KeyCode::Tab => {
                    if let Some(next) = crate::src_picker::next_host(&p.hosts, &p.agent) {
                        match ui.cmd(&next, drover_core::remote_agents_shared::Command::TaskList) {
                            Ok(drover_core::remote_agents_shared::CommandResult::TaskList {
                                tasks,
                            }) => {
                                if let Some(i) = p.hosts.iter().position(|h| *h == next) {
                                    p.host_idx = i;
                                }
                                p.agent = next;
                                p.tasks = tasks;
                                p.cursor = 0;
                            }
                            Ok(_) => toast(ui, format!("{next}: no task list (old host?)"), true),
                            Err(e) => toast(ui, format!("{next}: {e}"), true),
                        }
                    }
                }
                _ => {}
            }
            match back {
                Some(f) => ui.modal = Some(Modal::ArmForm(f)),
                None => ui.modal = Some(Modal::SrcPicker(p)),
            }
            Ok(())
        }
        Modal::SendForm {
            field,
            to,
            topic,
            payload,
        } => {
            let (mut f, mut t, mut tp, mut pl) = (field, to, topic, payload);
            let mut fields: [&mut TextEditor; 3] = [&mut t, &mut tp, &mut pl];
            match form3(&mut f, &mut fields[..], key) {
                None => {
                    ui.modal = None;
                }
                Some(()) if key.code == KeyCode::Enter => {
                    // An empty payload would hand the agent an empty prompt
                    // (a wasted run); an empty `to` would queue an
                    // undeliverable envelope. Honest toasts, the form stays.
                    if t.trim().is_empty() {
                        toast(ui, "to is empty — who receives this?".into(), true);
                        return Ok(());
                    }
                    if pl.trim().is_empty() {
                        toast(ui, "payload is empty — nothing to send".into(), true);
                        return Ok(());
                    }
                    ui.modal = None;
                    let from = ui.board.blocking_read().me.clone();
                    let topic_s = if tp.trim().is_empty() {
                        "msg".into()
                    } else {
                        tp.trim().to_string()
                    };
                    match ui
                        .store
                        .queue_envelope(t.trim(), &topic_s, pl.trim(), &from)
                    {
                        Ok(env) => {
                            toast(ui, format!("message → {}", env.to_agent), false);
                            let _ = ui.wake.try_send(());
                        }
                        Err(e) => toast(ui, format!("send: {e}"), true),
                    }
                }
                Some(()) => {
                    ui.modal = Some(Modal::SendForm {
                        field: f,
                        to: t,
                        topic: tp,
                        payload: pl,
                    });
                }
            }
            Ok(())
        }
        Modal::ModelPicker {
            agent,
            kind,
            models: list,
            current,
            cursor,
            job,
        } => {
            let n = list.len();
            // BACKLOG #15: while the list loads (or is somehow empty) there
            // is nothing to move over or pick — j/k must not underflow on
            // n == 0, and Enter must not write an empty model.
            let loading = job.is_some();
            let mut c = cursor;
            // Esc/⏎ close the picker — the re-create at the bottom of this arm
            // must not resurrect it (that made the picker unclosable: it kept
            // swallowing every key while looking like a normal screen).
            let mut closed = false;
            match key.code {
                KeyCode::Esc => {
                    ui.modal = None;
                    closed = true;
                }
                KeyCode::Down | KeyCode::Char('j') if !loading && n > 0 => c = (c + 1).min(n - 1),
                KeyCode::Up | KeyCode::Char('k') if !loading && n > 0 => c = c.saturating_sub(1),
                KeyCode::Enter => {
                    ui.modal = None;
                    closed = true;
                    let pick = list.get(c).cloned();
                    let Some(pick) = pick else {
                        return Ok(());
                    };
                    let det = models::detect(&models::ReqCmd(&ui.req), &agent)
                        .ok()
                        .and_then(|l| l.into_iter().find(|d| d.kind == kind))
                        .unwrap_or(models::Detected {
                            kind,
                            home: String::new(),
                        });
                    match models::set_model(&models::ReqCmd(&ui.req), &agent, &det, &pick) {
                        Ok(()) => toast(ui, format!("{} model → {}", kind.as_str(), pick), false),
                        Err(e) => toast(ui, format!("set model: {e}"), true),
                    }
                }
                _ => {
                    // Filter-as-you-type? v0: keep the cursor model simple.
                    // Any char jumps to the first prefix match.
                    if let KeyCode::Char(ch) = key.code {
                        if let Some(pos) = list
                            .iter()
                            .position(|m| m.starts_with(&ch.to_lowercase().to_string()))
                            .or_else(|| {
                                list.iter().position(|m| {
                                    m.to_lowercase().starts_with(&ch.to_lowercase().to_string())
                                })
                            })
                        {
                            c = pos;
                        }
                    }
                    ui.modal = Some(Modal::ModelPicker {
                        agent,
                        kind,
                        models: list,
                        current,
                        cursor: c,
                        job,
                    });
                    return Ok(());
                }
            }
            if !closed {
                ui.modal = Some(Modal::ModelPicker {
                    agent,
                    kind,
                    models: list,
                    current,
                    cursor: c,
                    job,
                });
            }
            Ok(())
        }
        Modal::ModelForm { agent, kind, value } => {
            let mut v = value;
            match key.code {
                KeyCode::Esc => ui.modal = None,
                KeyCode::Enter => {
                    ui.modal = None;
                    let det = models::detect(&models::ReqCmd(&ui.req), &agent)
                        .ok()
                        .and_then(|l| l.into_iter().find(|d| d.kind == kind))
                        .unwrap_or(models::Detected {
                            kind,
                            home: String::new(),
                        });
                    match models::set_model(&models::ReqCmd(&ui.req), &agent, &det, v.trim()) {
                        Ok(()) => {
                            toast(ui, format!("{} model → {}", kind.as_str(), v.trim()), false)
                        }
                        Err(e) => toast(ui, format!("set model: {e}"), true),
                    }
                }
                _ => {
                    v.handle_key(key);
                    ui.modal = Some(Modal::ModelForm {
                        agent,
                        kind,
                        value: v,
                    });
                }
            }
            Ok(())
        }
        Modal::KeyForm {
            agent,
            kind,
            provider,
            value,
        } => {
            let mut v = value;
            match key.code {
                KeyCode::Esc => ui.modal = None,
                KeyCode::Enter => {
                    ui.modal = None;
                    let det = models::detect(&models::ReqCmd(&ui.req), &agent)
                        .ok()
                        .and_then(|l| l.into_iter().find(|d| d.kind == kind))
                        .unwrap_or(models::Detected {
                            kind,
                            home: String::new(),
                        });
                    match models::set_key(
                        &models::ReqCmd(&ui.req),
                        &agent,
                        &det,
                        v.trim(),
                        &provider,
                    ) {
                        Ok(()) => toast(
                            ui,
                            format!(
                                "{} {} key → {}",
                                kind.as_str(),
                                provider,
                                models::mask_key(v.trim())
                            ),
                            false,
                        ),
                        Err(e) => toast(ui, format!("set key: {e}"), true),
                    }
                }
                _ => {
                    v.handle_key(key);
                    ui.modal = Some(Modal::KeyForm {
                        agent,
                        kind,
                        provider,
                        value: v,
                    });
                }
            }
            Ok(())
        }
    }
}

fn do_action(ui: &mut Ui, action: Action) {
    match action {
        Action::KillPane { agent, target } => {
            let _ = target;
            let _ = agent;
            // kill by starting a fresh pane list (kill via modal already done)
        }
        Action::CancelWorkflow { id } => {
            if ui.store.cancel(&id).unwrap_or(false) {
                toast(ui, format!("cancelled {id}"), false);
                let _ = ui.wake.try_send(());
            }
        }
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
    use std::io::Write as _;
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(&bytes);
    let _ = out.flush();
}

fn toast(ui: &mut Ui, text: String, err: bool) {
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
fn board_rows(board: &Board) -> Vec<(Workflow, &'static str)> {
    let label = |s: &str| match WfState::parse(s) {
        Some(WfState::NeedsHuman { .. }) => "NEEDS YOU",
        Some(WfState::Fired) => "running",
        Some(WfState::Verifying) => "verifying",
        Some(WfState::Armed) | Some(WfState::Approved) => "waiting",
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

fn render(f: &mut ratatui::Frame, board: &Board, ui: &mut Ui) {
    let [header, body, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(4),
        Constraint::Length(1),
    ])
    .areas(f.area());

    // Header: brand · room · link · counts · view · NEEDS YOU (the one loud
    // thing on screen, compozy's rule).
    {
        let link = if board.connected {
            Span::styled("●", Style::new().fg(PAL.green))
        } else {
            Span::styled("○ offline", Style::new().fg(PAL.red))
        };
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
        let mut spans = vec![
            Span::styled("drover", Style::new().bold().fg(PAL.accent)),
            Span::raw("  "),
            Span::styled(board.title(), Style::new().fg(PAL.subtext)),
            Span::raw("  "),
            link,
            Span::styled(
                format!("  {} hosts · {} active", board.agents.len(), running),
                Style::new().fg(PAL.subtext),
            ),
            Span::raw("   "),
            Span::styled(
                format!("[{}] ", ui.view.title()),
                Style::new().fg(PAL.accent).bold(),
            ),
        ];
        if needs > 0 {
            spans.push(Span::styled(
                format!(" !! {needs} need{} you ", if needs == 1 { "s" } else { "" }),
                Style::new().bg(PAL.red).fg(PAL.on_accent).bold(),
            ));
            spans.push(Span::raw(" "));
        }
        if ui.view != View::Screen {
            spans.push(Span::styled(
                "ctrl+k palette · ",
                Style::new().fg(PAL.subtext),
            ));
        }
        spans.push(Span::styled(
            "tab views · F1 help · F3 journal",
            Style::new().fg(PAL.subtext),
        ));
        f.render_widget(Line::from(spans), header);
    }

    match ui.view {
        View::Screen => render_screen(f, board, ui, body),
        View::Workflows => render_workflows(f, board, ui, body),
        View::Hosts => render_hosts(f, board, ui, body),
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
        // Estimated wrapped height (chars over width, at least one line).
        let est: usize = shown
            .iter()
            .map(|t| t.text.chars().count().div_ceil(w as usize))
            .sum();
        let h = (est as u16).min(body.height.saturating_sub(1));
        if h > 0 {
            let area = Rect {
                x: body.x + body.width.saturating_sub(w + 1),
                y: body.y + body.height.saturating_sub(h),
                width: w,
                height: h,
            };
            f.render_widget(Paragraph::new(rows).wrap(Wrap { trim: true }), area);
        }
    }

    // Footer: keys of the moment.
    {
        let spans = match ui.view {
            View::Screen => vec![
                Span::styled(
                    if ui.direct {
                        "DIRECT · ctrl+t compose"
                    } else {
                        "↑↓ agent · ←→ pane · ctrl+t direct"
                    },
                    Style::new().fg(if ui.direct { PAL.peach } else { PAL.subtext }),
                ),
                Span::raw("   type + ⏎ → send into the pane   "),
                Span::styled(
                    "PgUp/PgDn scroll · ctrl+p start · ctrl+k kill",
                    Style::new().fg(PAL.subtext),
                ),
                Span::raw("   2 workflows   "),
                Span::styled("ctrl+q quit", Style::new().fg(PAL.peach)),
            ],
            View::Workflows => vec![
                Span::styled(
                    "j/k move · PgUp/PgDn page · y approve · x cancel · / filter",
                    Style::new().fg(PAL.subtext),
                ),
                Span::raw("   "),
                Span::styled(
                    "a arm · R re-arm · s msg · ⏎ details · t transcript",
                    Style::new().fg(PAL.accent),
                ),
                Span::raw("   esc screen"),
            ],
            View::Hosts => vec![
                Span::styled(
                    "j/k move · ←/→ fold · d re-scan",
                    Style::new().fg(PAL.subtext),
                ),
                Span::raw("   "),
                Span::styled(
                    "⏎ open · / search · m model · K key",
                    Style::new().fg(PAL.accent),
                ),
                Span::raw("   esc screen"),
            ],
        };
        f.render_widget(Line::from(spans), footer);
    }

    if ui.modal.is_some() {
        // render needs &mut to write back a clamped scroll offset.
        let mut modal = ui.modal.take().expect("checked");
        // P2 #9 dobór: the journal modal rereads the live board every frame —
        // it follows the engine/peer as events arrive instead of a frozen
        // open-time snapshot (a cursor pinned at the newest end auto-follows).
        if let Modal::Journal {
            entries, cursor, ..
        } = &mut modal
        {
            crate::journal::refresh(entries, &board.journal, cursor);
        }
        render_modal(f, body, &mut modal);
        ui.modal = Some(modal);
    }
    if let Some(detail) = &ui.detail {
        render_detail(f, board, body, detail);
    }
}

// --- screen view ---------------------------------------------------------

fn render_screen(f: &mut ratatui::Frame, board: &Board, ui: &mut Ui, area: Rect) {
    let [side, main] = Layout::horizontal([Constraint::Length(26), Constraint::Min(8)]).areas(area);

    // Sidebar: agents + NEEDS YOU.
    {
        let [agents_area, needs_area] =
            Layout::vertical([Constraint::Min(3), Constraint::Length(6)]).areas(side);
        ui.hit.agents = agents_area;
        ui.hit.needs = needs_area;
        let items: Vec<ListItem> = board
            .agents
            .iter()
            .enumerate()
            .map(|(i, a)| {
                let dot = if a.autonomous { "●" } else { "·" };
                let selected = i == ui.agent_idx;
                let style = if selected {
                    Style::new().fg(PAL.accent).bold()
                } else {
                    Style::new().fg(PAL.subtext)
                };
                ListItem::new(Line::from(vec![
                    Span::styled(format!("{:>2} ", i + 1), Style::new().fg(PAL.subtext)),
                    Span::styled(a.name.clone(), style),
                    Span::styled(format!(" {dot}"), Style::new().fg(PAL.subtext)),
                ]))
            })
            .collect();
        let list = List::new(items)
            .block(simple_block(" agents "))
            .highlight_style(Style::new().bg(PAL.subtext));
        let mut st = ListState::default();
        st.select(Some(ui.agent_idx));
        f.render_stateful_widget(list, agents_area, &mut st);

        // NEEDS YOU: the loud section.
        let needs: Vec<Workflow> = board
            .workflows
            .iter()
            .filter(|w| w.is_needs_human())
            .cloned()
            .collect();
        let items: Vec<ListItem> = if needs.is_empty() {
            vec![ListItem::new(Line::from(Span::styled(
                "—",
                Style::new().fg(PAL.subtext),
            )))]
        } else {
            needs
                .iter()
                .map(|w| {
                    ListItem::new(Line::from(vec![
                        Span::styled("!! ", Style::new().fg(PAL.red).bold()),
                        Span::styled(w.name.clone(), Style::new().fg(PAL.red).bold()),
                        Span::styled("  (2: workflows, y)", Style::new().fg(PAL.subtext)),
                    ]))
                })
                .collect()
        };
        let list = List::new(items).block(simple_block(" needs you "));
        f.render_widget(list, needs_area);
    }

    // Main: the agent screen + panes strip + input line.
    {
        let [panes_area, screen_area, input_area] = Layout::vertical([
            Constraint::Length(2),
            Constraint::Min(3),
            Constraint::Length(1),
        ])
        .areas(main);

        // Panes strip (of the selected agent).
        let pane_spans: Vec<Span> = if ui.panes.is_empty() {
            // Say why there is nothing: a send-only peer is not a broken one.
            let send_only = board
                .agents
                .get(ui.agent_idx)
                .is_some_and(|a| !a.accepts_commands);
            vec![Span::styled(
                if send_only {
                    " send-only host — it dispatches work but runs nothing (pick another ↑↓)"
                } else {
                    " no panes — ctrl+p to start one"
                },
                Style::new().fg(PAL.subtext),
            )]
        } else {
            let strip_agent = board
                .agents
                .get(ui.agent_idx)
                .map(|a| a.name.clone())
                .unwrap_or_default();
            ui.panes
                .iter()
                .enumerate()
                .flat_map(|(i, p)| {
                    let sel = i == ui.pane_idx;
                    let style = if sel {
                        Style::new().fg(PAL.accent).bold()
                    } else if p.dead {
                        Style::new().fg(PAL.peach)
                    } else {
                        Style::new().fg(PAL.subtext)
                    };
                    // P1.2: agent state icon (unknown = no marker).
                    let state = if p.dead {
                        Some(AgentState::Dead)
                    } else {
                        ui.pane_state(&strip_agent, &p.target)
                    };
                    let mut spans =
                        vec![Span::styled(format!(" {:>2}:{}", i + 1, p.window), style)];
                    if let Some(st) = state {
                        spans.push(Span::styled(
                            format!(" {}", st.icon()),
                            Style::new().fg(state_color(st)),
                        ));
                    }
                    spans
                })
                .collect()
        };
        f.render_widget(Line::from(pane_spans), panes_area);
        ui.hit.panes = panes_area;

        // The screen: the last pane_read, sliced to the viewport at the
        // current scroll offset (0 = live bottom, following the agent).
        let agent_name = board
            .agents
            .get(ui.agent_idx)
            .map(|a| a.name.clone())
            .unwrap_or_default();
        let pane_target = ui.pane().map(|p| p.target.clone()).unwrap_or_default();
        let inner_h = screen_area.height.saturating_sub(2) as usize; // borders
        ui.screen_h = inner_h as u16;
        let all: Vec<String> = ui.screen.lines().map(str::to_string).collect();
        let total = all.len();
        let max_scroll = total.saturating_sub(inner_h) as u16;
        if ui.scroll > max_scroll {
            ui.scroll = max_scroll;
        }
        let end = total.saturating_sub(ui.scroll as usize);
        let start = end.saturating_sub(inner_h);
        // Copy mode: paint selection + cursor over the captured text; the
        // last search query highlights EVERY match on screen (wave 30),
        // not just the one under the cursor.
        let copy_sel = ui
            .copy
            .as_ref()
            .and_then(|c| copy_mode::visual_range(c, &all));
        let copy_cursor = ui.copy.as_ref().map(|c| c.cursor);
        let in_copy = ui.copy.is_some();
        let (needle_chars, hits) = match ui.copy_last.as_ref() {
            Some(q) if !q.is_empty() => (q.chars().count(), copy_mode::all_matches(&all, q)),
            _ => (0, Vec::new()),
        };
        let lines: Vec<Line> = all[start..end]
            .iter()
            .enumerate()
            .map(|(i, l)| {
                if in_copy {
                    let row = start + i;
                    let ranges = copy_mode::match_ranges_for_row(&hits, needle_chars, row);
                    styled_copy_line(l, row, copy_cursor, copy_sel, &ranges)
                } else {
                    Line::from(Span::raw((*l).to_string()))
                }
            })
            .collect();
        let tail = if total > inner_h {
            if ui.scroll == 0 {
                format!(" [{}/{}] ", total, total)
            } else {
                format!(" [-{} of {}] ", ui.scroll, max_scroll)
            }
        } else {
            String::new()
        };
        let copy_badge = if in_copy { " [COPY]" } else { "" };
        // Wave 5: the agent owns the keyboard right now.
        let direct_badge = if ui.direct { " [DIRECT]" } else { "" };
        // P1.2: agent state in the title (icon + label), when known.
        let state_badge = match ui.pane_state(&agent_name, &pane_target) {
            Some(st) => format!(" {} {}", st.icon(), st.label()),
            None => String::new(),
        };
        let title =
            format!(" {agent_name} {pane_target}{tail}{copy_badge}{direct_badge}{state_badge}");
        let screen = Paragraph::new(lines)
            .block(simple_block(&title))
            .wrap(Wrap { trim: false });
        f.render_widget(screen, screen_area);
        // Scrollbar: a 1-column thumb on the screen's right inner edge.
        if max_scroll > 0 {
            let track = Rect {
                x: screen_area.x + screen_area.width.saturating_sub(1),
                y: screen_area.y + 1,
                width: 1,
                height: inner_h as u16,
            };
            let track_h = track.height as usize;
            let thumb_len = ((inner_h * track_h) / total.max(1)).max(1).min(track_h);
            let scrolled = (max_scroll - ui.scroll) as usize;
            let thumb_top = if max_scroll == 0 {
                0
            } else {
                (scrolled * track_h.saturating_sub(thumb_len)) / max_scroll as usize
            };
            let thumb = Rect {
                x: track.x,
                y: track.y + thumb_top as u16,
                width: 1,
                height: thumb_len as u16,
            };
            let bar_style = if ui.scroll > 0 {
                Style::new().fg(PAL.accent)
            } else {
                Style::new().fg(PAL.subtext)
            };
            f.render_widget(Block::new().style(bar_style), thumb);
        }
        // Record the screen rect for wheel/click handling.
        ui.hit.screen = screen_area;

        // The input line (what ⏎ will send). Says WHERE it goes.
        let to = if pane_target.is_empty() {
            "no pane — ctrl+p".to_string()
        } else {
            format!("→ {pane_target}")
        };
        let hint = if ui.scroll > 0 {
            format!(
                "   scrolled -{} · end/ctrl+e live · type to send",
                ui.scroll
            )
        } else {
            "   ⏎ send · esc clear · ctrl+t direct · PgUp scroll".to_string()
        };
        if ui.direct {
            // Direct mode: no local line — the agent has the keyboard.
            f.render_widget(
                Line::from(vec![
                    Span::styled("direct ▏ ", Style::new().fg(PAL.peach).bold()),
                    Span::styled(format!("keys → {pane_target}"), Style::new().fg(PAL.text)),
                    Span::styled(
                        "   Tab/arrows/ctrl+c/Esc go to the agent · ctrl+t compose · ctrl+q quit",
                        Style::new().fg(PAL.subtext),
                    ),
                ]),
                input_area,
            );
        } else if in_copy {
            // Copy mode hides the input line; the hint says the keys. While
            // the `/` prompt is open it IS the line (query + cursor).
            if let Some(q) = ui.copy_search.clone() {
                f.render_widget(
                    Line::from(vec![
                        Span::styled("copy ▏ /", Style::new().fg(PAL.accent).bold()),
                        Span::styled(q, Style::new().fg(PAL.text)),
                        Span::styled("▍", Style::new().fg(PAL.accent)),
                        Span::styled("  ⏎ jump · esc cancel", Style::new().fg(PAL.subtext)),
                    ]),
                    input_area,
                );
            } else {
                let hit = ui
                    .copy_hit
                    .map_or(String::new(), |(i, n)| format!("  ⌕ {}/{}", i + 1, n));
                // The hit indicator rides FIRST: the key list is long (it
                // grew with v/V/shift-arrows) and at a 150-col pane its
                // tail clips — the state must not (wave-75 live find: the
                // jump landed, the operator never saw where).
                f.render_widget(
                    Line::from(vec![
                        Span::styled("copy ▏", Style::new().fg(PAL.accent).bold()),
                        Span::styled(hit, Style::new().fg(PAL.accent)),
                        Span::styled(
                            " hjkl/arrows move · PgUp/PgDn · g/G · / search · n/N next/prev · v select · V lines · shift+arrows extend · y yank · esc exit",
                            Style::new().fg(PAL.subtext),
                        ),
                    ]),
                    input_area,
                );
            }
        } else {
            f.render_widget(
                Line::from(vec![
                    Span::styled("input ▏ ", Style::new().fg(PAL.accent)),
                    Span::raw(ui.input.clone()),
                    Span::styled("▍", Style::new().fg(PAL.accent)),
                    Span::styled(format!(" {to}"), Style::new().fg(PAL.subtext)),
                    Span::styled(hint, Style::new().fg(PAL.subtext)),
                ]),
                input_area,
            );
        }
    }
}

// --- workflows view ------------------------------------------------------

fn render_workflows(f: &mut ratatui::Frame, board: &Board, ui: &mut Ui, area: Rect) {
    // Master–detail, like the hosts view: the board on the left, the
    // selected workflow's full contract on the right — you no longer have to
    // press ⏎ just to learn who holds the next step.
    let (list_area, detail_area) = if area.width >= 90 {
        let [l, r] =
            Layout::horizontal([Constraint::Percentage(58), Constraint::Min(30)]).areas(area);
        (l, Some(r))
    } else {
        (area, None)
    };
    let rows = wf_rows(board, ui);
    let (items, item_of) = wf_items(&rows, ui.wf_idx);
    let title = if ui.wf_filter.is_off() {
        " workflows — the board ".to_string()
    } else {
        let total = board_rows(board).len();
        let shown = rows.len();
        let cursor = if ui.wf_filter.typing { "▕" } else { "" };
        format!(
            " filter · {} {cursor}· {shown} of {total} ",
            ui.wf_filter.query
        )
    };
    let list = List::new(items)
        .block(simple_block(&title))
        .highlight_style(Style::new().bg(PAL.subtext));
    let mut st = ListState::default();
    // Group headers are items too: select the ITEM that holds the workflow
    // (selecting by workflow index highlighted the wrong row).
    st.select(
        item_of
            .get(ui.wf_idx)
            .copied()
            .or(if rows.is_empty() { Some(0) } else { None }),
    );
    f.render_stateful_widget(list, list_area, &mut st);
    ui.hit.wf_list = list_area;
    ui.wf_item_of = item_of;

    if let Some(detail_area) = detail_area {
        let text = rows
            .get(ui.wf_idx)
            .map(|(w, _)| wf_detail(w, board))
            .unwrap_or_else(|| ratatui::text::Text::raw("select a workflow"));
        f.render_widget(
            Paragraph::new(text)
                .wrap(Wrap { trim: false })
                .block(simple_block(" the contract · ⏎ full screen ")),
            detail_area,
        );
    }
}

/// Who holds the next step — the question the board exists to answer.
fn holder(w: &Workflow) -> String {
    match w.state_of() {
        Some(WfState::NeedsHuman { .. }) => "you".into(),
        Some(WfState::Armed) | Some(WfState::Approved) => "sources".into(),
        Some(WfState::Fired) => w.dst_agent.clone(),
        Some(WfState::Verifying) => "verify".into(),
        Some(WfState::Ended { ending }) => ending.as_str().into(),
        None => "?".into(),
    }
}

/// The board's list items + a map from workflow index to item index (group
/// headers are items as well, so the two index spaces differ).
fn wf_items(rows: &[(Workflow, &'static str)], sel: usize) -> (Vec<ListItem<'static>>, Vec<usize>) {
    if rows.is_empty() {
        let item = ListItem::new(Line::from(Span::styled(
            "no workflows — a to arm one",
            Style::new().fg(PAL.subtext),
        )));
        return (vec![item], Vec::new());
    }
    let mut items: Vec<ListItem> = Vec::new();
    let mut item_of: Vec<usize> = Vec::with_capacity(rows.len());
    let mut last_group: Option<&str> = None;
    for (i, (w, group)) in rows.iter().enumerate() {
        if last_group != Some(group) {
            last_group = Some(group);
            let style = match *group {
                "NEEDS YOU" => Style::new().fg(PAL.red).bold(),
                "running" | "verifying" => Style::new().fg(PAL.yellow),
                "waiting" => Style::new().fg(PAL.accent),
                _ => Style::new().fg(PAL.subtext),
            };
            items.push(ListItem::new(Line::from(Span::styled(
                format!("── {group} ──"),
                style,
            ))));
        }
        let selected = i == sel;
        let name_style = if selected {
            Style::new().fg(PAL.accent).bold()
        } else if *group == "NEEDS YOU" {
            Style::new().fg(PAL.red).bold()
        } else {
            Style::new().fg(PAL.text)
        };
        // The note, first line only, clipped to the row (the full text lives
        // in the contract pane on the right).
        let note = w
            .note
            .as_deref()
            .map(|n| shorten(n.lines().next().unwrap_or(""), 34))
            .unwrap_or_default();
        item_of.push(items.len());
        items.push(ListItem::new(Line::from(vec![
            Span::styled(
                if selected { "▸ " } else { "  " },
                Style::new().fg(PAL.accent),
            ),
            Span::styled(w.name.clone(), name_style),
            Span::styled(
                format!("  {} {}·{}", w.join.as_str(), w.sources.len(), w.dst_agent),
                Style::new().fg(PAL.subtext),
            ),
            Span::styled(
                format!(" {}/{}", w.iterations, w.max_iterations),
                Style::new().fg(PAL.subtext),
            ),
            Span::styled(
                format!("  → {}", holder(w)),
                Style::new().fg(if *group == "NEEDS YOU" {
                    PAL.red
                } else {
                    PAL.subtext
                }),
            ),
            Span::styled(format!("  {note}"), Style::new().fg(PAL.subtext)),
        ])));
    }
    (items, item_of)
}

// --- models view ---------------------------------------------------------

fn render_hosts(f: &mut ratatui::Frame, board: &Board, ui: &mut Ui, area: Rect) {
    let [side, detail] =
        Layout::horizontal([Constraint::Length(34), Constraint::Min(8)]).areas(area);

    // The tree, manually windowed so a click maps to exactly one row (a
    // stateful List scrolls itself, which makes row→item guesses wrong).
    let rows = hosts_tree(board, ui);
    if ui.tree_idx >= rows.len() {
        ui.tree_idx = rows.len().saturating_sub(1);
    }
    let inner_h = side.height.saturating_sub(2) as usize;
    let max_offset = rows.len().saturating_sub(inner_h);
    let mut offset = ui.tree_offset.min(max_offset);
    if ui.tree_idx < offset {
        offset = ui.tree_idx;
    } else if inner_h > 0 && ui.tree_idx >= offset + inner_h {
        offset = ui.tree_idx + 1 - inner_h;
    }
    ui.tree_offset = offset;

    let mut lines: Vec<Line> = Vec::with_capacity(inner_h);
    for (i, r) in rows.iter().enumerate().skip(offset).take(inner_h) {
        let selected = i == ui.tree_idx;
        let base = if selected {
            Style::new().fg(PAL.accent).bold()
        } else {
            Style::new().fg(PAL.text)
        };
        let mut spans = vec![Span::styled(
            format!("{}{}", r.prefix, r.caret),
            Style::new().fg(PAL.subtext),
        )];
        // P1.2: agent-state icon on pane rows (unknown = no marker).
        if r.kind == TreeKind::Pane {
            if let Some(pi) = r.pane_idx {
                if let Some(p) = ui.panes.get(pi) {
                    let agent = board
                        .agents
                        .get(r.agent_idx)
                        .map(|a| a.name.as_str())
                        .unwrap_or("");
                    let state = if p.dead {
                        Some(AgentState::Dead)
                    } else {
                        ui.pane_state(agent, &p.target)
                    };
                    if let Some(st) = state {
                        spans.push(Span::styled(
                            format!("{} ", st.icon()),
                            Style::new().fg(state_color(st)),
                        ));
                    }
                }
            }
        }
        spans.push(Span::styled(r.label.clone(), base));
        if !r.detail.is_empty() {
            spans.push(Span::styled(
                format!("  {}", r.detail),
                Style::new().fg(PAL.subtext),
            ));
        }
        if r.kind == TreeKind::Pane {
            if let Some(pi) = r.pane_idx {
                if pi == ui.pane_idx && r.agent_idx == ui.agent_idx {
                    spans.push(Span::styled(" ●", Style::new().fg(PAL.green)));
                }
            }
        }
        lines.push(Line::from(spans));
    }
    if rows.is_empty() {
        lines.push(Line::from(Span::styled(
            "no hosts in the room",
            Style::new().fg(PAL.subtext),
        )));
    }
    f.render_widget(
        Paragraph::new(lines).block(simple_block(" fleet — ←/→ fold · ⏎ open ")),
        side,
    );
    ui.hit.agents = side;

    // Right: the card of the host under the cursor (or of a pane's host).
    let host_ai = rows
        .get(ui.tree_idx)
        .map(|r| r.agent_idx)
        .unwrap_or(ui.agent_idx);
    let mut card = board
        .agents
        .get(host_ai)
        .map(|a| agent_detail_lines(a, board))
        .unwrap_or_default();
    // On a CLI row, lead with that CLI: it is what the verbs act on.
    if let Some(r) = rows.get(ui.tree_idx) {
        if let Some(kind) = r.cli {
            if r.kind == TreeKind::Cli {
                card.insert(
                    0,
                    Line::from(vec![
                        Span::styled("focus ", Style::new().fg(PAL.subtext)),
                        Span::styled(
                            kind.as_str().to_string(),
                            Style::new().fg(PAL.accent).bold(),
                        ),
                        Span::styled("  — m/K act on this CLI", Style::new().fg(PAL.subtext)),
                    ]),
                );
            }
        }
    }
    f.render_widget(
        Paragraph::new(card)
            .block(simple_block(
                " host card — ⏎ dialogs · / search · m model · K key · d re-scan ",
            ))
            .wrap(Wrap { trim: false }),
        detail,
    );
}

fn agent_detail_lines(a: &drover_core::AgentInfo, board: &Board) -> Vec<Line<'static>> {
    let mut lines = vec![
        Line::from(vec![
            Span::styled(a.name.clone(), Style::new().bold().fg(PAL.accent)),
            Span::raw(format!("  ({})", a.id)),
        ]),
        Line::from(format!("mode    {:?}  v{}", a.mode, a.version)),
        Line::from(format!("host    {} · {} / {}", a.hostname, a.os, a.arch)),
        Line::from(format!(
            "caps    autonomous {} · exec {}",
            a.autonomous, a.accepts_commands
        )),
        Line::from(format!(
            "up      {}",
            drover_core::engine::fmt_age(board.updated_at.saturating_sub(a.connected_at)),
        )),
    ];
    // A send-only peer is never scanned (there is nothing to ask it): say so
    // once instead of showing "scanning…" forever. That empty card is what
    // made the hosts view look broken when the cursor sat on drover itself.
    if !a.accepts_commands {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "send-only peer — it dispatches work but runs nothing,",
            Style::new().fg(PAL.peach),
        )));
        lines.push(Line::from(Span::styled(
            "so there are no CLIs or dialogs to show. Pick another host ↑↓.",
            Style::new().fg(PAL.subtext),
        )));
        return lines;
    }
    // CLIs — auto-detected at startup (the engine's scan), never by hand.
    lines.push(Line::from(Span::styled("CLIs", Style::new().bold())));
    match board.detected.get(&a.id) {
        Some(dets) if !dets.is_empty() => {
            for d in dets {
                lines.push(Line::from(format!(
                    "  {:<10} {}",
                    d.kind.as_str(),
                    if d.kind.editable() {
                        "model/key editable"
                    } else {
                        "detected"
                    }
                )));
            }
        }
        Some(_) => lines.push(Line::from(Span::styled(
            "  none found",
            Style::new().fg(PAL.subtext),
        ))),
        None => lines.push(Line::from(Span::styled(
            "  scanning… (auto at startup)",
            Style::new().fg(PAL.subtext),
        ))),
    }
    // Dialogs — the host's existing AI conversations, indexed by its own
    // agent at drover's startup. ⏎ opens the picker (resume), / searches.
    lines.push(Line::from(Span::styled("dialogs", Style::new().bold())));
    if let Some(err) = board.scan_err.get(&a.id) {
        lines.push(Line::from(Span::styled(
            format!("  scan failed: {err}"),
            Style::new().fg(PAL.red),
        )));
        lines.push(Line::from(Span::styled(
            "  d re-scans — a cold index on a big history can pass the 60s wire timeout",
            Style::new().fg(PAL.subtext),
        )));
    }
    match board.sessions.get(&a.id) {
        Some(hs) if !hs.list.is_empty() => {
            for s in hs.list.iter().take(8) {
                let live = hs.active.contains(&s.id);
                let mark = if live {
                    Span::styled(" ●", Style::new().fg(PAL.green))
                } else if !s.resumable {
                    Span::styled(" ◌", Style::new().fg(PAL.subtext))
                } else {
                    Span::raw("  ")
                };
                lines.push(Line::from(vec![
                    Span::styled(format!("  {:<9}", s.provider), Style::new().fg(PAL.subtext)),
                    Span::styled(
                        format!(
                            "{:>7} ",
                            drover_core::engine::fmt_age(
                                board.updated_at.saturating_sub(s.updated)
                            )
                        ),
                        Style::new().fg(PAL.subtext),
                    ),
                    mark,
                    Span::raw(format!(" {}", shorten(&s.title, 44))),
                ]));
            }
            if hs.list.len() > 8 {
                lines.push(Line::from(Span::styled(
                    format!("  … +{} more — ⏎ to pick one", hs.list.len() - 8),
                    Style::new().fg(PAL.subtext),
                )));
            }
        }
        Some(_) => lines.push(Line::from(Span::styled(
            "  none on this host",
            Style::new().fg(PAL.subtext),
        ))),
        None => lines.push(Line::from(Span::styled(
            "  indexing… (auto at startup)",
            Style::new().fg(PAL.subtext),
        ))),
    }
    lines
}

// --- modal rendering ======================================================

/// P1.4 transcript renderer: manual windowing (no re-wrap), scroll clamped
/// to the last full page and written back, title carries name, a hint line
/// tells you the keys. Pure line source: `crate::transcript`. Long lines
/// scroll horizontally with ←/→ (hx clamped to the widest line, so a short
/// transcript can never drift sidewise into empty space).
/// The inbox: rows newest-first + the selected envelope's full detail
/// below (to/from/state, payload, reply). Long content clips at the
/// bottom of the popup — the rows always stay visible at the top.
/// ⏎ from the inbox: one envelope, full-screen and scrollable — long
/// replies read whole (the transcript's windowing pattern).
fn render_envelope_detail(
    f: &mut ratatui::Frame,
    area: Rect,
    env: &drover_core::envelope::Envelope,
    scroll: &mut usize,
) {
    let now = drover_core::now_ms();
    let mut lines: Vec<Line> = Vec::new();
    for l in crate::inbox::inbox_detail(env, now) {
        lines.push(Line::from(Span::styled(
            format!(" {}", l),
            Style::new().fg(PAL.text),
        )));
    }
    let total = lines.len();
    let inner_h = area.height.saturating_sub(2) as usize;
    let body_h = inner_h.max(1);
    *scroll = crate::transcript::clamp_scroll(*scroll, total, body_h);
    let start = *scroll;
    let rows: Vec<Line> = lines.into_iter().skip(start).take(body_h).collect();
    let p = Paragraph::new(rows).wrap(Wrap { trim: false }).block(
        Block::new()
            .borders(Borders::ALL)
            .border_style(Style::new().fg(PAL.border))
            .title(format!(
                " envelope — {} → {} · {} · y yank · j/k PgUp/PgDn scroll · esc inbox ",
                env.from, env.to_agent, env.topic
            )),
    );
    f.render_widget(p, area);
}

fn render_inbox(
    f: &mut ratatui::Frame,
    area: Rect,
    mail: &[drover_core::envelope::Envelope],
    cursor: usize,
    query: &str,
    typing: bool,
) {
    let now = drover_core::now_ms();
    let visible = crate::inbox::inbox_filtered(mail, query);
    let mut lines: Vec<Line> = Vec::new();
    // The filter line: what's typed + how many match (the journal's "N of M").
    lines.push(Line::from(Span::styled(
        if typing {
            format!("filter ▏ {query}▍")
        } else if query.is_empty() {
            "filter ▏ (type to filter — host/topic/reply)".to_string()
        } else {
            format!("filter ▏ {query}  ·  {} of {}", visible.len(), mail.len())
        },
        Style::new().fg(PAL.subtext),
    )));
    // The rows window: keep the cursor visible, cap at 12 rows so the
    // detail below always has room (the journal's window_start).
    let row_start = crate::journal::window_start(cursor, 12);
    // Build ONLY the windowed rows: a long inbox (hundreds) must not
    // render every line every frame.
    let window: Vec<&drover_core::envelope::Envelope> =
        visible.iter().skip(row_start).take(12).collect();
    for (i, l) in crate::inbox::inbox_lines_ref(window, now)
        .iter()
        .enumerate()
    {
        let sel = row_start + i == cursor;
        lines.push(Line::from(Span::styled(
            format!(" {} ", l),
            if sel {
                Style::new().fg(PAL.accent).bold()
            } else {
                Style::new().fg(PAL.text)
            },
        )));
    }
    if let Some(e) = visible.get(cursor) {
        lines.push(Line::from(""));
        for l in crate::inbox::inbox_detail(e, now) {
            lines.push(Line::from(Span::styled(
                format!(" {}", l),
                Style::new().fg(PAL.text),
            )));
        }
    }
    let p = Paragraph::new(lines).wrap(Wrap { trim: false }).block(
        Block::new()
            .borders(Borders::ALL)
            .border_style(Style::new().fg(PAL.border))
            .title(format!(
                " inbox — {} envelope(s) · j/k move · esc close ",
                mail.len()
            )),
    );
    f.render_widget(p, area);
}

#[allow(clippy::too_many_arguments)] // a renderer needs its inputs
fn render_task_transcript(
    f: &mut ratatui::Frame,
    area: Rect,
    wf_name: &str,
    agent: &str,
    task: Option<&drover_core::remote_agents_shared::AutonomousTask>,
    scroll: &mut usize,
    hx: &mut usize,
    verify: &[String],
) {
    let Some(task) = task else {
        // BACKLOG #15: the wire read runs on a detached worker — this frame
        // is the honest "on its way", not a lie about the task.
        let rows = vec![
            Line::from(Span::styled(
                format!("loading transcript from {agent}…"),
                Style::new().fg(PAL.subtext),
            )),
            Line::from(""),
            Line::from(Span::styled("esc cancel", Style::new().fg(PAL.subtext))),
        ];
        let p = Paragraph::new(rows).block(
            Block::new()
                .borders(Borders::ALL)
                .border_style(Style::new().fg(PAL.accent))
                .title(format!(" task transcript — {wf_name} ")),
        );
        f.render_widget(p, area);
        return;
    };
    let lines = crate::transcript::transcript_lines(task, drover_core::now_ms());
    // P1.4 dobór: the verify journal rides below the task's own output —
    // the WHY behind the verdict (command, exit code, output tail).
    let mut lines = lines;
    lines.extend(verify.iter().cloned());
    let total = lines.len();
    // Inside the border: a head line + a hint line + the windowed body.
    let inner_h = area.height.saturating_sub(2) as usize;
    let body_h = inner_h.saturating_sub(2).max(1);
    let inner_w = area.width.saturating_sub(2) as usize;
    *scroll = crate::transcript::clamp_scroll(*scroll, total, body_h);
    let widest = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
    *hx = crate::hscroll::clamp_h(*hx, widest, inner_w);
    let mut rows: Vec<Line> = Vec::with_capacity(body_h + 2);
    let head = format!("agent {agent} · task {}", task.id);
    rows.push(Line::from(Span::styled(head, Style::new().fg(PAL.subtext))));
    for l in lines.iter().skip(*scroll).take(body_h) {
        rows.push(Line::from(crate::hscroll::window(l, *hx, inner_w)));
    }
    rows.push(Line::from(Span::styled(
        if *hx > 0 {
            format!(
                "esc close · ↑↓/j/k scroll · ←/→ hscroll · PgUp/PgDn page · g/G top/end · x{}+ · {}/{}",
                *hx,
                *scroll + 1,
                total.max(1)
            )
        } else {
            format!(
                "esc close · ↑↓/j/k scroll · ←/→ hscroll · PgUp/PgDn page · g/G top/end · {}/{}",
                *scroll + 1,
                total.max(1)
            )
        },
        Style::new().fg(PAL.subtext),
    )));
    let p = Paragraph::new(rows).block(
        Block::new()
            .borders(Borders::ALL)
            .border_style(Style::new().fg(PAL.accent))
            .title(format!(" task transcript — {wf_name} ")),
    );
    f.render_widget(p, area);
}

/// Render the command palette (P2 #5): a query line, then the filtered
/// commands with the selected one highlighted and its key hint right-aligned.
fn render_palette(
    f: &mut ratatui::Frame,
    area: Rect,
    items: &[Cmd],
    query: &str,
    cursor: &mut usize,
) {
    let filtered = palette::cmd_filter(items, query);
    let n = filtered.len();
    *cursor = palette::clamp_cursor(*cursor, n);

    let inner_h = area.height.saturating_sub(2) as usize;
    let body_h = inner_h.saturating_sub(3).max(1);
    let mut rows: Vec<Line> = Vec::with_capacity(body_h + 3);
    rows.push(Line::from(Span::styled(
        format!(" {query}▕  {n} of {}", palette::cmd_filter(items, "").len()),
        Style::new().fg(PAL.accent).bold(),
    )));
    for (i, cmd) in filtered.iter().enumerate().take(body_h) {
        if i == *cursor {
            let mut spans = vec![
                Span::styled(" ▸ ", Style::new().fg(PAL.accent)),
                Span::styled(cmd.label, Style::new().fg(PAL.accent).bold()),
            ];
            spans.push(Span::raw(" ".repeat(2)));
            spans.push(Span::styled(
                shorten(cmd.hint, 8),
                Style::new().fg(PAL.subtext),
            ));
            rows.push(Line::from(spans));
        } else {
            rows.push(Line::from(Span::styled(
                format!("   {}", cmd.label),
                Style::new().fg(PAL.text),
            )));
        }
    }
    rows.push(Line::from(Span::styled(
        "type to filter · ↑↓/j/k pick · ⏎ run · esc close",
        Style::new().fg(PAL.subtext),
    )));
    let p = Paragraph::new(rows).block(
        Block::new()
            .borders(Borders::ALL)
            .border_style(Style::new().fg(PAL.accent))
            .title(" command palette "),
    );
    f.render_widget(p, area);
}

/// Render the event journal (P2 #9): a query line, then the windowed event
/// rows with the selected one highlighted. Newest on top (the board reports
/// newest first); age is relative — seconds matter, the journal is read right
/// after the fact.
fn render_journal(
    f: &mut ratatui::Frame,
    area: Rect,
    entries: &[drover_core::board::JournalLine],
    query: &str,
    cursor: &mut usize,
    hx: &mut usize,
) {
    let filtered = crate::journal::visible(entries, query);
    let n = filtered.len();
    *cursor = crate::journal::clamp_cursor(*cursor, n);

    let inner_h = area.height.saturating_sub(2) as usize;
    let body_h = inner_h.saturating_sub(3).max(1);
    let start = crate::journal::window_start(*cursor, body_h);
    let now = drover_core::now_ms();
    // P2 #9 dobór: ←/→ scroll long lines horizontally. The row prefix is
    // 27 cols (▸ / age / host); the line gets the rest. hx clamps against
    // the widest VISIBLE line (a narrowed filter re-clamps — no drift).
    let inner_w = area.width.saturating_sub(2) as usize;
    const PREFIX: usize = 2 + 9 + 16;
    let line_w = inner_w.saturating_sub(PREFIX);
    let widest = filtered
        .iter()
        .map(|e| e.line.chars().count())
        .max()
        .unwrap_or(0);
    *hx = crate::hscroll::clamp_h(*hx, widest, line_w);
    let mut rows: Vec<Line> = Vec::with_capacity(body_h + 3);
    rows.push(Line::from(Span::styled(
        format!(" {query}▕  {n} of {}", entries.len()),
        Style::new().fg(PAL.accent).bold(),
    )));
    for (i, e) in filtered.iter().enumerate().skip(start).take(body_h) {
        let host = e.agent.as_deref().unwrap_or("relay");
        let age = crate::journal::age(now.saturating_sub(e.t));
        let sel = i == *cursor;
        rows.push(Line::from(vec![
            Span::styled(if sel { "▸ " } else { "  " }, Style::new().fg(PAL.accent)),
            Span::styled(format!("{age:>8} "), Style::new().fg(PAL.subtext)),
            Span::styled(
                format!("{:<16}", host),
                if sel {
                    Style::new().fg(PAL.accent).bold()
                } else {
                    Style::new().fg(PAL.accent)
                },
            ),
            Span::styled(
                crate::hscroll::window(&e.line, *hx, line_w),
                if sel {
                    Style::new().fg(PAL.accent).bold()
                } else {
                    Style::new().fg(PAL.text)
                },
            ),
        ]));
    }
    if n == 0 {
        rows.push(Line::from(Span::styled(
            "no events match",
            Style::new().fg(PAL.subtext),
        )));
    }
    rows.push(Line::from(Span::styled(
        if *hx > 0 {
            format!(
                "type to filter · j/k move · ←/→ hscroll · x{}+ · PgUp/PgDn page · g/G top/end · esc close",
                *hx
            )
        } else {
            "type to filter · j/k move · ←/→ hscroll · PgUp/PgDn page · g/G top/end · esc close".to_string()
        },
        Style::new().fg(PAL.subtext),
    )));
    let title = if query.is_empty() {
        " event journal · live ".to_string()
    } else {
        format!(" event journal · {query} ")
    };
    let p = Paragraph::new(rows)
        .block(
            Block::new()
                .borders(Borders::ALL)
                .border_style(Style::new().fg(PAL.accent))
                .title(title),
        )
        .wrap(Wrap { trim: false });
    f.render_widget(p, area);
}

/// P3 #11 settings modal (`F4`): the resolved `[ui]` values — the config
/// file they came from (or that there is none) and the effective notify /
/// scrollback / poll rate. Read-only: shows what you are actually running,
/// not a catalog of possible keys.
fn render_settings(f: &mut ratatui::Frame, area: Rect, cfg: &drover_core::config::UiConfig) {
    let rows = [
        Line::from(Span::styled(
            "effective [ui] settings · esc close",
            Style::new().fg(PAL.subtext),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled(
                format!("{:<14}", "config file"),
                Style::new().fg(PAL.subtext),
            ),
            Span::styled(
                cfg.path
                    .as_deref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "(none — defaults)".to_string()),
                Style::new().fg(PAL.accent),
            ),
        ]),
        Line::from(vec![
            Span::styled(format!("{:<14}", "log file"), Style::new().fg(PAL.subtext)),
            Span::styled(
                crate::drover_log_path().display().to_string(),
                Style::new().fg(PAL.accent),
            ),
        ]),
        Line::from(Span::styled(
            "              engine + console diagnostics (RUST_LOG)",
            Style::new().fg(PAL.subtext),
        )),
        Line::from(vec![
            Span::styled(format!("{:<14}", "notify"), Style::new().fg(PAL.subtext)),
            Span::styled(cfg.notify.clone(), Style::new().fg(PAL.text)),
            Span::styled(
                "   terminal notification on NEEDS YOU",
                Style::new().fg(PAL.subtext),
            ),
        ]),
        Line::from(vec![
            Span::styled(
                format!("{:<14}", "scrollback"),
                Style::new().fg(PAL.subtext),
            ),
            Span::styled(
                format!("{} lines", cfg.scrollback),
                Style::new().fg(PAL.text),
            ),
            Span::styled(
                "   how far a scrolled screen read reaches",
                Style::new().fg(PAL.subtext),
            ),
        ]),
        Line::from(vec![
            Span::styled(format!("{:<14}", "poll"), Style::new().fg(PAL.subtext)),
            Span::styled(format!("{} ms", cfg.poll_ms), Style::new().fg(PAL.text)),
            Span::styled(
                "   agent-screen refresh cadence (min 250 ms)",
                Style::new().fg(PAL.subtext),
            ),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "[ui] notify / scrollback / poll_ms in <config-dir>/config.toml;",
            Style::new().fg(PAL.subtext),
        )),
        Line::from(Span::styled(
            "flags --scrollback-lines / --poll-ms override the file.",
            Style::new().fg(PAL.subtext),
        )),
    ];
    // Rendering inside a block with Wrap would re-flow the layout; draw the
    // block shell and the rows separately (all rows fit the fixed height).
    let block = Block::new()
        .borders(Borders::ALL)
        .border_style(Style::new().fg(PAL.accent))
        .title(" ui settings ");
    let inner = block.inner(area);
    f.render_widget(Clear, area);
    f.render_widget(block, area);
    for (i, row) in rows.iter().enumerate() {
        f.render_widget(
            row.clone(),
            ratatui::layout::Rect {
                x: inner.x,
                y: inner.y + i as u16,
                width: inner.width,
                height: 1,
            },
        );
    }
}

fn render_modal(f: &mut ratatui::Frame, area: Rect, modal: &mut Modal) {
    let popup = match modal {
        Modal::TaskTranscript { .. } => centered(area, 92, 88),
        Modal::Inbox { .. } => centered(area, 92, 70),
        Modal::EnvelopeDetail { .. } => centered(area, 92, 88),
        Modal::Palette { .. } => centered(area, 44, 50),
        Modal::Journal { .. } => centered(area, 92, 70),
        // FIXED-CONTENT modals take ABSOLUTE geometry: their rows don't
        // scale, and percents silently overflow (wave-86 live find: the
        // settings at 18% of a 44-row pane = 8 rows for 11 content rows —
        // notify/scrollback/poll drew OUTSIDE the border; wave 13 shipped
        // it, wave 72 grew the content, nobody saw the spill until now).
        Modal::Settings { .. } => centered_abs(
            area,
            62.min(area.width.saturating_sub(2)),
            ((INFO_VISIBLE + 5) as u16).min(area.height.saturating_sub(2)),
        ),
        // The help: wide enough for its hand-wrapped 72-char lines (no
        // re-wrap — the scroll window counts LOGICAL lines, so display
        // wrapping would push the tail below the fold again).
        Modal::Info { .. } => centered_abs(
            area,
            78.min(area.width.saturating_sub(2)),
            ((INFO_VISIBLE + 2) as u16).min(area.height.saturating_sub(2)),
        ),
        _ => centered(area, 60, 50),
    };
    f.render_widget(Clear, popup);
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
        ..
    } = modal
    {
        render_task_transcript(f, popup, wf_name, agent, task.as_ref(), scroll, hx, verify);
        return;
    }
    // P2 #5 palette: its own renderer (query line + highlighted rows).
    if let Modal::Palette {
        items,
        query,
        cursor,
    } = modal
    {
        render_palette(f, popup, items, query, cursor);
        return;
    }
    // P2 #9 journal: its own renderer (query line + windowed rows).
    if let Modal::Journal {
        entries,
        query,
        cursor,
        hx,
    } = modal
    {
        render_journal(f, popup, entries, query, cursor, hx);
        return;
    }
    // P3 #11 settings: its own renderer (a key → value → origin table).
    if let Modal::Settings { cfg } = modal {
        render_settings(f, popup, cfg);
        return;
    }
    // The envelope detail: its own full-screen scrollable renderer.
    if let Modal::EnvelopeDetail { env, scroll, .. } = modal {
        render_envelope_detail(f, popup, env, scroll);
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
        render_inbox(f, popup, mail, *cursor, query, *typing);
        return;
    }
    let (title, lines): (&str, Vec<Line>) = match modal {
        Modal::Settings { .. } => unreachable!("broken out above — settings has its own renderer"),
        Modal::Confirm { question, .. } => (
            " confirm ",
            vec![
                Line::from(question.clone()),
                Line::from(""),
                Line::from(Span::styled(
                    "y yes · any other key no",
                    Style::new().fg(PAL.subtext),
                )),
            ],
        ),
        Modal::Info {
            title,
            body,
            scroll,
        } => {
            let lines: Vec<Line> = body.lines().map(Line::from).collect();
            let s = (*scroll).min(lines.len().saturating_sub(INFO_VISIBLE));
            (
                title.as_str(),
                lines.into_iter().skip(s).take(INFO_VISIBLE).collect(),
            )
        }
        Modal::PaneForm {
            field,
            agent,
            name,
            cli_idx,
        } => {
            // Labels for ALL templates with the current one marked — the
            // ←/→ picker cycles the DETECTED subset (rendered dim if absent).
            let all: Vec<String> = CLI_TEMPLATES
                .iter()
                .enumerate()
                .map(|(i, (n, _))| {
                    let mark = if i == *cli_idx { "◀" } else { " " };
                    format!("{mark}{n}")
                })
                .collect();
            (
                " start a pane (wrap an agent) ",
                vec![
                    form_line("on agent", agent, *field == 0),
                    form_line("name", name, *field == 1),
                    Line::from(vec![
                        Span::styled(
                            format!("{:<10}", "cli"),
                            if *field == 2 {
                                Style::new().fg(PAL.accent).bold()
                            } else {
                                Style::new().fg(PAL.subtext)
                            },
                        ),
                        Span::styled(cli_label(*cli_idx), Style::new().fg(PAL.accent)),
                        Span::styled(
                            format!("   {} ←/→ pick (detected on this host)", all.join(" ")),
                            Style::new().fg(PAL.subtext),
                        ),
                    ]),
                    Line::from(""),
                    Line::from(Span::styled(
                        "tab next · ⏎ start · esc cancel · name optional (defaults to the cli)",
                        Style::new().fg(PAL.subtext),
                    )),
                ],
            )
        }
        Modal::ArmForm(f) => {
            let ArmFormData {
                field,
                name,
                dst,
                prompt,
                verify,
                verify_on,
                max_iter,
                wake_in,
                join_any,
                src,
                gate,
            } = f;
            let src_focused = *field == 8;
            let src_style = if src_focused {
                Style::new().fg(PAL.accent).bold()
            } else {
                Style::new().fg(PAL.subtext)
            };
            let (src_vis, _) = src.viewport(26);
            let src_line = Line::from(vec![
                Span::styled("src     ", src_style),
                Span::styled(
                    if src_vis.is_empty() {
                        "none".to_string()
                    } else {
                        src_vis
                    },
                    Style::new().fg(PAL.text),
                ),
                cursor_mark(src_focused),
                Span::styled("  (p pick · type agent:task)", Style::new().fg(PAL.subtext)),
            ]);
            (
                " arm a workflow ",
                vec![
                    form_line("name", name, *field == 0),
                    form_line("dst", dst, *field == 1),
                    form_line("prompt", prompt, *field == 2),
                    form_line("verify", verify, *field == 3),
                    Line::from(vec![
                        Span::styled(
                            format!("{:<10}", "verify on"),
                            if *field == 4 {
                                Style::new().fg(PAL.accent).bold()
                            } else {
                                Style::new().fg(PAL.subtext)
                            },
                        ),
                        Span::styled(
                            if verify_on.to_string().trim().is_empty() {
                                "dst (default)".to_string()
                            } else {
                                verify_on.to_string()
                            },
                            Style::new().fg(PAL.text),
                        ),
                        cursor_mark(*field == 4),
                        Span::styled(
                            "  host the verify command runs on",
                            Style::new().fg(PAL.subtext),
                        ),
                    ]),
                    Line::from(vec![
                        Span::styled(
                            format!("{:<10}", "max iter"),
                            if *field == 5 {
                                Style::new().fg(PAL.accent).bold()
                            } else {
                                Style::new().fg(PAL.subtext)
                            },
                        ),
                        Span::styled(
                            if max_iter.to_string().trim().is_empty() {
                                "1 (single pass)".to_string()
                            } else {
                                max_iter.to_string().trim().to_string()
                            },
                            Style::new().fg(PAL.text),
                        ),
                        cursor_mark(*field == 5),
                        Span::styled(
                            "  verify-fail loop budget (CLI --max-iter)",
                            Style::new().fg(PAL.subtext),
                        ),
                    ]),
                    Line::from(vec![
                        Span::styled(
                            format!("{:<10}", "wake in"),
                            if *field == 6 {
                                Style::new().fg(PAL.accent).bold()
                            } else {
                                Style::new().fg(PAL.subtext)
                            },
                        ),
                        Span::styled(
                            if wake_in.to_string().trim().is_empty() {
                                "no timer".to_string()
                            } else {
                                format!("{}s", wake_in.to_string().trim())
                            },
                            Style::new().fg(PAL.text),
                        ),
                        cursor_mark(*field == 6),
                        Span::styled(
                            "  fire at the deadline even unmet (CLI --wake-in)",
                            Style::new().fg(PAL.subtext),
                        ),
                    ]),
                    Line::from(vec![
                        Span::styled(
                            format!("{:<10}", "join"),
                            if *field == 7 {
                                Style::new().fg(PAL.accent).bold()
                            } else {
                                Style::new().fg(PAL.subtext)
                            },
                        ),
                        Span::styled(
                            if *join_any {
                                "any — fire when the FIRST source completes"
                            } else {
                                "all — fire when EVERY source completes"
                            },
                            if *join_any {
                                Style::new().fg(PAL.accent)
                            } else {
                                Style::new().fg(PAL.text)
                            },
                        ),
                        cursor_mark(*field == 7),
                        Span::styled(
                            "  over the sources (space/←→ toggle)",
                            Style::new().fg(PAL.subtext),
                        ),
                    ]),
                    src_line,
                    Line::from(vec![
                        Span::styled(
                            "gate    ",
                            if *field == 9 {
                                Style::new().fg(PAL.accent).bold()
                            } else {
                                Style::new().fg(PAL.subtext)
                            },
                        ),
                        Span::styled(
                            if *gate {
                                "YES — parked for a human"
                            } else {
                                "no"
                            },
                            if *gate {
                                Style::new().fg(PAL.accent)
                            } else {
                                Style::new().fg(PAL.text)
                            },
                        ),
                        cursor_mark(*field == 9),
                        Span::styled(
                            "   (space toggles · ctrl+n jumps here)",
                            Style::new().fg(PAL.subtext),
                        ),
                    ]),
                    Line::from(""),
                    Line::from(Span::styled(
                        "tab next · ⏎ arm · esc cancel",
                        Style::new().fg(PAL.subtext),
                    )),
                ],
            )
        }
        Modal::SrcPicker(p) => {
            // The browsed host's live tasks: ⏎ toggles a source, `g` returns with
            // the picks merged into the form, Esc returns unchanged.
            let n = p.tasks.len();
            let start = p.cursor.saturating_sub(8);
            let mut rows: Vec<Line> = vec![Line::from(format!(
                " pick sources from {} ({}/{}) — tab next host · ⏎ toggle · g done · esc cancel",
                p.agent,
                p.host_idx + 1,
                p.hosts.len().max(1)
            ))];
            rows.push(Line::from(Span::styled(
                format!("picked: {}", crate::src_picker::format_sources(&p.picked)),
                Style::new().fg(PAL.subtext),
            )));
            rows.push(Line::from(""));
            for (i, t) in p.tasks.iter().enumerate().skip(start).take(18) {
                let sel = i == p.cursor;
                let on = p.picked.iter().any(|s| s.task == t.id);
                let mark = crate::src_picker::task_mark(t.status);
                let style = if sel {
                    Style::new().fg(PAL.accent).bold()
                } else {
                    Style::new().fg(PAL.text)
                };
                let tick = if on { " ✓" } else { "" };
                let label = if t.prompt.len() > 40 {
                    format!("{} {}", &t.prompt[..40], "…")
                } else {
                    t.prompt.clone()
                };
                rows.push(Line::from(vec![
                    Span::styled(
                        format!("{:>2} {mark} ", i + 1),
                        Style::new().fg(PAL.subtext),
                    ),
                    Span::styled(format!("{}{tick}", label), style),
                ]));
            }
            if n > start + 18 {
                rows.push(Line::from(Span::styled(
                    format!("… {} of {}", start + 18, n),
                    Style::new().fg(PAL.subtext),
                )));
            }
            rows.push(Line::from(""));
            rows.push(Line::from(Span::styled(
                "⏎ toggle a task · g merge into src · esc cancel",
                Style::new().fg(PAL.subtext),
            )));
            (" pick sources ", rows)
        }
        Modal::SendForm {
            field,
            to,
            topic,
            payload,
        } => (
            " message a working agent ",
            vec![
                form_line("to", to, *field == 0),
                form_line("topic", topic, *field == 1),
                form_line("payload", payload, *field == 2),
                Line::from(""),
                Line::from(Span::styled(
                    "tab next · ⏎ send · esc cancel",
                    Style::new().fg(PAL.subtext),
                )),
            ],
        ),
        Modal::ModelForm { kind, value, .. } => (
            " set model ",
            vec![
                Line::from(format!("{} model — ⏎ writes the config:", kind.as_str())),
                Line::from(""),
                form_line("", value, true),
                Line::from(""),
                Line::from(Span::styled("esc cancel", Style::new().fg(PAL.subtext))),
            ],
        ),
        Modal::ModelPicker {
            kind,
            models: list,
            current,
            cursor,
            job,
            ..
        } => {
            // BACKLOG #15: while the job is in flight the picker shows ONE
            // honest loading row — not an empty list pretending to be the
            // host's answer.
            if job.is_some() {
                (
                    " pick a model ",
                    vec![
                        Line::from(format!(
                            " {} models — loading from the host…",
                            kind.as_str()
                        )),
                        Line::from(""),
                        Line::from(Span::styled("esc cancel", Style::new().fg(PAL.subtext))),
                    ],
                )
            } else {
                // A scrollable list of the host's LIVE models (opencode models),
                // the cursor row highlighted; the current model marked.
                let height = 12usize.min(list.len());
                let start = cursor.saturating_sub(height / 2);
                let mut rows: Vec<Line> = vec![Line::from(format!(
                    " {} models — j/k move · ⏎ set · esc cancel",
                    kind.as_str()
                ))];
                if let Some(cur) = current {
                    rows.push(Line::from(Span::styled(
                        format!("current: {cur}"),
                        Style::new().fg(PAL.subtext),
                    )));
                }
                rows.push(Line::from(""));
                for (i, m) in list.iter().enumerate().skip(start).take(height) {
                    let sel = i == *cursor;
                    let style = if sel {
                        Style::new().fg(PAL.accent).bold()
                    } else {
                        Style::new().fg(PAL.text)
                    };
                    let mark = if Some(m) == current.as_ref() {
                        " ●"
                    } else {
                        ""
                    };
                    rows.push(Line::from(vec![
                        Span::styled(format!("{:>4} ", i + 1), Style::new().fg(PAL.subtext)),
                        Span::styled(format!("{m}{mark}"), style),
                    ]));
                }
                if list.len() > height {
                    rows.push(Line::from(Span::styled(
                        format!("… {} of {}", start + height, list.len()),
                        Style::new().fg(PAL.subtext),
                    )));
                }
                rows.push(Line::from(""));
                rows.push(Line::from(Span::styled(
                    "type a letter to jump to its first match",
                    Style::new().fg(PAL.subtext),
                )));
                (" pick a model ", rows)
            }
        }
        Modal::KeyForm {
            kind,
            provider,
            value,
            ..
        } => (
            " set api key ",
            vec![
                Line::from(format!(
                    "{} · provider {} — ⏎ writes:",
                    kind.as_str(),
                    provider
                )),
                Line::from(Span::styled(
                    "providers on this host: openrouter / anthropic / … (auth.json slots)",
                    Style::new().fg(PAL.subtext),
                )),
                Line::from(""),
                form_line("", value, true),
                Line::from(Span::styled(
                    "   (shown masked: the key never renders in full)",
                    Style::new().fg(PAL.subtext),
                )),
                Line::from(""),
                Line::from(Span::styled("esc cancel", Style::new().fg(PAL.subtext))),
            ],
        ),
        Modal::DialogPicker {
            sessions,
            active,
            cursor,
            ..
        } => (
            " dialogs on this host ",
            dialog_picker_rows(sessions, active, *cursor, drover_core::now_ms()),
        ),
        Modal::ResumeForm { title, prompt, .. } => (
            " resume this dialog ",
            vec![
                Line::from(Span::styled(
                    "continue in place, with full context:",
                    Style::new().fg(PAL.subtext),
                )),
                Line::from(Span::styled(
                    format!("  {}", shorten(title, 60)),
                    Style::new().fg(PAL.text),
                )),
                Line::from(""),
                form_line("prompt", prompt, true),
                Line::from(""),
                Line::from(Span::styled(
                    "⏎ resumes on the host (an autonomous task) · esc cancel",
                    Style::new().fg(PAL.subtext),
                )),
            ],
        ),
        Modal::SearchForm { query, .. } => (
            " search this host's history ",
            vec![
                Line::from(Span::styled(
                    "BM25 over every dialog the host ever ran (its own index):",
                    Style::new().fg(PAL.subtext),
                )),
                Line::from(""),
                form_line("query", query, true),
                Line::from(""),
                Line::from(Span::styled(
                    "⏎ searches · esc cancel",
                    Style::new().fg(PAL.subtext),
                )),
            ],
        ),
        Modal::SearchHits { hits, cursor, .. } => {
            let height = 12usize.min(hits.len());
            let start = cursor.saturating_sub(height / 2);
            let mut rows: Vec<Line> = vec![Line::from(Span::styled(
                " hits — j/k move · ⏎ context · esc close ",
                Style::new().fg(PAL.subtext),
            ))];
            for (i, h) in hits.iter().enumerate().skip(start).take(height) {
                let sel = i == *cursor;
                let style = if sel {
                    Style::new().fg(PAL.accent).bold()
                } else {
                    Style::new().fg(PAL.text)
                };
                rows.push(Line::from(vec![
                    Span::styled(format!("{:<9}", h.provider), Style::new().fg(PAL.subtext)),
                    Span::styled(shorten(&h.title, 24), Style::new().fg(PAL.subtext)),
                    Span::styled(
                        format!("  [{}] ", h.role),
                        Style::new().fg(if h.role == "user" {
                            PAL.peach
                        } else {
                            PAL.accent
                        }),
                    ),
                    Span::styled(shorten(&h.snippet, 46), style),
                ]));
            }
            if hits.len() > height {
                rows.push(Line::from(Span::styled(
                    format!("… {} of {}", start + height, hits.len()),
                    Style::new().fg(PAL.subtext),
                )));
            }
            (" history search ", rows)
        }
        Modal::TranscriptView {
            hits,
            cursor,
            messages,
            ..
        } => {
            let Some(h) = hits.get(*cursor) else {
                return;
            };
            {
                let mut rows: Vec<Line> = vec![
                    Line::from(vec![
                        Span::styled("context of ", Style::new().fg(PAL.subtext)),
                        Span::styled(shorten(&h.title, 46), Style::new().fg(PAL.text)),
                    ]),
                    Line::from(Span::styled(
                        format!("{} · message {} of this session", h.provider, h.seq),
                        Style::new().fg(PAL.subtext),
                    )),
                    Line::from(""),
                ];
                for m in messages {
                    let role_style = match m.role.as_str() {
                        "user" => Style::new().fg(PAL.peach),
                        "assistant" => Style::new().fg(PAL.accent),
                        _ => Style::new().fg(PAL.subtext),
                    };
                    rows.push(Line::from(Span::styled(
                        format!("{} ▸", m.role),
                        role_style,
                    )));
                    for line in m.text.lines().take(4) {
                        rows.push(Line::from(Span::styled(
                            format!("  {}", line),
                            Style::new().fg(PAL.text),
                        )));
                    }
                }
                rows.push(Line::from(""));
                rows.push(Line::from(Span::styled(
                    "esc/⏎ back to the hits",
                    Style::new().fg(PAL.subtext),
                )));
                (" cited context ", rows)
            }
        }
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
    let p = Paragraph::new(lines).wrap(Wrap { trim: false }).block(
        Block::new()
            .borders(Borders::ALL)
            .border_style(Style::new().fg(PAL.accent))
            .title(title),
    );
    f.render_widget(p, popup);
}

/// The form's ONE focus language: the accent cursor bar rides the focused
/// row — placeholder or not. Label styling alone lost the driver twice
/// (wave 73: `wake in no timer …` looked identical focused and not, and
/// the typing went into the wrong field).
fn cursor_mark(focused: bool) -> Span<'static> {
    if focused {
        Span::styled("▏", Style::new().fg(PAL.accent))
    } else {
        Span::raw("")
    }
}

fn form_line(label: &str, value: &TextEditor, focused: bool) -> Line<'static> {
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
fn cli_label(i: usize) -> &'static str {
    CLI_TEMPLATES.get(i).map(|(n, _)| *n).unwrap_or("shell")
}

/// Truncate on a char boundary (never panics on multibyte titles).
fn shorten(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        s.chars().take(n.max(1) - 1).collect::<String>() + "…"
    }
}

/// The dialogs picker's rows (pure — guarded by tests): `● live mark ·
/// provider · AGE · title`. The age is the wave-78 live find: 85 untitled
/// sessions rendered as 85 identical "(без названия)" rows — nothing to
/// pick by. The age makes the rows distinguishable and speaks the SAME
/// format as the host card's dialog rows.
fn dialog_picker_rows(
    sessions: &[drover_core::remote_agents_shared::SessionMeta],
    active: &[String],
    cursor: usize,
    now: u64,
) -> Vec<Line<'static>> {
    let height = 14usize.min(sessions.len());
    let start = cursor.saturating_sub(height / 2);
    let mut rows: Vec<Line> = vec![Line::from(Span::styled(
        " indexed dialogs — j/k move · ⏎ resume · esc cancel ",
        Style::new().fg(PAL.subtext),
    ))];
    for (i, s) in sessions.iter().enumerate().skip(start).take(height) {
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
            Span::styled(shorten(&s.title, 44), style),
        ]));
    }
    if sessions.len() > height {
        rows.push(Line::from(Span::styled(
            format!("… {} of {}", start + height, sessions.len()),
            Style::new().fg(PAL.subtext),
        )));
    }
    rows
}

/// Like [`centered`], but the SIZE is absolute (content-fixed popups):
/// centered in the area, clamped to fit.
fn centered_abs(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width).max(6);
    let h = h.min(area.height).max(4);
    Rect {
        x: area.x + area.width.saturating_sub(w) / 2,
        y: area.y + area.height.saturating_sub(h) / 2,
        width: w,
        height: h,
    }
}

/// Herdr's popup geometry: centered, ≥6×4.
fn centered(area: Rect, percent_w: u16, percent_h: u16) -> Rect {
    let w = (area.width as u32 * percent_w as u32 / 100).max(6) as u16;
    let h = (area.height as u32 * percent_h as u32 / 100).max(4) as u16;
    Rect {
        x: area.x + area.width.saturating_sub(w) / 2,
        y: area.y + area.height.saturating_sub(h) / 2,
        width: w.min(area.width),
        height: h.min(area.height),
    }
}

// --- detail overlay ======================================================

fn render_detail(f: &mut ratatui::Frame, board: &Board, area: Rect, detail: &Detail) {
    let text: ratatui::text::Text = match detail {
        Detail::Workflow(id) => match board.workflows.iter().find(|w| w.id == *id) {
            Some(w) => wf_detail(w, board),
            None => ratatui::text::Text::raw(format!("workflow {id} is gone")),
        },
    };
    f.render_widget(Clear, area);
    let title = match detail {
        Detail::Workflow(_) => {
            " workflow · y approve · x cancel · t transcript · R re-arm · esc back "
        }
    };
    f.render_widget(
        Paragraph::new(text)
            .wrap(Wrap { trim: false })
            .block(simple_block(title)),
        area,
    );
}

fn wf_detail(w: &Workflow, board: &Board) -> ratatui::text::Text<'static> {
    let mut lines = vec![
        Line::from(vec![
            Span::styled(w.name.clone(), Style::new().bold().fg(PAL.accent)),
            Span::raw(format!("  —  {}", w.id)),
        ]),
        Line::from(format!("state   {}", w.state)),
        Line::from(format!(
            "join    {} over {} source(s) → dst {}",
            w.join.as_str(),
            w.sources.len(),
            w.dst_agent
        )),
    ];
    for (i, s) in w.sources.iter().enumerate() {
        lines.push(Line::from(format!("  {}. {}#{}", i + 1, s.agent, s.task)));
    }
    lines.push(Line::from(format!("prompt  {}", w.prompt)));
    if let Some(v) = &w.verify {
        lines.push(Line::from(format!("verify  {} $ {}", v.agent, v.command)));
    }
    lines.push(Line::from(format!(
        "iter    {}/{}",
        w.iterations, w.max_iterations
    )));
    // P2 parity: a timed workflow shows WHEN it will fire (the deadline is
    // the contract — the operator armed it, the operator sees it).
    if let Some(t) = w.wake_at {
        lines.push(Line::from(format!(
            "wake    fires {}",
            drover_core::engine::fmt_age_until(t)
        )));
    }
    if w.require_gate {
        lines.push(Line::from(Span::styled(
            "gate    human approval required",
            Style::new().fg(PAL.red),
        )));
    }
    if let Some(note) = &w.note {
        lines.push(Line::from(format!("note    {note}")));
    }
    lines.push(Line::from(format!(
        "age     created {} ago · last transition {} ago",
        drover_core::engine::fmt_age(board.updated_at.saturating_sub(w.created_at)),
        drover_core::engine::fmt_age(board.updated_at.saturating_sub(w.state_changed_at)),
    )));
    lines.into()
}

/// One pane line in copy mode: selection background + reversed cursor cell.
/// Columns are char indices (matches `copy_mode::Pos`); UTF-8 safe.
fn styled_copy_line(
    text: &str,
    row: usize,
    cursor: Option<Pos>,
    sel: Option<(Pos, Pos)>,
    hits: &[(usize, usize)],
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
        .map(|c| c.col.min(len.saturating_sub(1)));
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

fn simple_block(title: &str) -> Block<'_> {
    Block::new()
        .borders(Borders::ALL)
        .border_style(Style::new().fg(PAL.border))
        .title(title)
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

    fn pane_of(target: &str) -> drover_core::remote_agents_shared::PaneInfo {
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

    /// Ui wired to a fake engine. `stall = true`: it takes every request and
    /// never replies, holding the oneshots alive — a silent host behind a
    /// live link, exactly the wave-21 situation. `stall = false`: it answers
    /// PaneRead instantly (a healthy host), recording the targets it saw.
    #[allow(clippy::type_complexity)]
    fn ui_on_engine(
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
        let ui = Ui {
            own_session: None,
            board,
            store: Arc::new(Store::load(store)),
            wake,
            req,
            job_tx,
            jobs,
            view: View::Screen,
            agent_idx: 0,
            panes,
            pane_idx: 0,
            screen: "the last screen we had".into(),
            scroll: 0,
            screen_h: 10,
            history: 0,
            input: String::new(),
            direct: false,
            direct_buf: String::new(),
            ticks: 0,
            wf_idx: 0,
            wf_filter: crate::wf_filter::WfFilter::default(),
            model_idx: 0,
            seen_wf: std::collections::HashMap::new(),
            seen_env: std::collections::HashMap::new(),
            hit: Hit::default(),
            wf_item_of: Vec::new(),
            tree_idx: 0,
            tree_offset: 0,
            expanded: std::collections::HashSet::new(),
            pane_activity: std::collections::HashMap::new(),
            copy: None,
            copy_search: None,
            copy_last: None,
            copy_hit: None,
            modal: None,
            detail: None,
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
        assert_eq!(
            targets.lock().unwrap().as_slice(),
            ["ra:0.0".to_string(), "ra:1.0".to_string()],
            "one pass touches at most PEEK_PER_TICK panes"
        );
        ui.ticks = 3; // the round-robin base advances with the poll tick
        ui.peek_panes();
        assert_eq!(
            targets.lock().unwrap().as_slice(),
            ["ra:0.0", "ra:1.0", "ra:3.0", "ra:4.0"].map(|t| t.to_string()),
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
        rescan_selected(&mut ui);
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
        rescan_selected(&mut ui);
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
        rescan_selected(&mut ui);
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
        model_picker_for(&mut ui, &agent, AgentKind::Opencode, "");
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
        model_picker_for(&mut ui, &agent, AgentKind::Opencode, "");
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(1),
            "the picker must open before any wire reply, took {:?}",
            t0.elapsed()
        );
        match &ui.modal {
            Some(Modal::ModelPicker {
                job: Some(_),
                models,
                ..
            }) => assert!(models.is_empty(), "loading, not a fake list"),
            other => panic!("m must open the picker immediately, got {other:?}"),
        }
    }

    /// BACKLOG #15: `t` pulls the whole TaskGet over the wire; on a silent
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
        };
        let t0 = std::time::Instant::now();
        open_task_transcript(&mut ui, &wf);
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(1),
            "the transcript must open before any wire reply, took {:?}",
            t0.elapsed()
        );
        match &ui.modal {
            Some(Modal::TaskTranscript {
                task: None,
                job: Some(_),
                ..
            }) => {}
            other => panic!("t must open the loading transcript, got {other:?}"),
        }
    }

    /// BACKLOG #15: direct-mode typing is fire-and-ack — a silent host costs
    /// the 2 s bg budget + a toast, not the 30 s user-path bound per burst.
    #[test]
    fn direct_typing_on_a_silent_host_costs_the_bg_budget() {
        let (mut ui, _, _) = ui_on_engine(vec![pane_of("ra:0.0")], true);
        ui.direct = true;
        ui.direct_buf = "echo hi".into();
        let t0 = std::time::Instant::now();
        ui.flush_direct();
        let took = t0.elapsed();
        assert!(
            took < std::time::Duration::from_secs(5),
            "direct send parked {took:?} on a silent host"
        );
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains("direct:") && t.text.contains("no reply")),
            "says the host is not answering: {:?}",
            ui.toasts
        );
        assert!(!ui.direct, "a dead direct target leaves direct mode");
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

    fn bare() -> Ui {
        let (wake, _wr) = mpsc::channel::<()>(1);
        let (req, _rr) = mpsc::channel::<UiRequest>(1);
        let (job_tx, jobs) = std::sync::mpsc::channel::<JobDone>();
        Ui {
            own_session: None,
            board: drover_core::board::shared(),
            store: Arc::new(Store::load(
                std::env::temp_dir().join(format!("drover-jobs-{}.db", uuid::Uuid::new_v4())),
            )),
            wake,
            req,
            job_tx,
            jobs,
            view: View::Hosts,
            agent_idx: 0,
            panes: Vec::new(),
            pane_idx: 0,
            screen: String::new(),
            scroll: 0,
            screen_h: 0,
            history: 0,
            input: String::new(),
            direct: false,
            direct_buf: String::new(),
            ticks: 0,
            wf_idx: 0,
            wf_filter: crate::wf_filter::WfFilter::default(),
            model_idx: 0,
            seen_wf: std::collections::HashMap::new(),
            seen_env: std::collections::HashMap::new(),
            hit: Hit::default(),
            wf_item_of: Vec::new(),
            tree_idx: 0,
            tree_offset: 0,
            expanded: std::collections::HashSet::new(),
            pane_activity: std::collections::HashMap::new(),
            copy: None,
            copy_search: None,
            copy_last: None,
            copy_hit: None,
            modal: None,
            detail: None,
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
        Modal::ModelPicker {
            agent: "a1".into(),
            kind: AgentKind::Opencode,
            models: Vec::new(),
            current: None,
            cursor: 0,
            job: Some(job),
        }
    }

    fn loading_transcript(job: u64) -> Modal {
        Modal::TaskTranscript {
            verify: Vec::new(),
            wf_name: "w".into(),
            agent: "a1".into(),
            task: None,
            scroll: 0,
            hx: 0,
            job: Some(job),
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
            Some(Modal::ModelPicker {
                models,
                current,
                cursor,
                job,
                ..
            }) => {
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
            Some(Modal::ModelPicker { models, job, .. }) => {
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
            Some(Modal::ModelPicker { models, job, .. }) => {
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
            wf_name: "w".into(),
            agent: "a1".into(),
            task: None,
            scroll: 5,
            hx: 1,
            job: Some(3),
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
}

#[cfg(test)]
mod wf_detail_tests {
    use super::*;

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
        };
        let board = drover_core::board::shared();
        {
            let mut b = board.blocking_write();
            b.updated_at = now;
        }
        let text = wf_detail(&w, &board.blocking_read()).to_string();
        assert!(
            text.contains("wake    fires in"),
            "the deadline is in the contract: {text}"
        );
        // A passed deadline says "now", not a negative nonsense.
        w.wake_at = Some(now - 5_000);
        let text = wf_detail(&w, &board.blocking_read()).to_string();
        assert!(
            text.contains("wake    fires now"),
            "passed deadline: {text}"
        );
        // No wake → no wake line at all.
        w.wake_at = None;
        let text = wf_detail(&w, &board.blocking_read()).to_string();
        assert!(!text.contains("wake    "), "no timer, no line: {text}");
    }
}

#[cfg(test)]
mod key_close_tests {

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

    fn bare_ui() -> Ui {
        let (wake, _wr) = mpsc::channel::<()>(1);
        let (req, _rr) = mpsc::channel::<UiRequest>(1);
        let (job_tx, jobs) = std::sync::mpsc::channel::<JobDone>();
        Ui {
            own_session: None,
            board: drover_core::board::shared(),
            store: Arc::new(Store::load(std::env::temp_dir().join("drover-keys.db"))),
            wake,
            req,
            job_tx,
            jobs,
            view: View::Hosts,
            agent_idx: 0,
            panes: Vec::new(),
            pane_idx: 0,
            screen: String::new(),
            scroll: 0,
            screen_h: 0,
            history: 0,
            input: String::new(),
            direct: false,
            direct_buf: String::new(),
            ticks: 0,
            wf_idx: 0,
            wf_filter: crate::wf_filter::WfFilter::default(),
            model_idx: 0,
            seen_wf: std::collections::HashMap::new(),
            seen_env: std::collections::HashMap::new(),
            hit: Hit::default(),
            wf_item_of: Vec::new(),
            tree_idx: 0,
            tree_offset: 0,
            expanded: std::collections::HashSet::new(),
            pane_activity: std::collections::HashMap::new(),
            copy: None,
            copy_search: None,
            copy_last: None,
            copy_hit: None,
            modal: None,
            detail: None,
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
        let mut ui = bare_ui();
        // silent shell command, no prompt → working
        ui.note_pane_text("kkk", "ra:bash.0", "bash", "kkk@host$ sleep 5", false);
        assert_eq!(ui.pane_state("kkk", "ra:bash.0"), Some(AgentState::Working));
        // shell back at prompt, unchanged → idle
        ui.note_pane_text("kkk", "ra:bash.0", "bash", "kkk@host$", false);
        assert_eq!(ui.pane_state("kkk", "ra:bash.0"), Some(AgentState::Idle));
        // output changed since last sample → working
        ui.note_pane_text("kkk", "ra:bash.0", "bash", "kkk@host$\ntick 1", false);
        assert_eq!(ui.pane_state("kkk", "ra:bash.0"), Some(AgentState::Working));
        // a question on screen → waiting
        ui.note_pane_text(
            "kkk",
            "ra:bash.0",
            "bash",
            "kkk@host$\nContinue? [y/n]",
            false,
        );
        assert_eq!(ui.pane_state("kkk", "ra:bash.0"), Some(AgentState::Waiting));
        // dead pane → dead
        ui.note_pane_text("kkk", "ra:bash.0", "bash", "whatever", true);
        assert_eq!(ui.pane_state("kkk", "ra:bash.0"), Some(AgentState::Dead));
        // unknown pane / empty target → None
        assert_eq!(ui.pane_state("kkk", "nope"), None);
        assert_eq!(ui.pane_state("kkk", ""), None);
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

    fn modals() -> Vec<(&'static str, Modal)> {
        vec![
            (
                "PaneForm",
                Modal::PaneForm {
                    field: 0,
                    agent: TextEditor::from("local"),
                    name: TextEditor::new("", true),
                    cli_idx: 0,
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
                },
            ),
            (
                "ModelPicker",
                Modal::ModelPicker {
                    agent: "local".into(),
                    kind: AgentKind::Opencode,
                    models: vec!["openrouter/x".into(), "openrouter/y".into()],
                    current: None,
                    cursor: 0,
                    job: None,
                },
            ),
            (
                "ModelPicker (loading)",
                Modal::ModelPicker {
                    agent: "local".into(),
                    kind: AgentKind::Opencode,
                    models: Vec::new(),
                    current: None,
                    cursor: 0,
                    job: Some(9),
                },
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
                },
            ),
            (
                "Confirm",
                Modal::Confirm {
                    question: "sure?".into(),
                    then_do: Box::new(Action::CancelWorkflow { id: "x".into() }),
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
                    wf_name: "w".into(),
                    agent: "local".into(),
                    task: Some(sample_task()),
                    scroll: 0,
                    hx: 0,
                    job: None,
                },
            ),
            (
                "TaskTranscript (loading)",
                Modal::TaskTranscript {
                    verify: Vec::new(),
                    wf_name: "w".into(),
                    agent: "local".into(),
                    task: None,
                    scroll: 0,
                    hx: 0,
                    job: Some(9),
                },
            ),
            (
                "Inbox",
                Modal::Inbox {
                    mail: Vec::new(),
                    cursor: 0,
                    query: String::new(),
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
                    },
                    scroll: 0,
                    row: 0,
                    query: String::new(),
                },
            ),
            (
                "Palette",
                Modal::Palette {
                    items: palette::workflow_cmds(),
                    query: String::new(),
                    cursor: 0,
                },
            ),
            (
                "Journal",
                Modal::Journal {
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
                    query: String::new(),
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

    #[test]
    fn esc_closes_every_modal_for_real() {
        let board = drover_core::board::shared();
        let board = board.blocking_read().clone();
        for (name, modal) in modals() {
            let mut ui = bare_ui();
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
        let mut ui = bare_ui();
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
        assert!(ui.input.is_empty(), "copy mode must not type into the pane");
        // Esc closes it for real.
        handle_key(&mut ui, &board, esc()).unwrap();
        assert!(ui.copy.is_none(), "Esc must exit copy mode");
        // And ordinary typing works again afterwards.
        handle_key(&mut ui, &board, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
        assert_eq!(ui.input, "x");
    }

    #[test]
    fn copy_search_jumps_repeats_and_esc_cancels_the_prompt_not_copy_mode() {
        let mut ui = bare_ui();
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
            ui.input.is_empty(),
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
        assert_eq!(ui.input, "x");
    }

    #[test]
    fn copy_search_without_a_query_toasts_and_exit_clears_the_state() {
        let mut ui = bare_ui();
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
        let mut ui = bare_ui();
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
        let mut ui = bare_ui();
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
        let mut ui = bare_ui();
        let modal = Modal::ModelPicker {
            agent: "local".into(),
            kind: AgentKind::Opencode,
            models: vec!["a/b".into()],
            current: None,
            cursor: 0,
            job: None,
        };
        ui.modal = Some(modal);
        let m = ui.modal.clone().unwrap();
        let board = drover_core::board::shared();
        let board = board.blocking_read().clone();
        modal_key(&mut ui, &board, m, &esc()).unwrap();
        assert!(ui.modal.is_none(), "picker came back after Esc");
    }

    #[test]
    fn ctrl_k_opens_the_palette_on_the_workflows_view() {
        let mut ui = bare_ui();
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
        let mut ui = bare_ui();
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
        let mut ui = bare_ui();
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
        let mut ui = bare_ui();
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
        }
    }

    #[test]
    fn t_on_unfired_workflow_toasts_and_opens_nothing() {
        let mut ui = bare_ui();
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

    #[test]
    fn t_opens_task_transcript_and_esc_closes_it() {
        // A fake engine answering TaskGet on the UiRequest channel.
        let (wake, _wr) = mpsc::channel::<()>(1);
        let (req, mut rx) = mpsc::channel::<UiRequest>(8);
        let (job_tx, jobs) = std::sync::mpsc::channel::<JobDone>();
        let mut ui = Ui {
            own_session: None,
            board: drover_core::board::shared(),
            store: Arc::new(Store::load(std::env::temp_dir().join("drover-tkey.db"))),
            wake,
            req,
            job_tx,
            jobs,
            view: View::Workflows,
            agent_idx: 0,
            panes: Vec::new(),
            pane_idx: 0,
            screen: String::new(),
            scroll: 0,
            screen_h: 0,
            history: 0,
            input: String::new(),
            direct: false,
            direct_buf: String::new(),
            ticks: 0,
            wf_idx: 0,
            wf_filter: crate::wf_filter::WfFilter::default(),
            model_idx: 0,
            seen_wf: std::collections::HashMap::new(),
            seen_env: std::collections::HashMap::new(),
            hit: Hit::default(),
            wf_item_of: Vec::new(),
            tree_idx: 0,
            tree_offset: 0,
            expanded: std::collections::HashSet::new(),
            pane_activity: std::collections::HashMap::new(),
            copy: None,
            copy_search: None,
            copy_last: None,
            copy_hit: None,
            modal: None,
            detail: None,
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
                assert_eq!(*scroll, crate::transcript::TRANSCRIPT_PAGE)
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

    #[test]
    fn transcript_arrows_scroll_horizontally_and_esc_still_closes() {
        // P1.4 dobór on the real handler: ←/→ scroll the hx offset (so a
        // long output line's tail is readable), saturate at 0, and Esc still
        // closes — no regression to the esc guard.
        let (wake, _wr) = mpsc::channel::<()>(1);
        let (req, mut rx) = mpsc::channel::<UiRequest>(8);
        let (job_tx, jobs) = std::sync::mpsc::channel::<JobDone>();
        let mut ui = Ui {
            own_session: None,
            board: drover_core::board::shared(),
            store: Arc::new(Store::load(std::env::temp_dir().join("drover-thx.db"))),
            wake,
            req,
            job_tx,
            jobs,
            view: View::Workflows,
            agent_idx: 0,
            panes: Vec::new(),
            pane_idx: 0,
            screen: String::new(),
            scroll: 0,
            screen_h: 0,
            history: 0,
            input: String::new(),
            direct: false,
            direct_buf: String::new(),
            ticks: 0,
            wf_idx: 0,
            wf_filter: crate::wf_filter::WfFilter::default(),
            model_idx: 0,
            seen_wf: std::collections::HashMap::new(),
            seen_env: std::collections::HashMap::new(),
            hit: Hit::default(),
            wf_item_of: Vec::new(),
            tree_idx: 0,
            tree_offset: 0,
            expanded: std::collections::HashSet::new(),
            pane_activity: std::collections::HashMap::new(),
            copy: None,
            copy_search: None,
            copy_last: None,
            copy_hit: None,
            modal: None,
            detail: None,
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
        let mut ui = bare_ui();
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
        let mut ui = bare_ui();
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
        let mut ui = bare_ui();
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
        host_keys(&mut ui, &b, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        assert!(
            ui.expanded.contains("more:a1:opencode"),
            "Enter on the More row must reveal all: {:?}",
            ui.expanded
        );
    }
}

#[cfg(test)]
mod direct_mode_tests {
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

    fn agent(name: &str) -> drover_core::AgentInfo {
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

    /// A Ui wired to a fake engine that records every PaneSend and answers.
    /// `pub(super)` so the src-picker tests (same crate::ui) can drive the
    /// arm form's `p` → task_list round trip on the real handler.
    pub(super) fn ui_with_engine() -> (
        Ui,
        std::sync::mpsc::Receiver<(String, bool, Option<String>)>,
    ) {
        let (wake, _wr) = mpsc::channel::<()>(1);
        let (req, mut rx) = mpsc::channel::<UiRequest>(16);
        let (cap_tx, cap_rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            while let Some(msg) = rx.blocking_recv() {
                match msg {
                    UiRequest::Cmd { cmd, reply, .. } => {
                        // P3 #10: the arm form's src picker lists the dst
                        // host's live tasks — answer with two fake ones.
                        // (matches! binds nothing, so `cmd` stays usable below.)
                        let is_task_list =
                            matches!(cmd, drover_core::remote_agents_shared::Command::TaskList);
                        if let drover_core::remote_agents_shared::Command::PaneSend {
                            text,
                            enter,
                            keys,
                            ..
                        } = cmd
                        {
                            let _ = cap_tx.send((text, enter, keys));
                        }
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
                            Ok(drover_core::remote_agents_shared::CommandResult::Ok)
                        };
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
        let ui = Ui {
            own_session: None,
            board,
            store: Arc::new(Store::load(store)),
            wake,
            req,
            job_tx,
            jobs,
            view: View::Screen,
            agent_idx: 0,
            panes: vec![drover_core::remote_agents_shared::PaneInfo {
                target: "ra:test.0".into(),
                pane_id: "%1".into(),
                session: "ra".into(),
                window: "test".into(),
                command: "bash".into(),
                dead: false,
            }],
            pane_idx: 0,
            screen: String::new(),
            scroll: 0,
            screen_h: 10,
            history: 0,
            input: String::new(),
            direct: false,
            direct_buf: String::new(),
            ticks: 0,
            wf_idx: 0,
            wf_filter: crate::wf_filter::WfFilter::default(),
            model_idx: 0,
            seen_wf: std::collections::HashMap::new(),
            seen_env: std::collections::HashMap::new(),
            hit: Hit::default(),
            wf_item_of: Vec::new(),
            tree_idx: 0,
            tree_offset: 0,
            expanded: std::collections::HashSet::new(),
            pane_activity: std::collections::HashMap::new(),
            copy: None,
            copy_search: None,
            copy_last: None,
            copy_hit: None,
            modal: None,
            detail: None,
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
            ui.input.is_empty(),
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
        assert_eq!(ui.input, "?", "`?` goes to the compose line");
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

    fn bare_ui() -> Ui {
        let (wake, _wr) = mpsc::channel::<()>(1);
        let (req, _rr) = mpsc::channel::<UiRequest>(1);
        let (job_tx, jobs) = std::sync::mpsc::channel::<JobDone>();
        Ui {
            own_session: None,
            board: drover_core::board::shared(),
            store: Arc::new(Store::load(std::env::temp_dir().join("drover-wffilter.db"))),
            wake,
            req,
            job_tx,
            jobs,
            view: View::Workflows,
            agent_idx: 0,
            panes: Vec::new(),
            pane_idx: 0,
            screen: String::new(),
            scroll: 0,
            screen_h: 0,
            history: 0,
            input: String::new(),
            direct: false,
            direct_buf: String::new(),
            ticks: 0,
            wf_idx: 0,
            wf_filter: crate::wf_filter::WfFilter::default(),
            model_idx: 0,
            seen_wf: std::collections::HashMap::new(),
            seen_env: std::collections::HashMap::new(),
            hit: Hit::default(),
            wf_item_of: Vec::new(),
            tree_idx: 0,
            tree_offset: 0,
            expanded: std::collections::HashSet::new(),
            pane_activity: std::collections::HashMap::new(),
            copy: None,
            copy_search: None,
            copy_last: None,
            copy_hit: None,
            modal: None,
            detail: None,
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
        assert_eq!(ui.wf_filter.query, "ya");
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
        assert_eq!(ui.wf_filter.query, "f");
        handle_key(&mut ui, &board, esc()).unwrap();
        assert_eq!(ui.wf_filter.query, "", "Esc empties the query");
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
        assert_eq!(ui.wf_filter.query, "l", "but the filter stays applied");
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
        assert!(!ui.wf_filter.typing && ui.wf_filter.query.is_empty());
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
            })
            .collect();
        Board {
            workflows,
            ..Default::default()
        }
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
        let mut names: Vec<String> = (0..30).map(|i| format!("alpha-{:02}", i)).collect();
        for i in 0..2 {
            names.push(format!("beta-{:02}", i));
        }
        let board = board_with_wfs(&names);
        ui.wf_filter.query = "alpha".into();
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
    //! host/text on the REAL handler (modal_key), j/k + PgUp/PgDn + g/G move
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
            req: mpsc::channel::<UiRequest>(1).0,
            job_tx: std::sync::mpsc::channel::<JobDone>().0,
            jobs: std::sync::mpsc::channel::<JobDone>().1,
            view: View::Workflows,
            agent_idx: 0,
            panes: Vec::new(),
            pane_idx: 0,
            screen: String::new(),
            scroll: 0,
            screen_h: 0,
            history: 0,
            input: String::new(),
            direct: false,
            direct_buf: String::new(),
            ticks: 0,
            wf_idx: 0,
            wf_filter: crate::wf_filter::WfFilter::default(),
            model_idx: 0,
            seen_wf: std::collections::HashMap::new(),
            seen_env: std::collections::HashMap::new(),
            hit: Hit::default(),
            wf_item_of: Vec::new(),
            tree_idx: 0,
            tree_offset: 0,
            expanded: std::collections::HashSet::new(),
            pane_activity: std::collections::HashMap::new(),
            copy: None,
            copy_search: None,
            copy_last: None,
            copy_hit: None,
            modal: None,
            detail: None,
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
            }) => {
                assert_eq!(entries.len(), 4, "the board tail is snapshotted");
                assert_eq!(*query, "", "fresh filter");
                assert_eq!(*cursor, 0);
                assert_eq!(*hx, 0, "fresh journal starts un-scrolled");
            }
            other => panic!("F3 must open the journal, got {other:?}"),
        }
    }

    #[test]
    fn typing_filters_and_arrows_move_for_real() {
        let (mut ui, board) = board_with_journal();
        handle_key(&mut ui, &board, press(KeyCode::F(3))).unwrap();
        // Type `e` — only the beta host's line matches ("beta", "Failed");
        // a, d, l, t would also type (j/k/g/G are navigation, like the board).
        handle_key(&mut ui, &board, press(KeyCode::Char('e'))).unwrap();
        match &ui.modal {
            Some(Modal::Journal { query, cursor, .. }) => {
                assert_eq!(query, "e");
                assert_eq!(*cursor, 0);
            }
            _ => panic!("modal stays open"),
        }
        // `j` moves WITHIN the shown rows (`e` matches 3: kkk scan, relay
        // connect, beta task) and never types.
        handle_key(&mut ui, &board, press(KeyCode::Char('j'))).unwrap();
        match &ui.modal {
            Some(Modal::Journal { query, cursor, .. }) => {
                assert_eq!(query, "e", "j does not type");
                assert_eq!(*cursor, 1);
            }
            _ => panic!("modal stays open"),
        }
        // Backspace clears the filter; the full tail is visible again and
        // j/k now have rows to walk.
        handle_key(&mut ui, &board, press(KeyCode::Backspace)).unwrap();
        handle_key(&mut ui, &board, press(KeyCode::Char('j'))).unwrap();
        match &ui.modal {
            Some(Modal::Journal { query, cursor, .. }) => {
                assert_eq!(query, "");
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
                assert_eq!(query, "zz");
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
            req: mpsc::channel::<UiRequest>(1).0,
            job_tx: std::sync::mpsc::channel::<JobDone>().0,
            jobs: std::sync::mpsc::channel::<JobDone>().1,
            view: View::Workflows,
            agent_idx: 0,
            panes: Vec::new(),
            pane_idx: 0,
            screen: String::new(),
            scroll: 0,
            screen_h: 0,
            history: 0,
            input: String::new(),
            direct: false,
            direct_buf: String::new(),
            ticks: 0,
            wf_idx: 0,
            wf_filter: crate::wf_filter::WfFilter::default(),
            model_idx: 0,
            seen_wf: std::collections::HashMap::new(),
            seen_env: std::collections::HashMap::new(),
            hit: Hit::default(),
            wf_item_of: Vec::new(),
            tree_idx: 0,
            tree_offset: 0,
            expanded: std::collections::HashSet::new(),
            pane_activity: std::collections::HashMap::new(),
            copy: None,
            copy_search: None,
            copy_last: None,
            copy_hit: None,
            modal: None,
            detail: None,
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
        // hx survives a filter narrowing, and j/k still move rows.
        handle_key(&mut ui, &board, press(KeyCode::Char('e'))).unwrap();
        assert!(matches!(&ui.modal, Some(Modal::Journal { hx: 2, .. })));
        handle_key(&mut ui, &board, press(KeyCode::Char('j'))).unwrap();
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
    //! the picker (task_list over the wire), ⏎ toggles, `g` merges into the
    //! form, Esc returns unchanged. The form is CARRIED — a closed picker can
    //! never eat keys (the invisible-modal bug class).

    use super::*;

    fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        let mut k = KeyEvent::new(code, mods);
        k.kind = KeyEventKind::Press;
        k
    }

    fn arm_form(dst: &str) -> Modal {
        Modal::ArmForm(ArmFormData {
            join_any: false,
            field: 8,
            name: TextEditor::new("", true),
            dst: TextEditor::from(dst),
            prompt: TextEditor::new("", true),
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
        {
            let p = picker(&mut ui);
            assert_eq!(p.agent, "local");
            assert_eq!(p.hosts, vec!["kkk", "local"], "send-only drover is out");
        }
        // Pick one local task, then Tab → kkk: picks survive, tasks refresh.
        handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        handle_key(&mut ui, &board, key(KeyCode::Tab, KeyModifiers::NONE)).unwrap();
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
        assert_eq!(picker(&mut ui).agent, "local", "wrap-around");
        handle_key(&mut ui, &board, key(KeyCode::Char('g'), KeyModifiers::NONE)).unwrap();
        assert!(
            matches!(ui.modal, Some(Modal::ArmForm(_))),
            "g returns to the form"
        );
    }

    #[test]
    fn p_without_dst_toasts_and_keeps_the_form() {
        let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
        let board = ui.board.blocking_read().clone();
        ui.modal = Some(arm_form(""));
        handle_key(&mut ui, &board, key(KeyCode::Char('p'), KeyModifiers::NONE)).unwrap();
        assert!(
            matches!(ui.modal, Some(Modal::ArmForm(_))),
            "empty dst must keep the form open"
        );
        assert!(!ui.toasts.is_empty(), "missing dst must toast");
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
        assert!(ui.store.envelopes().unwrap().is_empty(), "nothing queued");
        // A `to` but an empty payload: the payload fires, still nothing.
        ui.modal = Some(Modal::SendForm {
            field: 2,
            to: TextEditor::from("local"),
            topic: TextEditor::new("", true),
            payload: TextEditor::new("", true),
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
        assert!(ui.store.envelopes().unwrap().is_empty(), "nothing queued");
        // A real payload queues (the happy path is intact).
        ui.modal = Some(Modal::SendForm {
            field: 2,
            to: TextEditor::from("local"),
            topic: TextEditor::from("proof"),
            payload: TextEditor::from("reply INBOXPROOF"),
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
        // `x` closes the detail and opens the cancel confirm.
        handle_key(&mut ui, &board, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
        assert!(ui.detail.is_none(), "x hands over to the confirm");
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
        assert!(ui.detail.is_none(), "the form replaces the detail");
        // Esc/⏎ still go back.
        ui.modal = None;
        ui.detail = Some(Detail::Workflow("w-detail".into()));
        handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
        assert!(ui.detail.is_none(), "esc still backs out");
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
            reply: reply.map(|s| s.into()),
            created_at: at,
            delivered_at: None,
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
                assert_eq!(query, "inboxproof");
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
            reply: reply.map(|s| s.into()),
            created_at: at,
            delivered_at: None,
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
        let rows = dialog_picker_rows(&sessions, &active, 0, now);
        assert_eq!(rows.len(), 3, "header + 2 sessions");
        let fresh = rows[1]
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect::<String>();
        let old = rows[2]
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect::<String>();
        assert!(fresh.contains(" ● "), "the live session is marked: {fresh}");
        assert!(fresh.contains("1m"), "the fresh age rides: {fresh}");
        assert!(old.contains("1h"), "the old age differs: {old}");
        assert!(fresh.contains("(без названия)"), "the title rides");
        assert!(!old.contains(" ● "), "a non-live row is unmarked: {old}");
        // The window: 20 sessions, cursor 10 → rows around the cursor.
        let many: Vec<SessionMeta> = (0..20).map(|i| mk(&format!("s-{i}"), now)).collect();
        let rows = dialog_picker_rows(&many, &[], 10, now);
        assert_eq!(rows.len(), 16, "header + the 14-row window + the counter");
        assert!(
            rows.last()
                .unwrap()
                .spans
                .iter()
                .any(|s| s.content.contains("… 17 of 20")),
            "the tail counter names the position"
        );
    }

    /// The help is longer than its modal: F1 opens it, j/End scroll the
    /// body (the transcript's windowing), esc still closes for real. The
    /// scroll clamps at the render (the tail is reachable, the head at 0).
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
        eprintln!("SUBDBG modal={:?} src={:?}", ui.modal.is_some(), wf.sources);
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
mod hosts_card_tests {
    //! Wave-7 find: the host card said "scanning… / indexing…" forever for a
    //! send-only peer (nothing ever scans it), so the hosts view looked broken
    //! whenever the cursor sat on drover itself. And a failed scan was
    //! indistinguishable from one still in flight.

    use super::*;

    fn agent(id: &str, name: &str, accepts: bool) -> drover_core::AgentInfo {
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
        let t = text(&agent_detail_lines(&a, &b));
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
        let t = text(&agent_detail_lines(&a, &b));
        assert!(t.contains("scanning…"), "a real host does scan: {t}");
    }

    #[test]
    fn a_failed_scan_is_an_error_not_an_endless_loader() {
        let mut b = Board::default();
        b.scan_err.insert("h1".into(), "no reply within 60s".into());
        let a = agent("h1", "kkk", true);
        let t = text(&agent_detail_lines(&a, &b));
        assert!(t.contains("scan failed"), "the error is shown: {t}");
        assert!(t.contains("no reply within 60s"), "and names it: {t}");
        assert!(t.contains("d re-scans"), "and says what to do: {t}");
    }
}
