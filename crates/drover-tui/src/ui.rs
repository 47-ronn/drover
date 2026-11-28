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

use crate::text_editor::TextEditor;

/// Entry (async main): spawn the console thread.
pub fn run(
    board: SharedBoard,
    store: Arc<Store>,
    wake: mpsc::Sender<()>,
    req: mpsc::Sender<UiRequest>,
) -> Result<()> {
    std::thread::Builder::new()
        .name("drover-console".into())
        .spawn(move || {
            let mut terminal = ratatui::init();
            let result = app(&mut terminal, board, store, wake, req);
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

/// The F1 help text (an Info modal).
const HELP: &str = "\
drover — the console

[1] screen    the agent wrapper: live terminal, type + ⏎ sends into it
              ↑/↓ pick agent · ←/→ pick pane · ctrl+p start · ctrl+k kill

[2] workflows  the board (grouped NEEDS YOU / running / waiting / ended)
              j/k move · y approve · x cancel · a arm · s message · ⏎ details

[3] hosts     what each host really runs — auto-scanned at startup:
              CLIs + dialogs indexed by the host's own agent.
              ⏎ dialogs: pick one → resume it · / search the whole history
              m model · K api key · d re-scan (auto anyway)

views:       Tab cycles from anywhere · 1/2/3 jump in the list views
             (in [1] screen digits type into the pane — it's a keyboard)
ctrl+q quits from anywhere; esc backs out of anything.";

// === palette: one meaning per color (herdr/compozy lesson) ==============

pub struct Palette {
    pub accent: Color,
    pub text: Color,
    pub subtext: Color,
    pub green: Color,
    pub yellow: Color,
    pub red: Color,
    pub peach: Color,
    pub border: Color,
}
pub const PAL: Palette = Palette {
    accent: Color::Cyan,
    text: Color::Reset,
    subtext: Color::DarkGray,
    green: Color::Green,
    yellow: Color::Yellow,
    red: Color::Red,
    peach: Color::Rgb(250, 179, 135),
    border: Color::DarkGray,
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
    /// Arm a workflow (name, dst, prompt, verify, gate). The dst field has a
    /// hint from the roster (Fleet agents — press ↑↓ in it to pick).
    ArmForm {
        field: usize,
        name: TextEditor,
        dst: TextEditor,
        prompt: TextEditor,
        verify: TextEditor,
        gate: bool,
    },
    /// Send a message into a WORKING agent's context.
    SendForm {
        field: usize,
        to: TextEditor,
        topic: TextEditor,
        payload: TextEditor,
    },
    /// Set the model of (agent, kind): pick from the CLI's LIVE model list
    /// (`opencode models`), not type blind. Empty list = free-text fallback.
    ModelPicker {
        agent: String,
        kind: AgentKind,
        models: Vec<String>,
        current: Option<String>,
        cursor: usize,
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
    Info { title: String, body: String },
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

enum Detail {
    Workflow(String),
}

struct Ui {
    board: SharedBoard,
    store: Arc<Store>,
    wake: mpsc::Sender<()>,
    /// Wire-command channel into the engine's live peer.
    req: mpsc::Sender<UiRequest>,

    view: View,
    /// Sidebar agent selection (index into board.agents).
    agent_idx: usize,
    /// Panes of the selected agent (from `pane_list`).
    panes: Vec<drover_core::remote_agents_shared::PaneInfo>,
    pane_idx: usize,
    /// Last pane screen (from `pane_read`), rendered as-is.
    screen: String,
    /// Composing input line (sent into the pane on ⏎).
    input: String,
    /// Tick counter for the screen poll (every ~1 s).
    ticks: u32,

    wf_idx: usize,
    model_idx: usize,

    modal: Option<Modal>,
    detail: Option<Detail>,
    toasts: Vec<Toast>,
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
    /// Issue one wire command (blocking reply).
    fn cmd(
        &self,
        agent: &str,
        cmd: drover_core::remote_agents_shared::Command,
    ) -> Result<drover_core::remote_agents_shared::CommandResult> {
        use drover_core::models::Cmd;
        models::ReqCmd(&self.req).run(agent, cmd)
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
        match self.cmd(&name, drover_core::remote_agents_shared::Command::PaneList) {
            Ok(drover_core::remote_agents_shared::CommandResult::PaneList { panes }) => {
                self.pane_idx = self.pane_idx.min(panes.len().saturating_sub(1));
                self.panes = panes;
            }
            _ => {
                self.panes.clear();
            }
        }
    }
    /// Read the selected pane's screen.
    fn refresh_screen(&mut self) {
        let Some(p) = self.pane() else { return };
        let name = self.agent_name();
        if let Ok(drover_core::remote_agents_shared::CommandResult::PaneText { text }) = self.cmd(
            &name,
            drover_core::remote_agents_shared::Command::PaneRead {
                target: p.target.clone(),
                history: 0,
            },
        ) {
            self.screen = text;
        }
    }
    /// Send the input line into the selected pane.
    fn send_input(&mut self) {
        let Some(p) = self.pane() else { return };
        let name = self.agent_name();
        let text = std::mem::take(&mut self.input);
        if name.is_empty() || text.is_empty() {
            return;
        }
        match self.cmd(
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
) -> Result<()> {
    let mut ui = Ui {
        board,
        store,
        wake,
        req,
        view: View::Screen,
        agent_idx: 0,
        panes: Vec::new(),
        pane_idx: 0,
        screen: String::new(),
        input: String::new(),
        ticks: 0,
        wf_idx: 0,
        model_idx: 0,
        modal: None,
        detail: None,
        toasts: Vec::new(),
    };
    // First paint: prime the pane list for the top agent.
    ui.refresh_panes();
    ui.refresh_screen();
    loop {
        let snapshot: Board = ui.board.blocking_read().clone();
        terminal.draw(|f| render(f, &snapshot, &mut ui))?;

        let deadline = std::time::Duration::from_millis(250);
        if crossterm::event::poll(deadline)? {
            let ev = crossterm::event::read()?;
            if let Event::Key(key) = ev {
                if key.kind == KeyEventKind::Press {
                    handle_key(&mut ui, &snapshot, key)?;
                }
            }
        } else {
            // No key: poll the agent screen at ~1 Hz in the screen view.
            ui.ticks = ui.ticks.wrapping_add(1);
            if ui.view == View::Screen
                && ui.modal.is_none()
                && ui.detail.is_none()
                && ui.ticks % 4 == 0
            {
                ui.refresh_screen();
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
    if ctrl && matches!(code, KeyCode::Char('q') | KeyCode::Char('c')) {
        return Err(anyhow!(QUIT));
    }

    // A modal swallows the rest.
    if let Some(modal) = ui.modal.clone() {
        return modal_key(ui, modal, &key);
    }
    // A detail screen: Esc/⏎ back.
    if ui.detail.is_some() {
        if matches!(code, KeyCode::Esc | KeyCode::Enter) {
            ui.detail = None;
        }
        return Ok(());
    }

    // Global keys.
    match code {
        KeyCode::Char('q') if ctrl => return Err(anyhow!(QUIT)),
        KeyCode::Char('c') if ctrl => return Err(anyhow!(QUIT)),
        KeyCode::F(1) | KeyCode::Char('?') => {
            ui.modal = Some(Modal::Info {
                title: " help ".into(),
                body: HELP.into(),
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
                ui.refresh_panes();
                ui.refresh_screen();
            }
        }
        KeyCode::Down => {
            let n = ui.agents().len();
            if n > 0 && ui.agent_idx + 1 < n {
                ui.agent_idx += 1;
                ui.refresh_panes();
                ui.refresh_screen();
            }
        }
        KeyCode::Left => {
            if !ui.panes.is_empty() {
                ui.pane_idx = ui.pane_idx.saturating_sub(1);
                ui.refresh_screen();
            }
        }
        KeyCode::Right => {
            if ui.pane_idx + 1 < ui.panes.len() {
                ui.pane_idx += 1;
                ui.refresh_screen();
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
        KeyCode::Char(c) if !ctrl => ui.input.push(c),
        // Pane lifecycle.
        KeyCode::Char('p') if ctrl => {
            let agent = ui.agent_name();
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
    let rows = board_rows(board);
    let n = rows.len();
    match code {
        KeyCode::Down | KeyCode::Char('j') => {
            if n > 0 {
                ui.wf_idx = (ui.wf_idx + 1).min(n - 1);
            }
        }
        KeyCode::Up | KeyCode::Char('k') => {
            ui.wf_idx = ui.wf_idx.saturating_sub(1);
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
        KeyCode::Char('a') => {
            ui.modal = Some(Modal::ArmForm {
                field: 0,
                name: TextEditor::new("", true),
                dst: TextEditor::new("", true),
                prompt: TextEditor::new("", true),
                verify: TextEditor::new("", true),
                gate: false,
            });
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
        KeyCode::Esc => {
            ui.view = View::Screen;
            ui.refresh_panes();
            ui.refresh_screen();
        }
        _ => {}
    }
    Ok(())
}

// === hosts view ==========================================================

/// Manual "go look again": the engine auto-scans at startup and once a
/// minute; this is the impatient version.
fn rescan_selected(ui: &mut Ui) {
    let Some(a) = ui.agent() else { return };
    let (tx, rx) = tokio::sync::oneshot::channel();
    let sent = ui.req.blocking_send(UiRequest::Rescan {
        agent: a.id.clone(),
        reply: tx,
    });
    match sent {
        Ok(()) => {
            // Wait for the scan so the board updates in one step.
            let _ = rx.blocking_recv();
            toast(ui, format!("re-scanned {}", a.name), false);
        }
        Err(_) => toast(ui, "drover engine is gone".into(), true),
    }
}

/// The detected CLIs of `agent` from the board's auto-scan. None = the scan
/// hasn't landed yet (host joined a moment ago).
fn board_detected<'b>(board: &'b Board, agent: &str) -> Option<&'b Vec<models::Detected>> {
    board.detected.get(agent)
}

fn host_keys(ui: &mut Ui, board: &Board, key: KeyEvent) -> Result<()> {
    let code = key.code;
    let n = ui.agents().len();
    match code {
        KeyCode::Down | KeyCode::Char('j') => {
            if n > 0 {
                ui.model_idx = (ui.model_idx + 1).min(n - 1);
                ui.agent_idx = ui.model_idx;
            }
        }
        KeyCode::Up | KeyCode::Char('k') => {
            ui.model_idx = ui.model_idx.saturating_sub(1);
            ui.agent_idx = ui.model_idx;
        }
        KeyCode::Char('d') => rescan_selected(ui),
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
            let current = models::inspect(&models::ReqCmd(&ui.req), &a.id, d)
                .ok()
                .and_then(|s| s.model);
            // The LIVE model list from the host's CLI (opencode models):
            // picking beats typing blind. Empty → free-text form.
            let list = models::list_models(&models::ReqCmd(&ui.req), &a.id, d).unwrap_or_default();
            if list.is_empty() {
                ui.modal = Some(Modal::ModelForm {
                    agent: a.id.clone(),
                    kind: d.kind,
                    value: TextEditor::from(current.as_deref().unwrap_or("")),
                });
            } else {
                let cursor = current
                    .as_ref()
                    .and_then(|c| list.iter().position(|m| m == c))
                    .unwrap_or(0);
                ui.modal = Some(Modal::ModelPicker {
                    agent: a.id.clone(),
                    kind: d.kind,
                    models: list,
                    current,
                    cursor,
                });
            }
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
            let Some(d) = dets.iter().find(|d| d.kind.editable()) else {
                toast(ui, format!("no editable CLI on {}", a.name), true);
                return Ok(());
            };
            // Providers from the host's auth slots; default = openrouter,
            // or the first existing slot if openrouter is absent.
            let mut providers =
                models::list_providers(&models::ReqCmd(&ui.req), &a.id, d).unwrap_or_default();
            if !providers.contains(&models::DEFAULT_KEY_PROVIDER.to_string()) {
                providers.insert(0, models::DEFAULT_KEY_PROVIDER.into());
            }
            ui.modal = Some(Modal::KeyForm {
                agent: a.id.clone(),
                kind: d.kind,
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
            let Some(a) = ui.agent() else { return Ok(()) };
            ui.modal = Some(Modal::SearchForm {
                agent: a.id.clone(),
                query: TextEditor::new("", true),
            });
        }
        KeyCode::Enter => {
            // The host's indexed dialogs: pick one → resume it in place.
            let Some(a) = ui.agent() else { return Ok(()) };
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

fn modal_key(ui: &mut Ui, modal: Modal, key: &KeyEvent) -> Result<()> {
    match modal {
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
        Modal::Info { .. } => {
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
        Modal::ArmForm {
            field,
            name,
            dst,
            prompt,
            verify,
            gate,
        } => {
            let (mut f, mut nm, mut ds, mut pr, mut vf, mut g) =
                (field, name, dst, prompt, verify, gate);
            let mut fields: [&mut TextEditor; 4] = [&mut nm, &mut ds, &mut pr, &mut vf];
            let n_fields = 4usize + 1; // + gate row
            match key.code {
                KeyCode::Down | KeyCode::Tab => f = (f + 1) % n_fields,
                KeyCode::Up | KeyCode::BackTab => f = f.saturating_sub(1),
                KeyCode::Char(' ') if f == 4 => {
                    g = !g;
                }
                KeyCode::Esc => {
                    ui.modal = None;
                    return Ok(());
                }
                KeyCode::Enter => {
                    // submit
                    ui.modal = None;
                    let wf = Workflow {
                        id: uuid::Uuid::new_v4().to_string(),
                        name: nm.trim().to_string(),
                        sources: vec![],
                        join: drover_core::Join::All,
                        dst_agent: ds.trim().to_string(),
                        prompt: pr.trim().to_string(),
                        verify: if vf.trim().is_empty() {
                            None
                        } else {
                            Some(drover_core::VerifyStep {
                                agent: ds.trim().to_string(),
                                command: vf.trim().to_string(),
                            })
                        },
                        max_iterations: 1,
                        require_gate: g,
                        state: "armed".into(),
                        iterations: 0,
                        fired_task: None,
                        note: None,
                        created_at: drover_core::now_ms(),
                        state_changed_at: drover_core::now_ms(),
                        wake_at: None,
                    };
                    match ui.store.insert(&wf) {
                        Ok(true) => {
                            toast(ui, format!("armed '{}'", wf.name), false);
                            let _ = ui.wake.try_send(());
                        }
                        Ok(false) => toast(ui, "workflow id exists".into(), true),
                        Err(e) => toast(ui, format!("arm: {e}"), true),
                    }
                    return Ok(());
                }
                KeyCode::Char(' ') => {
                    if let Some(b) = fields.get_mut(f) {
                        b.insert(" ");
                    }
                }
                _ => {
                    if let Some(b) = fields.get_mut(f) {
                        b.handle_key(key);
                    }
                }
            }
            ui.modal = Some(Modal::ArmForm {
                field: f,
                name: nm,
                dst: ds,
                prompt: pr,
                verify: vf,
                gate: g,
            });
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
        } => {
            let n = list.len();
            let mut c = cursor;
            match key.code {
                KeyCode::Esc => ui.modal = None,
                KeyCode::Down | KeyCode::Char('j') => c = (c + 1).min(n - 1),
                KeyCode::Up | KeyCode::Char('k') => c = c.saturating_sub(1),
                KeyCode::Enter => {
                    ui.modal = None;
                    let pick = list.get(c).cloned().unwrap_or_default();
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
                    });
                    return Ok(());
                }
            }
            ui.modal = Some(Modal::ModelPicker {
                agent,
                kind,
                models: list,
                current,
                cursor: c,
            });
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

    // Header: brand · room · link · view.
    {
        let link = if board.connected {
            Span::styled("●", Style::new().fg(PAL.green))
        } else {
            Span::styled("○ offline", Style::new().fg(PAL.red))
        };
        f.render_widget(
            Line::from(vec![
                Span::styled("drover", Style::new().bold().fg(PAL.accent)),
                Span::raw("  "),
                Span::styled(board.title(), Style::new().fg(PAL.subtext)),
                Span::raw("  "),
                link,
                Span::raw("   "),
                Span::styled(
                    format!("[{}] ", ui.view.title()),
                    Style::new().fg(PAL.accent).bold(),
                ),
                Span::styled("tab cycles views · F1 help", Style::new().fg(PAL.subtext)),
            ]),
            header,
        );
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
                Span::styled("↑↓ agent · ←→ pane", Style::new().fg(PAL.subtext)),
                Span::raw("   type + ⏎ → send into the pane   "),
                Span::styled("ctrl+p start · ctrl+k kill", Style::new().fg(PAL.subtext)),
                Span::raw("   2 workflows   "),
                Span::styled("ctrl+q quit", Style::new().fg(PAL.peach)),
            ],
            View::Workflows => vec![
                Span::styled(
                    "j/k move · y approve · x cancel",
                    Style::new().fg(PAL.subtext),
                ),
                Span::raw("   "),
                Span::styled("a arm · s message · ⏎ details", Style::new().fg(PAL.accent)),
                Span::raw("   esc screen"),
            ],
            View::Hosts => vec![
                Span::styled("j/k host · d re-scan (auto)", Style::new().fg(PAL.subtext)),
                Span::raw("   "),
                Span::styled(
                    "⏎ dialogs · / search history · m model · K key",
                    Style::new().fg(PAL.accent),
                ),
                Span::raw("   esc screen"),
            ],
        };
        f.render_widget(Line::from(spans), footer);
    }

    if let Some(modal) = &ui.modal {
        render_modal(f, body, modal);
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
            vec![Span::styled(
                " no panes — ctrl+p to start one",
                Style::new().fg(PAL.subtext),
            )]
        } else {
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
                    vec![
                        Span::styled(format!(" {:>2}:{}", i + 1, p.window), style),
                        if p.dead {
                            Span::styled("✝", Style::new().fg(PAL.peach))
                        } else {
                            Span::raw("")
                        },
                    ]
                })
                .collect()
        };
        f.render_widget(Line::from(pane_spans), panes_area);

        // The screen: last pane_read, shown as-is.
        let lines: Vec<Line> = ui
            .screen
            .lines()
            .map(|l| Line::from(Span::raw(l.to_string())))
            .collect();
        let agent_name = board
            .agents
            .get(ui.agent_idx)
            .map(|a| a.name.clone())
            .unwrap_or_default();
        let pane_target = ui.pane().map(|p| p.target.clone()).unwrap_or_default();
        let title = format!(" {agent_name} {pane_target} ");
        let screen = Paragraph::new(lines)
            .block(simple_block(&title))
            .wrap(Wrap { trim: false });
        f.render_widget(screen, screen_area);

        // The input line (what ⏎ will send).
        f.render_widget(
            Line::from(vec![
                Span::styled("input ▏ ", Style::new().fg(PAL.accent)),
                Span::raw(ui.input.clone()),
                Span::styled("▍", Style::new().fg(PAL.accent)),
                Span::styled("   ⏎ send · esc clear", Style::new().fg(PAL.subtext)),
            ]),
            input_area,
        );
    }
}

// --- workflows view ------------------------------------------------------

fn render_workflows(f: &mut ratatui::Frame, board: &Board, ui: &mut Ui, area: Rect) {
    let rows = board_rows(board);
    let mut items: Vec<ListItem> = Vec::new();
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
        let sel = i == ui.wf_idx;
        let name_style = if sel {
            Style::new().fg(PAL.accent).bold()
        } else {
            Style::new().fg(PAL.text)
        };
        let note = w
            .note
            .clone()
            .map(|n| drover_core::workflow::truncate(&n, 50))
            .unwrap_or_default();
        items.push(ListItem::new(Line::from(vec![
            Span::styled("  ", Style::new()),
            Span::styled(w.name.clone(), name_style),
            Span::styled(
                format!("  {} {}·{}", w.join.as_str(), w.sources.len(), w.dst_agent),
                Style::new().fg(PAL.subtext),
            ),
            Span::styled(
                format!(" {}/{}", w.iterations, w.max_iterations),
                Style::new().fg(PAL.subtext),
            ),
            Span::styled(format!("  {note}"), Style::new().fg(PAL.subtext)),
        ])));
    }
    let empty = rows.is_empty();
    let list = List::new(if empty {
        vec![ListItem::new(Line::from(Span::styled(
            "no workflows — a to arm one",
            Style::new().fg(PAL.subtext),
        )))]
    } else {
        items
    })
    .block(simple_block(" workflows — the board "))
    .highlight_style(Style::new().bg(PAL.subtext));
    let mut st = ListState::default();
    st.select(Some(ui.wf_idx));
    f.render_stateful_widget(list, area, &mut st);
}

// --- models view ---------------------------------------------------------

fn render_hosts(f: &mut ratatui::Frame, board: &Board, ui: &mut Ui, area: Rect) {
    let [side, detail] =
        Layout::horizontal([Constraint::Length(30), Constraint::Min(8)]).areas(area);

    let items: Vec<ListItem> = board
        .agents
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let sel = i == ui.model_idx;
            let style = if sel {
                Style::new().fg(PAL.accent).bold()
            } else {
                Style::new().fg(PAL.text)
            };
            let (kinds, hint) = match board.detected.get(&a.id) {
                Some(d) if d.is_empty() => (String::new(), "  (no CLIs)".to_string()),
                Some(d) => (
                    format!(
                        "  {}",
                        d.iter()
                            .map(|x| x.kind.as_str())
                            .collect::<Vec<_>>()
                            .join(",")
                    ),
                    String::new(),
                ),
                // Auto-scan in flight: this host joined a moment ago.
                None => (String::new(), "  …".to_string()),
            };
            ListItem::new(Line::from(vec![
                Span::styled(a.name.clone(), style),
                Span::styled(kinds, Style::new().fg(PAL.subtext)),
                Span::styled(hint, Style::new().fg(PAL.subtext)),
            ]))
        })
        .collect();
    let list = List::new(items)
        .block(simple_block(" hosts "))
        .highlight_style(Style::new().bg(PAL.subtext));
    let mut st = ListState::default();
    st.select(Some(ui.model_idx));
    f.render_stateful_widget(list, side, &mut st);

    // Right: the selected host's card (CLIs, models/keys, indexed dialogs).
    let lines = board
        .agents
        .get(ui.model_idx)
        .map(|a| agent_detail_lines(a, board))
        .unwrap_or_default();
    f.render_widget(
        Paragraph::new(lines)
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

fn render_modal(f: &mut ratatui::Frame, area: Rect, modal: &Modal) {
    let popup = centered(area, 60, 50);
    f.render_widget(Clear, popup);
    let (title, lines): (&str, Vec<Line>) = match modal {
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
        Modal::Info { title, body } => (title.as_str(), body.lines().map(Line::from).collect()),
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
        Modal::ArmForm {
            field,
            name,
            dst,
            prompt,
            verify,
            gate,
        } => (
            " arm a workflow ",
            vec![
                form_line("name", name, *field == 0),
                form_line("dst", dst, *field == 1),
                form_line("prompt", prompt, *field == 2),
                form_line("verify", verify, *field == 3),
                Line::from(format!(
                    "gate    {}   (tab here, space toggles)",
                    if *gate {
                        "YES — parked for a human"
                    } else {
                        "no"
                    }
                )),
                Line::from(""),
                Line::from(Span::styled(
                    "tab next · ⏎ arm · esc cancel",
                    Style::new().fg(PAL.subtext),
                )),
            ],
        ),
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
            ..
        } => {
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
        } => {
            let height = 14usize.min(sessions.len());
            let start = cursor.saturating_sub(height / 2);
            let mut rows: Vec<Line> = vec![Line::from(Span::styled(
                " indexed dialogs — j/k move · ⏎ resume · esc cancel ",
                Style::new().fg(PAL.subtext),
            ))];
            for (i, s) in sessions.iter().enumerate().skip(start).take(height) {
                let sel = i == *cursor;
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
                    Span::styled(shorten(&s.title, 48), style),
                ]));
            }
            if sessions.len() > height {
                rows.push(Line::from(Span::styled(
                    format!("… {} of {}", start + height, sessions.len()),
                    Style::new().fg(PAL.subtext),
                )));
            }
            (" dialogs on this host ", rows)
        }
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
    };
    let p = Paragraph::new(lines).wrap(Wrap { trim: false }).block(
        Block::new()
            .borders(Borders::ALL)
            .border_style(Style::new().fg(PAL.accent))
            .title(title),
    );
    f.render_widget(p, popup);
}

fn form_line(label: &str, value: &TextEditor, focused: bool) -> Line<'static> {
    let style = if focused {
        Style::new().fg(PAL.accent).bold()
    } else {
        Style::new().fg(PAL.subtext)
    };
    let (vis, _) = value.viewport(34);
    let mut spans = vec![
        Span::styled(format!("{label:<10}"), style),
        Span::styled(vis, Style::new().fg(PAL.text)),
    ];
    if focused {
        spans.push(Span::styled("▏", Style::new().fg(PAL.accent)));
    }
    Line::from(spans)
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
        Detail::Workflow(id) => match board.workflows.iter().find(|w| &w.id == id) {
            Some(w) => wf_detail(w, board),
            None => ratatui::text::Text::raw(format!("workflow {id} is gone")),
        },
    };
    f.render_widget(Clear, area);
    let title = match detail {
        Detail::Workflow(_) => " workflow · esc back ",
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

fn simple_block(title: &str) -> Block<'_> {
    Block::new()
        .borders(Borders::ALL)
        .border_style(Style::new().fg(PAL.border))
        .title(title)
}
