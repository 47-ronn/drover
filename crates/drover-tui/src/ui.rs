//! The console — drover's working environment (Herdr's lesson: the TUI IS
//! the product; Compozy's rule: NEEDS YOU is the only loud color).
//!
//! Five tabs, one screen:
//!
//! ```text
//! ┌ drover · room · link · … ────────────────────────────────────────┐
//! │ [1 workflows] [2 fleet] [3 panes] [4 messages] [5 models]  ← Tab/1-5
//! ├──────────────────────────────────────────────────────────────────┤
//! │  tab body (table/list)      ← j/k moves, ⏎ detail                │
//! ├──────────────────────────────────────────────────────────────────┤
//! │  toasts (fading action feedback)                                  │
//! └ footer: keys of the moment ──────────────────────────────────────┘
//! ```
//!
//! `a` arms a workflow (modal form), `s` sends a message, `m`/`k` edit the
//! selected model/key (modal), `p` starts a pane. Popups are centered
//! (Herdr's geometry: ≥6×4, default half the screen). Keys mirror Herdr:
//! Tab cycles, digits jump, Esc backs out, `q` quits.
//!
//! The loop runs on a dedicated OS thread (terminal I/O + `blocking_read`
//! snapshots); the tokio engine owns the async side; the two meet in the
//! shared [`Board`], the store, and the [`UiRequest`] channel.

use anyhow::{anyhow, Result};
use crossterm::event::{Event, KeyCode, KeyEventKind};
use drover_core::remote_agents_shared::Command as Wire;
use drover_core::workflow::WfState;
use drover_core::{models, AgentKind, Board, SharedBoard, Store, UiRequest, Workflow};
use ratatui::{
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{
        Block, Borders, Clear, List, ListItem, ListState, Paragraph, Row, Table, TableState, Wrap,
    },
};
use std::sync::Arc;
use tokio::sync::mpsc;

/// Entry point (called from the async main): spawn the console thread.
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
            // The QUIT sentinel is a clean exit, not an error.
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

// === semantic palette (Herdr's Catppuccin lesson: color = meaning) =======

/// Semantic colors — one meaning each, so the eye learns where to look.
pub struct Palette {
    pub accent: Color,  // drover brand / selection
    pub text: Color,    // main text
    pub subtext: Color, // dim labels
    pub green: Color,   // done / success
    pub yellow: Color,  // working
    pub red: Color,     // NEEDS YOU — the only loud color
    pub peach: Color,   // warnings / interrupted
    pub border: Color,  // pane borders
}

pub const PAL: Palette = Palette {
    accent: Color::Cyan,
    text: Color::White,
    subtext: Color::DarkGray,
    green: Color::Green,
    yellow: Color::Yellow,
    red: Color::Red,
    peach: Color::Rgb(250, 179, 135), // catppuccin peach
    border: Color::DarkGray,
};

// === tabs ================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Workflows,
    Fleet,
    Panes,
    Messages,
    Models,
}

impl Tab {
    const ALL: [Tab; 5] = [
        Tab::Workflows,
        Tab::Fleet,
        Tab::Panes,
        Tab::Messages,
        Tab::Models,
    ];
    fn title(self) -> &'static str {
        match self {
            Tab::Workflows => "workflows",
            Tab::Fleet => "fleet",
            Tab::Panes => "panes",
            Tab::Messages => "messages",
            Tab::Models => "models",
        }
    }
    fn index(self) -> usize {
        match self {
            Tab::Workflows => 0,
            Tab::Fleet => 1,
            Tab::Panes => 2,
            Tab::Messages => 3,
            Tab::Models => 4,
        }
    }
}

// === modal overlays ======================================================

/// A modal: a centered popup over the tab view (form / confirm / info).
#[derive(Debug, Clone)]
enum Modal {
    /// Arm workflow form: field cursor + values.
    ArmForm { field: usize, values: ArmValues },
    /// Send-message form.
    SendForm { field: usize, values: SendValues },
    /// Edit the model of (agent, kind).
    ModelForm {
        agent: String,
        kind: AgentKind,
        value: String,
    },
    /// Edit the API key of (agent, kind).
    KeyForm {
        agent: String,
        kind: AgentKind,
        provider: String,
        value: String,
    },
    /// Pane start form.
    PaneForm { field: usize, values: PaneValues },
    /// Yes/no confirm (e.g. "kill pane X on web-1?").
    Confirm {
        question: String,
        then_do: Box<Action>,
    },
    /// Info text (errors, hints) — any key closes.
    #[allow(dead_code)] // surfaced by long-running ops (next); kept wired
    Info { title: String, body: String },
}

#[derive(Debug, Clone, Default)]
struct ArmValues {
    name: crate::TextEditor,
    dst: crate::TextEditor,
    prompt: crate::TextEditor,
    verify: crate::TextEditor,
    max_iter: crate::TextEditor,
    gate: bool,
    wake_in: crate::TextEditor,
}

#[derive(Debug, Clone, Default)]
struct SendValues {
    to: crate::TextEditor,
    topic: crate::TextEditor,
    payload: crate::TextEditor,
}

#[derive(Debug, Clone, Default)]
struct PaneValues {
    agent: crate::TextEditor,
    name: crate::TextEditor,
    command: crate::TextEditor,
}

/// A follow-up action for Confirm.
#[derive(Debug, Clone)]
enum Action {
    KillPane { agent: String, target: String },
    CancelWorkflow { id: String },
}

// === toasts ==============================================================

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

// === UI state ============================================================

enum Detail {
    Workflow(String),
    Agent(String),
}

struct Ui {
    board: SharedBoard,
    store: Arc<Store>,
    wake: mpsc::Sender<()>,
    /// Wire-command channel into the engine's live peer (panes, models).
    req: mpsc::Sender<UiRequest>,
    tab: Tab,
    wf_state: TableState,
    agent_state: ListState,
    pane_state: ListState,
    msg_state: TableState,
    model_state: ListState,
    modal: Option<Modal>,
    toasts: Vec<Toast>,
    detail: Option<Detail>,
    /// Detected CLIs per agent id (models tab cache).
    detected: std::collections::HashMap<String, Vec<models::Detected>>,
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
        tab: Tab::Workflows,
        wf_state: TableState::default(),
        agent_state: ListState::default(),
        pane_state: ListState::default(),
        msg_state: TableState::default(),
        model_state: ListState::default(),
        modal: None,
        toasts: Vec::new(),
        detail: None,
        detected: std::collections::HashMap::new(),
    };
    ui.wf_state.select(Some(0));
    loop {
        let snapshot: Board = ui.board.blocking_read().clone();
        terminal.draw(|f| render(f, &snapshot, &mut ui))?;

        // Poll keys (timeout → re-render for toasts/board refresh).
        let deadline = std::time::Duration::from_millis(250);
        if !crossterm::event::poll(deadline)? {
            ui.toasts
                .retain(|t| t.age() < std::time::Duration::from_secs(6));
            continue;
        }
        let ev = crossterm::event::read()?;
        let Event::Key(key) = ev else { continue };
        if key.kind != KeyEventKind::Press {
            continue;
        }
        handle_key(&mut ui, &snapshot, key.code, &key)?;
        ui.toasts
            .retain(|t| t.age() < std::time::Duration::from_secs(6));
    }
}

