//! The console: one board, every host, every workflow — and who holds the
//! next step. `NEEDS YOU` is the only loud color on the screen (Compozy's
//! rule, and it's the right one): you should never have to *scan* for what
//! needs you.
//!
//! The loop runs on a dedicated OS thread (terminal I/O + `blocking_read`
//! snapshots); the tokio engine owns the async side, and the two meet only
//! in the shared [`Board`] and the store.
//!
//! Layout:
//! ```text
//! ┌ header: room · link · counts ────────────────────────────────┐
//! │ fleet (list)  │  workflows (table)  ← Tab cycles focus      │
//! │ journal (tails of peer events)  ← j/k scrolls when focused    │
//! └ footer: keys ────────────────────────────────────────────────┘
//! ```
//! ⏎ opens a full detail screen (workflow contract / agent card);
//! Esc goes back, `q` quits.

use anyhow::Result;
use crossterm::event::{Event, KeyCode, KeyEventKind};
use drover_core::workflow::WfState;
use drover_core::{Board, SharedBoard, Store, Workflow};
use ratatui::{
    layout::{Constraint, Layout},
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Row, Table, TableState, Wrap},
};
use std::sync::Arc;
use tokio::sync::mpsc;

/// Entry point (called from the async main): spawn the console thread.
pub fn run(board: SharedBoard, store: Arc<Store>, wake: mpsc::Sender<()>) -> Result<()> {
    std::thread::Builder::new()
        .name("drover-console".into())
        .spawn(move || {
            let mut terminal = ratatui::init();
            let result = app(&mut terminal, board, store, wake);
            ratatui::restore();
            result
        })
        .expect("spawn console thread")
        .join()
        .expect("console thread panicked")
}

/// Which pane owns j/k. Tab cycles.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Focus {
    Workflows,
    Agents,
    Journal,
}

impl Focus {
    fn next(self) -> Self {
        match self {
            Focus::Workflows => Focus::Agents,
            Focus::Agents => Focus::Journal,
            Focus::Journal => Focus::Workflows,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Focus::Workflows => "workflows",
            Focus::Agents => "fleet",
            Focus::Journal => "journal",
        }
    }
}

/// Full-screen detail view (⏎ on a selection, Esc back).
#[derive(Debug, Clone)]
enum Detail {
    Workflow(String),
    Agent(String),
}

struct Ui {
    board: SharedBoard,
    store: Arc<Store>,
    wake: mpsc::Sender<()>,
    wf_state: TableState,
    agent_state: ListState,
    focus: Focus,
    /// Journal lines scrolled past (older lines show as offset grows).
    journal_offset: usize,
    detail: Option<Detail>,
}

fn app(
    terminal: &mut ratatui::DefaultTerminal,
    board: SharedBoard,
    store: Arc<Store>,
    wake: mpsc::Sender<()>,
) -> Result<()> {
    let mut ui = Ui {
        board,
        store,
        wake,
        wf_state: TableState::default(),
        agent_state: ListState::default(),
        focus: Focus::Workflows,
        journal_offset: 0,
        detail: None,
    };
    ui.wf_state.select(Some(0));
    loop {
        let snapshot: Board = ui.board.blocking_read().clone();
        let n_wf = snapshot.workflows.len();
        let n_agents = snapshot.agents.len();
        terminal.draw(|f| render(f, &snapshot, &mut ui))?;

        // Poll keys (timeout so the board re-renders while waiting).
        let deadline = std::time::Duration::from_millis(400);
        if !crossterm::event::poll(deadline)? {
            continue;
        }
        let ev = crossterm::event::read()?;
        let Event::Key(key) = ev else { continue };
        if key.kind != KeyEventKind::Press {
            continue;
        }
        match key.code {
            // Esc: back from a detail screen (never quits — `q` does).
            KeyCode::Esc => ui.detail = None,
            KeyCode::Char('q') => return Ok(()),
            KeyCode::Tab | KeyCode::BackTab => {
                ui.cycle_focus(n_wf);
            }
            KeyCode::Down | KeyCode::Char('j') => ui.move_down(n_wf, n_agents),
            KeyCode::Up | KeyCode::Char('k') => ui.move_up(n_wf, n_agents),
            KeyCode::Enter => ui.open_detail(),
            KeyCode::Char('y') => ui.approve_selected()?,
            KeyCode::Char('x') => ui.cancel_selected()?,
            KeyCode::Char('r') => {
                let _ = ui.wake.try_send(());
            }
            _ => {}
        }
    }
}

