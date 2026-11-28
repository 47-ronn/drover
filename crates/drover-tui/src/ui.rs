//! The console: one board, every host, every workflow — and who holds the
//! next step. `NEEDS YOU` is the only loud color on the screen (Compozy's
//! rule, and it's the right one): you should never have to *scan* for what
//! needs you.
//!
//! The loop runs on a dedicated OS thread (terminal I/O + `blocking_read`
//! snapshots); the tokio engine owns the async side, and the two meet only
//! in the shared [`Board`] and the store.

use anyhow::Result;
use crossterm::event::{Event, KeyCode, KeyEventKind};
use drover_core::workflow::WfState;
use drover_core::{Board, SharedBoard, Store, Workflow};
use ratatui::{
    layout::{Constraint, Layout},
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Row, Table, TableState},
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

struct Ui {
    board: SharedBoard,
    store: Arc<Store>,
    wake: mpsc::Sender<()>,
    wf_state: TableState,
    #[allow(dead_code)] // agent focus lands post-v0
    agent_state: ListState,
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
            KeyCode::Char('q') | KeyCode::Esc => return Ok(()),
            KeyCode::Char('y') => ui.approve_selected()?,
            KeyCode::Char('x') => ui.cancel_selected()?,
            KeyCode::Char('r') => {
                let _ = ui.wake.try_send(());
            }
            KeyCode::Down | KeyCode::Char('j') => ui.move_sel(1, n_wf),
            KeyCode::Up | KeyCode::Char('k') => ui.move_sel(-1, n_wf),
            KeyCode::Tab => ui.agent_state.select(Some(0)), // placeholder, keeps clippy quiet
            _ => {
                let _ = n_agents;
            }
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

    fn move_sel(&mut self, delta: i32, len: usize) {
        if len == 0 {
            self.wf_state.select(None);
            return;
        }
        let cur = self.wf_state.selected().unwrap_or(0) as i32;
        let next = (cur + delta).clamp(0, len as i32 - 1) as usize;
        self.wf_state.select(Some(next));
    }
}

fn render(f: &mut ratatui::Frame, board: &Board, ui: &mut Ui) {
    let [header, main, journal, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(3),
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
                "  agents {}  workflows {}",
                board.agents.len(),
                board.workflows.len()
            )),
        ]);
        f.render_widget(title, header);
    }

    // Main: agents | workflows table.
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
                if a.accepts_commands { "exec" } else { "ro" },
            );
            let mode = format!("{:?}", a.mode).to_lowercase();
            let version = if a.version.is_empty() {
                "?".into()
            } else {
                a.version.clone()
            };
            ListItem::new(Line::from(vec![
                Span::raw(format!("{marker} ")),
                Span::styled(a.name.clone(), Style::new().bold()),
                Span::raw(format!("  {mode} {caps} v{version}")),
            ]))
        })
        .collect();
    let agents_list = List::new(agents).block(Block::new().borders(Borders::ALL).title(" fleet "));
    f.render_stateful_widget(agents_list, agents_area, &mut ui.agent_state);

    // Workflows table.
    let rows: Vec<Row> = board
        .workflows
        .iter()
        .map(|w| {
            let (label, style) = state_style(&w.state);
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
                        .map(|n| drover_core::workflow::truncate(&n, 40))
                        .unwrap_or_default(),
                ),
            ])
        })
        .collect();
    let table = Table::new(
        rows,
        [
            Constraint::Percentage(16),
            Constraint::Percentage(12),
            Constraint::Percentage(24),
            Constraint::Percentage(8),
            Constraint::Percentage(10),
            Constraint::Percentage(30),
        ],
    )
    .header(Row::new(vec![
        Span::styled("workflow", Style::new().bold()),
        Span::styled("state", Style::new().bold()),
        Span::styled("join → dst", Style::new().bold()),
        Span::styled("iter", Style::new().bold()),
        Span::styled("task", Style::new().bold()),
        Span::styled("note", Style::new().bold()),
    ]))
    .block(Block::new().borders(Borders::ALL).title(" workflows "));
    f.render_stateful_widget(table, wf_area, &mut ui.wf_state);

    // Journal.
    let lines: Vec<Line> = board
        .journal
        .iter()
        .take(journal.height.saturating_sub(2) as usize)
        .map(|l| Line::from(l.clone()).dim())
        .collect();
    let journal_w =
        Paragraph::new(lines).block(Block::new().borders(Borders::ALL).title(" journal "));
    f.render_widget(journal_w, journal);

    // Footer: keys.
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("j/k", Style::new().fg(Color::Cyan)),
            Span::raw(" select  "),
            Span::styled("y", Style::new().fg(Color::Green)),
            Span::raw(" approve  "),
            Span::styled("x", Style::new().fg(Color::Red)),
            Span::raw(" cancel  "),
            Span::styled("r", Style::new().fg(Color::Cyan)),
            Span::raw(" tick now  "),
            Span::styled("q", Style::new().fg(Color::Yellow)),
            Span::raw(" quit"),
        ])),
        footer,
    );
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