// === key handling =======================================================

fn handle_key(
    ui: &mut Ui,
    board: &Board,
    code: KeyCode,
    key: &crossterm::event::KeyEvent,
) -> Result<()> {
    // A modal swallows every key.
    if let Some(modal) = ui.modal.clone() {
        return modal_key(ui, board, modal, code, key);
    }
    // A detail screen: Esc/q backs out, everything else ignored.
    if ui.detail.is_some() {
        if matches!(code, KeyCode::Esc | KeyCode::Char('q')) {
            ui.detail = None;
        }
        return Ok(());
    }

    // Global keys.
    match code {
        KeyCode::Char('q') => {
            ui.detail = None;
            // `q` quits only outside modals/details; here we are on tabs.
            return Err(anyhow!(QUIT));
        }
        KeyCode::Tab | KeyCode::BackTab => {
            ui.tab = Tab::ALL[(ui.tab.index() + 1) % Tab::ALL.len()];
            return Ok(());
        }
        KeyCode::Char('r') => {
            let _ = ui.wake.try_send(());
            return Ok(());
        }
        _ => {}
    }
    // Digits jump to a tab (1-5) — Herdr-style.
    if let KeyCode::Char(c) = code {
        if let Some(d) = c.to_digit(10) {
            if (1..=5).contains(&d) {
                ui.tab = Tab::ALL[(d - 1) as usize];
                return Ok(());
            }
        }
    }

    match ui.tab {
        Tab::Workflows => workflow_keys(ui, board, code),
        Tab::Fleet => fleet_keys(ui, board, code),
        Tab::Panes => pane_keys(ui, code),
        Tab::Messages => message_keys(ui, code),
        Tab::Models => model_keys(ui, code),
    }
}

// A sentinel message meaning "quit" (unwinds the console loop cleanly; the
// main thread maps it back to Ok(())).
const QUIT: &str = "__drover_quit__";

fn is_quit(e: &anyhow::Error) -> bool {
    e.to_string().contains(QUIT)
}

// === workflows tab ======================================================

fn workflow_keys(ui: &mut Ui, board: &Board, code: KeyCode) -> Result<()> {
    let n = board.workflows.len();
    match code {
        KeyCode::Down | KeyCode::Char('j') => {
            if n > 0 {
                let cur = ui.wf_state.selected().unwrap_or(0);
                ui.wf_state.select(Some((cur + 1).min(n - 1)));
            }
        }
        KeyCode::Up | KeyCode::Char('k') => {
            let cur = ui.wf_state.selected().unwrap_or(0);
            ui.wf_state.select(Some(cur.saturating_sub(1)));
        }
        KeyCode::Enter => {
            let sel = ui.wf_state.selected().unwrap_or(0);
            if let Some(w) = board.workflows.get(sel) {
                ui.detail = Some(Detail::Workflow(w.id.clone()));
            }
        }
        KeyCode::Char('y') => {
            let sel = ui.wf_state.selected().unwrap_or(0);
            if let Some(w) = board.workflows.get(sel) {
                if w.is_needs_human() {
                    if ui.store.approve(&w.id)? {
                        toast(ui, format!("approved {} — dispatching", w.name), false);
                        let _ = ui.wake.try_send(());
                    }
                } else {
                    toast(ui, "not parked at a gate".into(), true);
                }
            }
        }
        KeyCode::Char('x') => {
            let sel = ui.wf_state.selected().unwrap_or(0);
            if let Some(w) = board.workflows.get(sel) {
                let id = w.id.clone();
                let name = w.name.clone();
                ui.modal = Some(Modal::Confirm {
                    question: format!("cancel workflow '{name}' ({id})?"),
                    then_do: Box::new(Action::CancelWorkflow { id }),
                });
            }
        }
        KeyCode::Char('a') => {
            ui.modal = Some(Modal::ArmForm {
                field: 0,
                values: ArmValues {
                    max_iter: crate::TextEditor::from("1"),
                    ..Default::default()
                },
            });
        }
        _ => {}
    }
    Ok(())
}

// === fleet tab ==========================================================

fn fleet_keys(ui: &mut Ui, board: &Board, code: KeyCode) -> Result<()> {
    let n = board.agents.len();
    match code {
        KeyCode::Down | KeyCode::Char('j') => {
            if n > 0 {
                let cur = ui.agent_state.selected().unwrap_or(0);
                ui.agent_state.select(Some((cur + 1).min(n - 1)));
            }
        }
        KeyCode::Up | KeyCode::Char('k') => {
            let cur = ui.agent_state.selected().unwrap_or(0);
            ui.agent_state.select(Some(cur.saturating_sub(1)));
        }
        KeyCode::Enter => {
            let sel = ui.agent_state.selected().unwrap_or(0);
            if let Some(a) = board.agents.get(sel) {
                ui.detail = Some(Detail::Agent(a.id.clone()));
            }
        }
        _ => {}
    }
    Ok(())
}

// === panes tab ==========================================================

fn pane_keys(ui: &mut Ui, code: KeyCode) -> Result<()> {
    let panes = ui.panes_cached();
    let n = panes.len();
    match code {
        KeyCode::Down | KeyCode::Char('j') => {
            if n > 0 {
                let cur = ui.pane_state.selected().unwrap_or(0);
                ui.pane_state.select(Some((cur + 1).min(n - 1)));
            }
        }
        KeyCode::Up | KeyCode::Char('k') => {
            let cur = ui.pane_state.selected().unwrap_or(0);
            ui.pane_state.select(Some(cur.saturating_sub(1)));
        }
        KeyCode::Char('p') => {
            let agent = ui
                .board
                .blocking_read()
                .agents
                .get(ui.agent_state.selected().unwrap_or(0))
                .map(|a| a.id.clone())
                .unwrap_or_default();
            ui.modal = Some(Modal::PaneForm {
                field: 0,
                values: PaneValues {
                    agent: crate::TextEditor::from(agent.as_str()),
                    ..Default::default()
                },
            });
        }
        KeyCode::Char('x') => {
            if let Some(p) = panes.get(ui.pane_state.selected().unwrap_or(0)) {
                ui.modal = Some(Modal::Confirm {
                    question: format!("kill pane '{}' on {}?", p.target, p.agent),
                    then_do: Box::new(Action::KillPane {
                        agent: p.agent.clone(),
                        target: p.target.clone(),
                    }),
                });
            }
        }
        _ => {}
    }
    Ok(())
}