impl Ui {
    fn selected_wf(&self) -> Option<Workflow> {
        let board = self.board.blocking_read();
        let idx = self.wf_state.selected()?;
        board.workflows.get(idx).cloned()
    }

    fn approve_selected(&self) -> Result<()> {
        let Some(wf) = self.selected_wf() else {
            return Ok(());
        };
        if wf.is_needs_human() && self.store.approve(&wf.id)? {
            tracing::info!("approved {}", wf.id);
            let _ = self.wake.try_send(());
        }
        Ok(())
    }

    fn cancel_selected(&mut self) -> Result<()> {
        let Some(wf) = self.selected_wf() else {
            return Ok(());
        };
        let _ = self.store.cancel(&wf.id)?;
        let _ = self.wake.try_send(());
        Ok(())
    }

    fn cycle_focus(&mut self, n_wf: usize) {
        self.focus = self.focus.next();
        match self.focus {
            Focus::Workflows => self.wf_state.select(if n_wf == 0 { None } else { Some(0) }),
            Focus::Agents => self.agent_state.select(Some(0)),
            Focus::Journal => {}
        }
    }

    fn move_down(&mut self, n_wf: usize, n_agents: usize) {
        match self.focus {
            Focus::Workflows => {
                if n_wf > 0 {
                    let cur = self.wf_state.selected().unwrap_or(0);
                    self.wf_state.select(Some((cur + 1).min(n_wf - 1)));
                }
            }
            Focus::Agents => {
                if n_agents > 0 {
                    let cur = self.agent_state.selected().unwrap_or(0);
                    self.agent_state.select(Some((cur + 1).min(n_agents - 1)));
                }
            }
            // Journal is newest-first: `offset` walks DOWN into older lines.
            Focus::Journal => self.journal_offset += 1,
        }
    }

    fn move_up(&mut self, _n_wf: usize, _n_agents: usize) {
        match self.focus {
            Focus::Workflows => {
                let cur = self.wf_state.selected().unwrap_or(0);
                self.wf_state.select(Some(cur.saturating_sub(1)));
            }
            Focus::Agents => {
                let cur = self.agent_state.selected().unwrap_or(0);
                self.agent_state.select(Some(cur.saturating_sub(1)));
            }
            Focus::Journal => self.journal_offset = self.journal_offset.saturating_sub(1),
        }
    }

    /// ⏎: open the detail screen for whatever the focused pane selects.
    fn open_detail(&mut self) {
        self.detail = match self.focus {
            Focus::Workflows => self.selected_wf().map(|w| Detail::Workflow(w.id)),
            Focus::Agents => {
                let board = self.board.blocking_read();
                board
                    .agents
                    .get(self.agent_state.selected().unwrap_or(0))
                    .map(|a| Detail::Agent(a.id.clone()))
            }
            Focus::Journal => None,
        };
    }
}