// === messages tab ======================================================

fn message_keys(ui: &mut Ui, code: KeyCode) -> Result<()> {
    let board = ui.board.blocking_read();
    let n = board.envelopes.len();
    drop(board);
    match code {
        KeyCode::Down | KeyCode::Char('j') => {
            if n > 0 {
                let cur = ui.msg_state.selected().unwrap_or(0);
                ui.msg_state.select(Some((cur + 1).min(n - 1)));
            }
        }
        KeyCode::Up | KeyCode::Char('k') => {
            let cur = ui.msg_state.selected().unwrap_or(0);
            ui.msg_state.select(Some(cur.saturating_sub(1)));
        }
        KeyCode::Char('s') => {
            let to = ui
                .board
                .blocking_read()
                .agents
                .get(ui.agent_state.selected().unwrap_or(0))
                .map(|a| a.id.clone())
                .unwrap_or_default();
            ui.modal = Some(Modal::SendForm {
                field: 0,
                values: SendValues {
                    to: crate::TextEditor::from(to.as_str()),
                    ..Default::default()
                },
            });
        }
        _ => {}
    }
    Ok(())
}

// === models tab ========================================================

fn model_keys(ui: &mut Ui, code: KeyCode) -> Result<()> {
    // Detection is a wire call — refresh on entering the tab (via 'd').
    let board = ui.board.blocking_read();
    let agents: Vec<(String, String)> = board
        .agents
        .iter()
        .map(|a| (a.id.clone(), a.name.clone()))
        .collect();
    drop(board);
    let n = agents.len();
    match code {
        KeyCode::Down | KeyCode::Char('j') => {
            if n > 0 {
                let cur = ui.model_state.selected().unwrap_or(0);
                ui.model_state.select(Some((cur + 1).min(n - 1)));
            }
        }
        KeyCode::Up | KeyCode::Char('k') => {
            let cur = ui.model_state.selected().unwrap_or(0);
            ui.model_state.select(Some(cur.saturating_sub(1)));
        }
        KeyCode::Char('d') => {
            // Detect CLIs on every host (wire exec) — cache them.
            if let Some((id, name)) = agents.get(ui.model_state.selected().unwrap_or(0)).cloned() {
                let cmd = models::ReqCmd(&ui.req);
                match models::detect(&cmd, &id) {
                    Ok(list) => {
                        ui.detected.insert(id.clone(), list.clone());
                        let kinds: Vec<&str> = list.iter().map(|d| d.kind.as_str()).collect();
                        toast(
                            ui,
                            format!("{name}: {} — {}", kinds.len(), kinds.join(", ")),
                            false,
                        );
                    }
                    Err(e) => toast(ui, format!("detect on {name}: {e}"), true),
                }
            }
        }
        KeyCode::Char('m') => {
            if let Some((id, name)) = agents.get(ui.model_state.selected().unwrap_or(0)).cloned() {
                let dets = ui.detected.get(&id).cloned().unwrap_or_default();
                let editable: Vec<&models::Detected> =
                    dets.iter().filter(|d| d.kind.editable()).collect();
                if editable.is_empty() {
                    toast(
                        ui,
                        format!("no editable CLI detected on {name} — press d first"),
                        true,
                    );
                    return Ok(());
                }
                let d = editable[0].clone();
                let cmd = models::ReqCmd(&ui.req);
                let status = models::inspect(&cmd, &id, &d);
                let current = status
                    .map(|s| s.model.unwrap_or_default())
                    .unwrap_or_default();
                ui.modal = Some(Modal::ModelForm {
                    agent: id.clone(),
                    kind: d.kind,
                    value: current,
                });
            }
        }
        KeyCode::Char('K') => {
            // uppercase K = key edit (avoid clashing with k = up)
            if let Some((id, name)) = agents.get(ui.model_state.selected().unwrap_or(0)).cloned() {
                let dets = ui.detected.get(&id).cloned().unwrap_or_default();
                let editable: Vec<&models::Detected> =
                    dets.iter().filter(|d| d.kind.editable()).collect();
                if editable.is_empty() {
                    toast(
                        ui,
                        format!("no editable CLI detected on {name} — press d first"),
                        true,
                    );
                    return Ok(());
                }
                let d = editable[0].clone();
                ui.modal = Some(Modal::KeyForm {
                    agent: id,
                    kind: d.kind,
                    provider: models::DEFAULT_KEY_PROVIDER.into(),
                    value: String::new(),
                });
            }
        }
        _ => {}
    }
    Ok(())
}

// === modal key handling =================================================

fn modal_key(
    ui: &mut Ui,
    _board: &Board,
    modal: Modal,
    code: KeyCode,
    key: &crossterm::event::KeyEvent,
) -> Result<()> {
    match modal {
        Modal::Info { .. } => {
            ui.modal = None;
            Ok(())
        }
        Modal::Confirm { question, then_do } => {
            if matches!(code, KeyCode::Char('y') | KeyCode::Enter) {
                ui.modal = None;
                do_action(ui, *then_do);
            } else {
                ui.modal = None;
                toast(ui, question, false); // no — a hint of what was declined
            }
            Ok(())
        }
        Modal::ArmForm { field, values } => {
            let mut v = values.clone();
            let mut f = field;
            form!(
                ui,
                code,
                key,
                f,
                6,
                v.gate,
                &mut v.name,
                &mut v.dst,
                &mut v.prompt,
                &mut v.verify,
                &mut v.max_iter,
                &mut v.wake_in,
            )?;
            ui.modal = Some(Modal::ArmForm {
                field: f,
                values: v.clone(),
            });
            if matches!(code, KeyCode::Enter) && ui.modal.is_some() {
                // Enter on the LAST field (or anywhere complete) submits.
                let complete = !v.name.is_empty() && !v.dst.is_empty() && !v.prompt.is_empty();
                if complete {
                    ui.modal = None;
                    let max_iter: u32 = v.max_iter.trim().parse().unwrap_or(1);
                    let wake_in: Option<u64> = v.wake_in.trim().parse().ok();
                    let wf = Workflow {
                        id: uuid::Uuid::new_v4().to_string(),
                        name: v.name.trim().into(),
                        sources: vec![],
                        join: drover_core::Join::All,
                        dst_agent: v.dst.trim().into(),
                        prompt: v.prompt.trim().into(),
                        verify: if v.verify.trim().is_empty() {
                            None
                        } else {
                            Some(drover_core::VerifyStep {
                                agent: v.dst.trim().into(),
                                command: v.verify.trim().into(),
                            })
                        },
                        max_iterations: max_iter.max(1),
                        require_gate: v.gate,
                        state: "armed".into(),
                        iterations: 0,
                        fired_task: None,
                        note: None,
                        created_at: drover_core::now_ms(),
                        state_changed_at: drover_core::now_ms(),
                        wake_at: wake_in.map(|s| drover_core::now_ms() + s * 1000),
                    };
                    match ui.store.insert(&wf) {
                        Ok(true) => {
                            toast(ui, format!("armed '{}'", wf.name), false);
                            let _ = ui.wake.try_send(());
                        }
                        Ok(false) => toast(ui, "a workflow with this id exists".into(), true),
                        Err(e) => toast(ui, format!("arm: {e}"), true),
                    }
                } else {
                    toast(ui, "name, dst and prompt are required".into(), true);
                }
            }
            Ok(())
        }
        Modal::SendForm { field, values } => {
            let mut v = values.clone();
            let mut f = field;
            form_nogate!(ui, code, key, f, 3, &mut v.to, &mut v.topic, &mut v.payload,)?;
            ui.modal = Some(Modal::SendForm {
                field: f,
                values: v.clone(),
            });
            if matches!(code, KeyCode::Enter) {
                if !v.to.is_empty() && !v.payload.trim().is_empty() {
                    ui.modal = None;
                    let from = ui.board.blocking_read().me.clone();
                    let topic = if v.topic.trim().is_empty() {
                        "msg".to_string()
                    } else {
                        v.topic.trim().to_string()
                    };
                    match ui
                        .store
                        .queue_envelope(v.to.trim(), &topic, v.payload.trim(), &from)
                    {
                        Ok(env) => {
                            toast(ui, format!("queued message → {}", env.to_agent), false);
                            let _ = ui.wake.try_send(());
                        }
                        Err(e) => toast(ui, format!("send: {e}"), true),
                    }
                } else {
                    toast(ui, "to and payload are required".into(), true);
                }
            }
            Ok(())
        }
        Modal::ModelForm { agent, kind, value } => {
            let mut v = value.clone();
            text_key(ui, code, key, &mut v)?;
            ui.modal = Some(Modal::ModelForm {
                agent: agent.clone(),
                kind,
                value: v.clone(),
            });
            if matches!(code, KeyCode::Enter) && !v.trim().is_empty() {
                ui.modal = None;
                let d = models::Detected {
                    kind,
                    home: String::new(),
                };
                let cmd = models::ReqCmd(&ui.req);
                // paths need the home dir — re-detect for it.
                let det = models::detect(&cmd, &agent)
                    .ok()
                    .and_then(|list| list.into_iter().find(|x| x.kind == kind))
                    .unwrap_or(d);
                match models::set_model(&cmd, &agent, &det, v.trim()) {
                    Ok(()) => toast(ui, format!("{kind:?} model → {}", v.trim()), false),
                    Err(e) => toast(ui, format!("set model: {e}"), true),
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
            let mut v = value.clone();
            text_key(ui, code, key, &mut v)?;
            ui.modal = Some(Modal::KeyForm {
                agent: agent.clone(),
                kind,
                provider: provider.clone(),
                value: v.clone(),
            });
            if matches!(code, KeyCode::Enter) && !v.trim().is_empty() {
                ui.modal = None;
                let det = models::detect(&cmd_of(ui), &agent)
                    .ok()
                    .and_then(|list| list.into_iter().find(|x| x.kind == kind))
                    .unwrap_or(models::Detected {
                        kind,
                        home: String::new(),
                    });
                match models::set_key(&cmd_of(ui), &agent, &det, v.trim(), &provider) {
                    Ok(()) => toast(
                        ui,
                        format!("{kind:?} key {} → {}", provider, models::mask_key(v.trim())),
                        false,
                    ),
                    Err(e) => toast(ui, format!("set key: {e}"), true),
                }
            }
            Ok(())
        }
        Modal::PaneForm { field, values } => {
            let mut v = values.clone();
            let mut f = field;
            form_nogate!(
                ui,
                code,
                key,
                f,
                3,
                &mut v.agent,
                &mut v.name,
                &mut v.command,
            )?;
            ui.modal = Some(Modal::PaneForm {
                field: f,
                values: v.clone(),
            });
            if matches!(code, KeyCode::Enter)
                && !v.agent.trim().is_empty()
                && !v.name.trim().is_empty()
            {
                ui.modal = None;
                let cmd = cmd_of(ui);
                use drover_core::models::Cmd;
                let res = cmd.run(
                    v.agent.trim(),
                    Wire::PaneStart {
                        name: v.name.trim().into(),
                        command: if v.command.trim().is_empty() {
                            None
                        } else {
                            Some(v.command.trim().into())
                        },
                        cwd: None,
                    },
                );
                match res {
                    Ok(_) => toast(
                        ui,
                        format!("pane '{}' started on {}", v.name.trim(), v.agent.trim()),
                        false,
                    ),
                    Err(e) => toast(ui, format!("pane start: {e}"), true),
                }
            }
            Ok(())
        }
    }
}

/// Run the confirmed action.
fn do_action(ui: &mut Ui, action: Action) {
    let cmd = models::ReqCmd(&ui.req);
    use drover_core::models::Cmd;
    match action {
        Action::KillPane { agent, target } => {
            match cmd.run(
                &agent,
                Wire::PaneKill {
                    target: target.clone(),
                },
            ) {
                Ok(_) => toast(ui, format!("killed pane {target}"), false),
                Err(e) => toast(ui, format!("kill pane: {e}"), true),
            }
        }
        Action::CancelWorkflow { id } => match ui.store.cancel(&id) {
            Ok(true) => {
                toast(ui, format!("cancelled {id}"), false);
                let _ = ui.wake.try_send(());
            }
            Ok(false) => toast(ui, "already ended".into(), false),
            Err(e) => toast(ui, format!("cancel: {e}"), true),
        },
    }
}

/// A shared channel handle for wire commands.
fn cmd_of(ui: &Ui) -> models::ReqCmd<'_> {
    models::ReqCmd(&ui.req)
}

/// One text field's keys (chars/backspace/arrows/enter).
fn text_key(
    ui: &mut Ui,
    code: KeyCode,
    key: &crossterm::event::KeyEvent,
    buf: &mut String,
) -> Result<()> {
    match code {
        KeyCode::Char(c) => {
            if !key
                .modifiers
                .contains(crossterm::event::KeyModifiers::CONTROL)
            {
                buf.push(c);
            }
        }
        KeyCode::Backspace => {
            buf.pop();
        }
        _ => {}
    }
    let _ = ui;
    Ok(())
}

/// Form keys: TextEditor fields + an optional bool toggle row (the gate).
/// `n_fields` counts TEXT fields; when `gate` is Some the toggle is row
/// `n_fields` (space toggles it there, elsewhere space types).
/// Editing keys (arrows, kill/yank, delete) go to the focused TextEditor;
/// Tab/Up/Down move between fields; Esc/Enter pass through to the form.
#[allow(clippy::too_many_arguments)]
fn form_key(
    ui: &mut Ui,
    code: KeyCode,
    key: &crossterm::event::KeyEvent,
    field: &mut usize,
    n_fields: usize,
    fields: &mut [&mut crate::TextEditor],
    gate: Option<&mut bool>,
) -> Result<()> {
    let rows = n_fields + usize::from(gate.is_some());
    let mut gate = gate;
    match code {
        KeyCode::Down | KeyCode::Tab => {
            *field = (*field + 1) % rows.max(1);
        }
        KeyCode::Up | KeyCode::BackTab => {
            *field = field.saturating_sub(1);
        }
        KeyCode::Char(' ') if gate.is_some() && *field == n_fields => {
            if let Some(g) = gate.as_mut() {
                **g = !**g;
            }
        }
        KeyCode::Esc | KeyCode::Enter => {
            // handled by the caller (submit/cancel) — fields stay as typed
        }
        _ => {
            // Everything else is an editing key for the focused field.
            if let Some(b) = fields.get_mut(*field) {
                b.handle_key(key);
            } else if gate.is_some() && *field == n_fields {
                if let Some(g) = gate.as_mut() {
                    **g = !**g;
                }
            }
        }
    }
    let _ = ui;
    Ok(())
}

/// Owned-form wrapper: builds the mutable slice for [`form_key`].
macro_rules! form {
    ($ui:expr, $code:expr, $key:expr, $field:expr, $n:expr, $gate:expr, $($v:expr),+ $(,)?) => {{
        #[allow(unused_mut)]
        let mut fields: [&mut crate::TextEditor; $n] = [$($v),+];
        let gate: Option<&mut bool> = Some(&mut $gate);
        form_key($ui, $code, $key, &mut $field, $n, &mut fields, gate)
    }};
}
macro_rules! form_nogate {
    ($ui:expr, $code:expr, $key:expr, $field:expr, $n:expr, $($v:expr),+ $(,)?) => {{
        #[allow(unused_mut)]
        let mut fields: [&mut crate::TextEditor; $n] = [$($v),+];
        form_key($ui, $code, $key, &mut $field, $n, &mut fields, None)
    }};
}
use form;
use form_nogate;

// === toasts =============================================================

fn toast(ui: &mut Ui, text: String, err: bool) {
    tracing::info!("drover console: {text}");
    ui.toasts.push(Toast {
        text,
        added: std::time::Instant::now(),
        err,
    });
    ui.toasts.truncate(4);
}

// === panes cache (refreshed by the engine publish) ======================

/// One row of the panes tab.
#[derive(Debug, Clone)]
struct PaneRow {
    agent: String,
    target: String,
    command: String,
    dead: bool,
}

impl Ui {
    fn panes_cached(&self) -> Vec<PaneRow> {
        Vec::new() // v0.3: populated by pane listing via UiRequest (next)
    }
}

// === rendering ==========================================================

fn render(f: &mut ratatui::Frame, board: &Board, ui: &mut Ui) {
    let [header, tabs, body, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(4),
        Constraint::Length(1),
    ])
    .areas(f.area());

    // Header.
    {
        let link = if board.connected {
            Span::styled("● linked", Style::new().fg(PAL.green))
        } else {
            Span::styled("○ offline — reconnecting", Style::new().fg(PAL.red))
        };
        f.render_widget(
            Line::from(vec![
                Span::styled("drover", Style::new().bold().fg(PAL.accent)),
                Span::raw("  "),
                Span::styled(board.title(), Style::new().fg(PAL.subtext)),
                Span::raw("  "),
                link,
            ]),
            header,
        );
    }

    // Tab bar.
    {
        let mut spans = Vec::new();
        for (i, t) in Tab::ALL.iter().enumerate() {
            let label = format!(" {}:{} ", i + 1, t.title());
            if *t == ui.tab {
                spans.push(Span::styled(
                    label,
                    Style::new().bg(PAL.accent).fg(Color::Black).bold(),
                ));
            } else {
                spans.push(Span::styled(label, Style::new().fg(PAL.subtext)));
            }
            spans.push(Span::raw("│"));
        }
        spans.pop();
        f.render_widget(Line::from(spans), tabs);
    }

    // Body.
    let body_rect = body;
    match ui.tab {
        Tab::Workflows => render_workflows(f, board, ui, body_rect),
        Tab::Fleet => render_fleet(f, board, ui, body_rect),
        Tab::Panes => render_panes(f, ui, body_rect),
        Tab::Messages => render_messages(f, board, ui, body_rect),
        Tab::Models => render_models(f, board, ui, body_rect),
    }

    // Toasts (bottom of body, newest last).
    {
        let n_toasts = ui.toasts.len().min(3);
        if n_toasts > 0 {
            let rows: Vec<Line> = ui
                .toasts
                .iter()
                .rev()
                .take(n_toasts)
                .map(|t| {
                    let style = Style::new().fg(if t.err { PAL.peach } else { PAL.subtext });
                    Line::from(Span::styled(t.text.clone(), style))
                })
                .collect();
            let h = n_toasts as u16;
            let area = Rect {
                x: body_rect.x + 1,
                y: body_rect.y + body_rect.height.saturating_sub(h),
                width: body_rect.width.saturating_sub(2),
                height: h,
            };
            f.render_widget(Paragraph::new(rows).wrap(Wrap { trim: true }), area);
        }
    }

    // Footer.
    {
        let mut spans = vec![
            Span::styled("tab", Style::new().fg(PAL.subtext)),
            Span::raw(" tabs  "),
        ];
        spans.push(Span::styled("a", Style::new().fg(PAL.accent)));
        spans.push(Span::raw(" arm  "));
        spans.push(Span::styled("s", Style::new().fg(PAL.accent)));
        spans.push(Span::raw(" send  "));
        spans.push(Span::styled("y", Style::new().fg(PAL.green)));
        spans.push(Span::raw(" approve  "));
        spans.push(Span::styled("x", Style::new().fg(PAL.red)));
        spans.push(Span::raw(" cancel  "));
        spans.push(Span::styled("q", Style::new().fg(PAL.peach)));
        spans.push(Span::raw(" quit  "));
        let tab_hint = match ui.tab {
            Tab::Models => "  d detect · m model · K key",
            Tab::Panes => "  p pane · x kill",
            _ => "",
        };
        spans.push(Span::styled(tab_hint, Style::new().fg(PAL.subtext)));
        f.render_widget(Line::from(spans), footer);
    }

    // Modal overlay (over everything).
    if let Some(modal) = &ui.modal {
        render_modal(f, body_rect, modal, ui);
    }
    // Detail overlay.
    if let Some(detail) = &ui.detail {
        render_detail(f, board, body_rect, detail);
    }
}