fn render(f: &mut ratatui::Frame, board: &Board, ui: &mut Ui) {
    let [header, main, journal, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(6),
        Constraint::Length(8),
        Constraint::Length(1),
    ])
    .areas(f.area());

    // Header: room · link state · counts.
    {
        let link = if board.connected {
            Span::styled("● linked", Style::new().fg(Color::Green))
        } else {
            Span::styled("○ offline — reconnecting…", Style::new().fg(Color::Red))
        };
        let title = Line::from(vec![
            Span::styled("drover", Style::new().bold().fg(Color::Cyan)),
            Span::raw(format!("  {} ", board.title())),
            link,
            Span::raw(format!(
                "  agents {}  workflows {}  messages {}",
                board.agents.len(),
                board.workflows.len(),
                board.envelopes.len()
            )),
        ]);
        f.render_widget(title, header);
    }

    // A detail screen replaces the main panes (header/footer stay).
    if let Some(detail) = ui.detail.clone() {
        render_detail(f, board, main, &detail);
        render_footer(f, footer, ui.focus, true);
        return;
    }

    let [agents_area, wf_area] =
        Layout::horizontal([Constraint::Percentage(32), Constraint::Percentage(68)]).areas(main);

    let agents: Vec<ListItem> = board
        .agents
        .iter()
        .map(|a| {
            let marker = if a.id == board.me { "◆" } else { " " };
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
                Span::raw(format!("{marker} ")),
                Span::styled(a.name.clone(), Style::new().bold()),
                Span::raw(format!("  {caps} v{version}")),
            ]))
        })
        .collect();
    let agents_list = List::new(agents)
        .block(focused_block(" fleet ", ui.focus == Focus::Agents))
        .highlight_style(
            Style::new()
                .bg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        );
    f.render_stateful_widget(agents_list, agents_area, &mut ui.agent_state);

    // Workflows table.
    let rows: Vec<Row> = board
        .workflows
        .iter()
        .map(|w| {
            let (label, style) = state_style(&w.state);
            let age = drover_core::engine::fmt_age(board_age_ms(board, w));
            Row::new(vec![
                Span::styled(w.name.clone(), Style::new().bold()),
                Span::styled(label, style),
                Span::raw(format!(
                    "{} {} · {}",
                    w.join.as_str(),
                    w.sources.len(),
                    w.dst_agent
                )),
                Span::raw(format!("{}/{}", w.iterations, w.max_iterations)),
                Span::raw(w.fired_task.clone().unwrap_or_else(|| "-".into())),
                Span::raw(
                    w.note
                        .clone()
                        .map(|n| drover_core::workflow::truncate(&n, 38))
                        .unwrap_or_default(),
                ),
                Span::raw(age).dim(),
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
    .block(focused_block(" workflows ", ui.focus == Focus::Workflows))
    .row_highlight_style(Style::new().bg(Color::DarkGray));
    f.render_stateful_widget(table, wf_area, &mut ui.wf_state);

    // Journal (scrollable when focused).
    let lines: Vec<Line> = board
        .journal
        .iter()
        .skip(ui.journal_offset)
        .take(journal.height.saturating_sub(2) as usize)
        .map(|l| Line::from(l.clone()).dim())
        .collect();
    let journal_w =
        Paragraph::new(lines).block(focused_block(" journal ", ui.focus == Focus::Journal));
    f.render_widget(journal_w, journal);

    render_footer(f, footer, ui.focus, false);
}

fn render_footer(f: &mut ratatui::Frame, area: ratatui::layout::Rect, focus: Focus, detail: bool) {
    let keys = if detail {
        vec![
            ("esc", Color::Yellow, " back  "),
            ("q", Color::Yellow, " quit"),
        ]
    } else {
        vec![
            ("j/k", Color::Cyan, " move  "),
            ("tab", Color::Cyan, " focus  "),
            ("⏎", Color::Cyan, " detail  "),
            ("y", Color::Green, " approve  "),
            ("x", Color::Red, " cancel  "),
            ("r", Color::Cyan, " tick  "),
            ("q", Color::Yellow, " quit"),
        ]
    };
    let mut spans = vec![Span::styled(
        format!("focus: {}  ", focus.label()),
        Style::new().fg(Color::DarkGray),
    )];
    for (key, color, label) in keys {
        spans.push(Span::styled(key, Style::new().fg(color)));
        spans.push(Span::raw(label.to_string()));
    }
    f.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// Block with a highlighted border when its pane owns the focus.
fn focused_block(title: &'static str, focused: bool) -> Block<'static> {
    let style = if focused {
        Style::new().fg(Color::Cyan)
    } else {
        Style::new().fg(Color::DarkGray)
    };
    Block::new()
        .borders(Borders::ALL)
        .border_style(style)
        .title(title)
}

/// The one loud color: `NEEDS YOU`. Everything else stays quiet.
fn state_style(state: &str) -> (String, Style) {
    match WfState::parse(state) {
        Some(WfState::NeedsHuman { .. }) => (
            "NEEDS YOU".into(),
            Style::new().fg(Color::Red).add_modifier(Modifier::BOLD),
        ),
        Some(WfState::Armed) => ("armed".into(), Style::new().fg(Color::Blue)),
        Some(WfState::Approved) => ("approved".into(), Style::new().fg(Color::Cyan)),
        Some(WfState::Fired) => ("running".into(), Style::new().fg(Color::Yellow)),
        Some(WfState::Verifying) => ("verifying".into(), Style::new().fg(Color::Magenta)),
        Some(WfState::Ended { ending }) => {
            let happy = ending.is_success();
            (
                format!("ended:{}", ending.as_str()),
                Style::new().fg(if happy { Color::Green } else { Color::DarkGray }),
            )
        }
        None => ("???".into(), Style::new().fg(Color::DarkGray)),
    }
}

/// Full-screen detail: the workflow contract / the agent card.
fn render_detail(
    f: &mut ratatui::Frame,
    board: &Board,
    area: ratatui::layout::Rect,
    detail: &Detail,
) {
    let text: ratatui::text::Text = match detail {
        Detail::Workflow(id) => match board.workflows.iter().find(|w| &w.id == id) {
            Some(w) => wf_detail(w, board),
            None => {
                ratatui::text::Text::raw(format!("workflow {id} is gone (ended rows stay listed)"))
            }
        },
        Detail::Agent(id) => match board.agents.iter().find(|a| &a.id == id) {
            Some(a) => agent_detail(a, board),
            None => ratatui::text::Text::raw(format!("agent {id} left the room")),
        },
    };
    let title = match detail {
        Detail::Workflow(id) => format!(" workflow {id} "),
        Detail::Agent(_) => " agent ".to_string(),
    };
    let p = Paragraph::new(text)
        .wrap(Wrap { trim: false })
        .block(Block::new().borders(Borders::ALL).title(title));
    f.render_widget(p, area);
}

/// The workflow's full contract — everything the board summary truncates.
fn wf_detail(w: &Workflow, board: &Board) -> ratatui::text::Text<'static> {
    let (state_label, _) = state_style(&w.state);
    let mut lines = vec![
        Line::from(vec![
            Span::styled(w.name.clone(), Style::new().bold().fg(Color::Cyan)),
            Span::raw(format!("  —  {}", w.id)),
        ]),
        Line::from(vec![
            Span::styled("state   ", Style::new().bold()),
            Span::styled(state_label, state_style(&w.state).1),
            Span::raw(format!("  ({})", w.state)),
        ]),
        Line::from(vec![
            Span::styled("join    ", Style::new().bold()),
            Span::raw(format!(
                "{} over {} source(s)  →  dst {}",
                w.join.as_str(),
                w.sources.len(),
                w.dst_agent
            )),
        ]),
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
            Span::styled(v.agent.clone(), Style::new().fg(Color::Magenta)),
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
            Span::styled("human approval required", Style::new().fg(Color::Red)),
        ]));
    }
    if let Some(note) = &w.note {
        lines.push(Line::from(vec![Span::styled(
            "note    ",
            Style::new().bold(),
        )]));
        lines.push(Line::from(note.clone()).dim());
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

/// The agent's full card — everything `list_agents` knows.
fn agent_detail(a: &drover_core::AgentInfo, board: &Board) -> ratatui::text::Text<'static> {
    let me = if a.id == board.me {
        "  (this drover)"
    } else {
        ""
    };
    let mut lines = vec![
        Line::from(vec![
            Span::styled(a.name.clone(), Style::new().bold().fg(Color::Cyan)),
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

/// Age of the workflow's current state (0 for ended rows — they don't move).
fn board_age_ms(board: &Board, w: &Workflow) -> u64 {
    match w.state_of() {
        Some(s) if !s.is_ended() => board.updated_at.saturating_sub(w.state_changed_at),
        _ => 0,
    }
}