fn render_workflows(f: &mut ratatui::Frame, board: &Board, ui: &mut Ui, area: Rect) {
    let rows: Vec<Row> = board
        .workflows
        .iter()
        .map(|w| {
            let (label, style) = state_style(&w.state);
            let age = drover_core::engine::fmt_age(board_age_ms(board, w));
            Row::new(vec![
                Span::styled(w.name.clone(), Style::new().bold().fg(PAL.text)),
                Span::styled(label, style),
                Span::raw(format!(
                    "{} {} · {}",
                    w.join.as_str(),
                    w.sources.len(),
                    w.dst_agent
                )),
                Span::raw(format!("{}/{}", w.iterations, w.max_iterations)),
                Span::raw(w.fired_task.clone().unwrap_or_else(|| "-".into())),
                Span::styled(
                    w.note
                        .clone()
                        .map(|n| drover_core::workflow::truncate(&n, 38))
                        .unwrap_or_default(),
                    Style::new().fg(PAL.subtext),
                ),
                Span::styled(age, Style::new().fg(PAL.subtext)),
            ])
        })
        .collect();
    let table = Table::new(
        rows,
        [
            Constraint::Percentage(14),
            Constraint::Percentage(11),
            Constraint::Percentage(20),
            Constraint::Percentage(7),
            Constraint::Percentage(11),
            Constraint::Percentage(29),
            Constraint::Percentage(8),
        ],
    )
    .header(Row::new(vec![
        Span::styled("workflow", Style::new().bold()),
        Span::styled("state", Style::new().bold()),
        Span::styled("join → dst", Style::new().bold()),
        Span::styled("iter", Style::new().bold()),
        Span::styled("task", Style::new().bold()),
        Span::styled("note", Style::new().bold()),
        Span::styled("age", Style::new().bold()),
    ]))
    .block(simple_block(" workflows — a arm · y approve · x cancel "))
    .row_highlight_style(Style::new().bg(PAL.subtext).add_modifier(Modifier::BOLD));
    f.render_stateful_widget(table, area, &mut ui.wf_state);
}

fn render_fleet(f: &mut ratatui::Frame, board: &Board, ui: &mut Ui, area: Rect) {
    let items: Vec<ListItem> = board
        .agents
        .iter()
        .map(|a| {
            let me = if a.id == board.me { "◆ " } else { "  " };
            let caps = format!(
                "{}{}",
                if a.autonomous { "A" } else { "-" },
                if a.accepts_commands { "x" } else { "r" },
            );
            let version = if a.version.is_empty() {
                "?"
            } else {
                &a.version
            };
            ListItem::new(Line::from(vec![
                Span::raw(me),
                Span::styled(a.name.clone(), Style::new().bold().fg(PAL.text)),
                Span::styled(format!("  {caps} v{version}"), Style::new().fg(PAL.subtext)),
            ]))
        })
        .collect();
    let list = List::new(items)
        .block(simple_block(" fleet — ⏎ card "))
        .highlight_style(Style::new().bg(PAL.subtext).add_modifier(Modifier::BOLD));
    f.render_stateful_widget(list, area, &mut ui.agent_state);
}

fn render_panes(f: &mut ratatui::Frame, ui: &mut Ui, area: Rect) {
    let rows = ui.panes_cached();
    let items: Vec<ListItem> = if rows.is_empty() {
        vec![ListItem::new(Line::from(Span::styled(
            "no panes — p starts one (agent, name, optional command)",
            Style::new().fg(PAL.subtext),
        )))]
    } else {
        rows.iter()
            .map(|p| {
                ListItem::new(Line::from(vec![
                    Span::styled(p.target.clone(), Style::new().fg(PAL.text)),
                    Span::raw("  "),
                    Span::styled(p.command.clone(), Style::new().fg(PAL.subtext)),
                    if p.dead {
                        Span::styled("  dead", Style::new().fg(PAL.peach))
                    } else {
                        Span::raw("")
                    },
                ]))
            })
            .collect()
    };
    let list = List::new(items)
        .block(simple_block(" panes — p start · x kill "))
        .highlight_style(Style::new().bg(PAL.subtext));
    f.render_stateful_widget(list, area, &mut ui.pane_state);
}

fn render_messages(f: &mut ratatui::Frame, board: &Board, ui: &mut Ui, area: Rect) {
    let rows: Vec<Row> = board
        .envelopes
        .iter()
        .map(|e| {
            let state = match e.state.as_str() {
                "queued" => ("queued".into(), Style::new().fg(PAL.subtext)),
                "delivered" => ("delivered".into(), Style::new().fg(PAL.yellow)),
                "replied" => ("replied".into(), Style::new().fg(PAL.green)),
                _ => (e.state.clone(), Style::new().fg(PAL.peach)),
            };
            let reply = e
                .reply
                .clone()
                .map(|r| drover_core::workflow::truncate(r.trim(), 40))
                .unwrap_or_default();
            Row::new(vec![
                Span::styled(e.topic.clone(), Style::new().fg(PAL.accent)),
                Span::raw(format!("→ {}", e.to_agent)),
                Span::styled(state.0, state.1),
                Span::styled(reply, Style::new().fg(PAL.subtext)),
            ])
        })
        .collect();
    let table = Table::new(
        rows,
        [
            Constraint::Percentage(12),
            Constraint::Percentage(28),
            Constraint::Percentage(14),
            Constraint::Percentage(46),
        ],
    )
    .header(Row::new(vec![
        Span::styled("topic", Style::new().bold()),
        Span::styled("→", Style::new().bold()),
        Span::styled("state", Style::new().bold()),
        Span::styled("reply", Style::new().bold()),
    ]))
    .block(simple_block(" messages — s send "))
    .row_highlight_style(Style::new().bg(PAL.subtext));
    f.render_stateful_widget(table, area, &mut ui.msg_state);
}

fn render_models(f: &mut ratatui::Frame, board: &Board, ui: &mut Ui, area: Rect) {
    let items: Vec<ListItem> = board
        .agents
        .iter()
        .map(|a| {
            let dets = ui.detected.get(&a.id);
            let kinds: Vec<String> = dets
                .map(|d| d.iter().map(|x| x.kind.as_str().to_string()).collect())
                .unwrap_or_default();
            let detected = if kinds.is_empty() {
                Span::styled("  (press d to detect)", Style::new().fg(PAL.subtext))
            } else {
                Span::styled(
                    format!("  {}", kinds.join(", ")),
                    Style::new().fg(PAL.accent),
                )
            };
            ListItem::new(Line::from(vec![
                Span::styled(a.name.clone(), Style::new().bold().fg(PAL.text)),
                detected,
            ]))
        })
        .collect();
    let list = List::new(items)
        .block(simple_block(" models — d detect · m model · K key "))
        .highlight_style(Style::new().bg(PAL.subtext).add_modifier(Modifier::BOLD));
    f.render_stateful_widget(list, area, &mut ui.model_state);
}

// === modal rendering ====================================================

fn render_modal(f: &mut ratatui::Frame, area: Rect, modal: &Modal, ui: &Ui) {
    let popup = centered(area, 60, 60);
    f.render_widget(Clear, popup);
    let (title, lines): (&str, Vec<Line>) = match modal {
        Modal::Info { title, body } => (title, body.lines().map(Line::from).collect()),
        Modal::Confirm { question, .. } => (
            "confirm",
            vec![
                Line::from(question.as_str()),
                Line::from(""),
                Line::from("y yes · any other key no"),
            ],
        ),
        Modal::ArmForm { field, values } => {
            let mut lines = vec![
                form_line("name", &values.name, *field == 0),
                form_line("dst", &values.dst, *field == 1),
                form_line("prompt", &values.prompt, *field == 2),
                form_line("verify cmd", &values.verify, *field == 3),
                form_line("max iter", &values.max_iter, *field == 4),
                form_line("wake in s", &values.wake_in, *field == 5),
                Line::from(format!("gate: {}  (space toggles)", values.gate)),
                Line::from(""),
                Line::from("tab/↓ next field · enter submits"),
            ];
            if *field >= 6 {
                if let Some(l) = lines.get_mut(6) {
                    *l = Line::from(Span::styled(
                        format!("gate: {}  (space toggles)", values.gate),
                        Style::new().fg(PAL.accent),
                    ));
                }
            }
            ("arm workflow", lines)
        }
        Modal::SendForm { field, values } => (
            "send message",
            vec![
                form_line("to agent", &values.to, *field == 0),
                form_line("topic", &values.topic, *field == 1),
                form_line("payload", &values.payload, *field == 2),
                Line::from(""),
                Line::from("tab/↓ next · enter sends"),
            ],
        ),
        Modal::ModelForm { kind, value, .. } => (
            "set model",
            vec![
                Line::from(format!("agent model for {:?} — enter to write:", kind)),
                Line::from(""),
                Line::from(Span::styled(value.clone(), Style::new().fg(PAL.accent))),
                Line::from(""),
                Line::from("enter writes · esc cancels"),
            ],
        ),
        Modal::KeyForm {
            kind,
            provider,
            value,
            ..
        } => (
            "set api key",
            vec![
                Line::from(format!(
                    "{:?} · provider {} — enter to write:",
                    kind, provider
                )),
                Line::from(""),
                Line::from(Span::styled(
                    if value.is_empty() {
                        "(paste the key)".into()
                    } else {
                        models::mask_key(value)
                    },
                    Style::new().fg(PAL.accent),
                )),
                Line::from(""),
                Line::from("enter writes · esc cancels"),
            ],
        ),
        Modal::PaneForm { field, values } => (
            "start pane",
            vec![
                form_line("on agent", &values.agent, *field == 0),
                form_line("name", &values.name, *field == 1),
                form_line("command", &values.command, *field == 2),
                Line::from(""),
                Line::from("tab/↓ next · enter starts"),
            ],
        ),
    };
    let p = Paragraph::new(lines).wrap(Wrap { trim: false }).block(
        Block::new()
            .borders(Borders::ALL)
            .border_style(Style::new().fg(PAL.accent))
            .title(title),
    );
    f.render_widget(p, popup);
    let _ = ui;
}

fn form_line(label: &str, value: &crate::TextEditor, focused: bool) -> Line<'static> {
    let style = if focused {
        Style::new().fg(PAL.accent).add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(PAL.subtext)
    };
    // Field width in the popup: label 12 + cursor + padding; keep ~52 wide.
    let (vis, cursor_off) = value.viewport(40);
    let vis_len = vis.chars().count() as u16;
    let mut spans = vec![
        Span::styled(format!("{label:<12}"), style),
        Span::styled(vis, Style::new().fg(PAL.text)),
    ];
    if focused {
        // Align the caret to the cursor offset (spaces before it) —
        // herdr-style block caret at the edit position.
        let pad = cursor_off.saturating_sub(vis_len) as usize;
        if pad > 0 {
            spans.push(Span::raw(" ".repeat(pad)));
        }
        spans.push(Span::styled("▏", Style::new().fg(PAL.accent)));
        let _ = cursor_off;
    }
    Line::from(spans)
}

/// Herdr's popup geometry: centered, at least 6×4.
fn centered(area: Rect, percent_w: u16, percent_h: u16) -> Rect {
    let w = (area.width as u32 * percent_w as u32 / 100).max(6) as u16;
    let h = (area.height as u32 * percent_h as u32 / 100).max(4) as u16;
    Rect {
        x: area.x + (area.width.saturating_sub(w)) / 2,
        y: area.y + (area.height.saturating_sub(h)) / 2,
        width: w.min(area.width),
        height: h.min(area.height),
    }
}

// === detail overlay =====================================================

fn render_detail(f: &mut ratatui::Frame, board: &Board, area: Rect, detail: &Detail) {
    let text: ratatui::text::Text = match detail {
        Detail::Workflow(id) => match board.workflows.iter().find(|w| &w.id == id) {
            Some(w) => wf_detail(w, board),
            None => ratatui::text::Text::raw(format!("workflow {id} is gone")),
        },
        Detail::Agent(id) => match board.agents.iter().find(|a| &a.id == id) {
            Some(a) => agent_detail(a, board),
            None => ratatui::text::Text::raw(format!("agent {id} left the room")),
        },
    };
    let title = match detail {
        Detail::Workflow(id) => format!(" workflow {} — esc ", id),
        Detail::Agent(_) => " agent — esc ".to_string(),
    };
    f.render_widget(Clear, area);
    let p = Paragraph::new(text)
        .wrap(Wrap { trim: false })
        .block(Block::new().borders(Borders::ALL).title(title));
    f.render_widget(p, area);
}

fn wf_detail(w: &Workflow, board: &Board) -> ratatui::text::Text<'static> {
    let (state_label, state_style) = state_style(&w.state);
    let mut lines = vec![
        Line::from(vec![
            Span::styled(w.name.clone(), Style::new().bold().fg(PAL.accent)),
            Span::raw(format!("  —  {}", w.id)),
        ]),
        Line::from(vec![
            Span::styled("state   ", Style::new().bold()),
            Span::styled(state_label, state_style),
            Span::styled(format!("  ({})", w.state), Style::new().fg(PAL.subtext)),
        ]),
        Line::from(format!(
            "join    {} over {} source(s)  →  dst {}",
            w.join.as_str(),
            w.sources.len(),
            w.dst_agent
        )),
    ];
    for (i, s) in w.sources.iter().enumerate() {
        lines.push(Line::from(format!("  {}. {}#{}", i + 1, s.agent, s.task)));
    }
    lines.push(Line::from(vec![
        Span::styled("prompt  ", Style::new().bold()),
        Span::raw(w.prompt.clone()),
    ]));
    if let Some(v) = &w.verify {
        lines.push(Line::from(vec![
            Span::styled("verify  ", Style::new().bold()),
            Span::styled(v.agent.clone(), Style::new().fg(PAL.accent)),
            Span::raw(format!(" $ {}", v.command)),
        ]));
    }
    lines.push(Line::from(vec![
        Span::styled("iter    ", Style::new().bold()),
        Span::raw(format!("{}/{}", w.iterations, w.max_iterations)),
        Span::raw(
            w.fired_task
                .as_ref()
                .map(|t| format!("  task {t}"))
                .unwrap_or_default(),
        ),
    ]));
    if w.require_gate {
        lines.push(Line::from(vec![
            Span::styled("gate    ", Style::new().bold()),
            Span::styled("human approval required", Style::new().fg(PAL.red)),
        ]));
    }
    if let Some(note) = &w.note {
        lines.push(Line::from(Span::styled("note", Style::new().bold())));
        lines.push(Line::from(note.clone()).fg(PAL.subtext));
    }
    lines.push(Line::from(vec![
        Span::styled("age     ", Style::new().bold()),
        Span::raw(format!(
            "created {} ago · last transition {} ago",
            drover_core::engine::fmt_age(board.updated_at.saturating_sub(w.created_at)),
            drover_core::engine::fmt_age(board.updated_at.saturating_sub(w.state_changed_at)),
        )),
    ]));
    lines.into()
}

fn agent_detail(a: &drover_core::AgentInfo, board: &Board) -> ratatui::text::Text<'static> {
    let me = if a.id == board.me {
        "  (this drover)"
    } else {
        ""
    };
    let mut lines = vec![
        Line::from(vec![
            Span::styled(a.name.clone(), Style::new().bold().fg(PAL.accent)),
            Span::raw(me.to_string()),
        ]),
        Line::from(format!("id      {}", a.id)),
        Line::from(format!("mode    {:?}   version {}", a.mode, a.version)),
        Line::from(format!("host    {} · {} / {}", a.hostname, a.os, a.arch)),
        Line::from(format!(
            "os      {} {} ({})",
            a.platform.distro.as_deref().unwrap_or("?"),
            a.platform.kernel.as_deref().unwrap_or("?"),
            a.platform.family
        )),
    ];
    if let Some(shell) = &a.platform.shell {
        lines.push(Line::from(format!("shell   {shell}")));
    }
    if !a.tags.is_empty() {
        lines.push(Line::from(format!("tags    {}", a.tags.join(", "))));
    }
    lines.push(Line::from(format!(
        "caps    autonomous: {} · accepts commands: {}",
        a.autonomous, a.accepts_commands
    )));
    if let Some(n) = a.connections {
        lines.push(Line::from(format!(
            "conns   {n} socket(s) on this agent-id"
        )));
    }
    lines.push(Line::from(format!(
        "up      {} (session {})",
        drover_core::engine::fmt_age(board.updated_at.saturating_sub(a.connected_at)),
        a.session_id
            .as_ref()
            .map(|s| s.chars().take(8).collect::<String>())
            .unwrap_or_else(|| "-".into()),
    )));
    lines.into()
}

// === shared small helpers ===============================================

fn simple_block(title: &str) -> Block<'_> {
    Block::new()
        .borders(Borders::ALL)
        .border_style(Style::new().fg(PAL.border))
        .title(title)
}

/// The one loud color: `NEEDS YOU`. Everything else stays quiet.
fn state_style(state: &str) -> (String, Style) {
    match WfState::parse(state) {
        Some(WfState::NeedsHuman { .. }) => (
            "NEEDS YOU".into(),
            Style::new().fg(PAL.red).add_modifier(Modifier::BOLD),
        ),
        Some(WfState::Armed) => ("armed".into(), Style::new().fg(PAL.yellow)),
        Some(WfState::Approved) => ("approved".into(), Style::new().fg(PAL.accent)),
        Some(WfState::Fired) => ("running".into(), Style::new().fg(PAL.yellow)),
        Some(WfState::Verifying) => ("verifying".into(), Style::new().fg(PAL.accent)),
        Some(WfState::Ended { ending }) => {
            let happy = ending.is_success();
            (
                format!("ended:{}", ending.as_str()),
                Style::new().fg(if happy { PAL.green } else { PAL.subtext }),
            )
        }
        None => ("???".into(), Style::new().fg(PAL.subtext)),
    }
}

fn board_age_ms(board: &Board, w: &Workflow) -> u64 {
    match w.state_of() {
        Some(s) if !s.is_ended() => board.updated_at.saturating_sub(w.state_changed_at),
        _ => 0,
    }
}
