//! The fleet navigator (ctrl+g) — one type-to-filter door over every agent
//! and pane the console already sees.
//!
//! The herdr Navigator lesson (their Go-To, changelog #4384: "every agent
//! and terminal as its own row, grouped, with its status and path"; their
//! 0.9.2 fix note: "navigator search matches words independently"): the
//! terminal IS the product, and the keyboard's way between screens is a
//! jump list, not a walk. drover's fleet cache (the wave-876 peek) already
//! holds every host's pane list and every pane's state — this surface is
//! the operator-facing door to it. No new wire: rows read the caches.

use crate::ui::{shorten, Modal, Ui, PAL};
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};

/// One jump row: the agent itself, or one of its live panes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavRow {
    /// Index into the roster (the landing address — never a name: twins).
    pub agent_idx: usize,
    /// The roster's display word for the host (`row_name` — twins carry
    /// their id8).
    pub host: String,
    /// `None` = the agent row itself; `Some` = one pane's full target.
    pub target: Option<String>,
    /// The pane's command word (`bash`, `opencode` — a query token finds
    /// the pane by what RUNS in it). Empty on agent rows.
    pub command: String,
    /// The pane's detected state; `None` on agent rows (the roster carries
    /// no agent-level state — capabilities, not states, live there).
    pub state: Option<drover_core::agent_state::AgentState>,
    /// True on a host that accepts no commands: it runs nothing, so its
    /// pane list is empty BY CAPABILITY, not by cold cache — the row says
    /// which (`send-only` vs `no panes seen yet`).
    pub send_only: bool,
    /// True when the host runs things but its pane list has not landed yet
    /// (the cache fills at the poll's own cadence) — the words age out.
    pub unseen: bool,
    /// How many LIVE panes the host holds (the agent row's count phrase).
    pub pane_count: usize,
}

impl NavRow {
    /// The row's haystack: host words + pane words + the state word. The
    /// filter matches against THIS — nothing else hides from the query.
    pub fn haystack(&self) -> String {
        let state_word = self.state.map(|s| s.label()).unwrap_or_default();
        // The agent row's own painted phrase rides the haystack (the 884
        // law — the word you see is the word you search): `send-only` and
        // `no panes seen yet` must find the rows that say them, and the
        // count phrase makes `panes` / the digit honest needles too.
        // (Wave 1445 live walk: the painted `drover · send-only` row
        // answered `no panes match` to the word it was showing.)
        let extra = match &self.target {
            None => self.pane_words(),
            Some(_) => String::new(),
        };
        format!(
            "{} {} {} {} {}",
            self.host,
            self.target.clone().unwrap_or_default(),
            self.command,
            state_word,
            extra
        )
    }

    /// The one-line words the popup paints (sans the selection marker).
    pub fn label(&self) -> String {
        match &self.target {
            None => {
                let n = self.pane_words();
                format!("{} · {}", self.host, n)
            }
            Some(t) => format!("{} {}", self.command_label(), t),
        }
    }

    /// The pane's count phrase: the honest three — a count, a capability
    /// refusal, or a cold cache (0 would lie: panes exist, unseen).
    fn pane_words(&self) -> String {
        if self.send_only {
            "send-only".to_string()
        } else if self.unseen {
            "no panes seen yet".to_string()
        } else {
            format!(
                "{} {}",
                self.pane_count,
                drover_core::workflow::plural(self.pane_count, "pane", "panes")
            )
        }
    }

    fn command_label(&self) -> String {
        if self.command.is_empty() {
            String::new()
        } else {
            format!("{} ", self.command)
        }
    }
}

/// The fleet's jump rows, in roster order: an agent row, then its live
/// panes. Panes of the AIMED agent come from the live strip; the others
/// from the fleet cache (the same merge the tree speaks — one source of
/// truth per host). Dead panes are skipped (a navigator jumps to living
/// surfaces — death is the tree's and strip's word), and the console's
/// OWN session's panes are skipped too (the same rule the strip and the
/// foreign peek speak — the pane you sit in is not a destination). Unseen
/// pane states read as idle (the same default the strip paints).
pub fn nav_rows(
    agents: &[drover_core::AgentInfo],
    own_idx: usize,
    own_panes: &[drover_core::remote_agents_shared::PaneInfo],
    fleet_panes: &std::collections::HashMap<
        String,
        Vec<drover_core::remote_agents_shared::PaneInfo>,
    >,
    own_session: Option<&str>,
    state_of: &dyn Fn(&str, &str) -> Option<drover_core::agent_state::AgentState>,
) -> Vec<NavRow> {
    use drover_core::agent_state::AgentState;
    let own = own_session.map(|s| format!("{s}:")).unwrap_or_default();
    let jumpable = |p: &drover_core::remote_agents_shared::PaneInfo| -> bool {
        !p.dead && (own.is_empty() || !p.target.starts_with(&own))
    };
    let mut out = Vec::new();
    for (ai, a) in agents.iter().enumerate() {
        // The AIMED agent's strip is the live list; the cache is its
        // mirror (jobs.rs lands both together). When the strip is empty
        // (a just-cleared switch, a cold boot) the cache speaks — it is
        // kept fresh for the aimed agent too, and an empty strip alone
        // would erase its panes from the fleet's map.
        let cached = fleet_panes.get(&a.id).map(|v| v.as_slice()).unwrap_or(&[]);
        let mine: &[drover_core::remote_agents_shared::PaneInfo] =
            if ai == own_idx && !own_panes.is_empty() {
                own_panes
            } else {
                cached
            };
        let send_only = !a.accepts_commands;
        let unseen = !send_only && mine.is_empty();
        let panes: Vec<&drover_core::remote_agents_shared::PaneInfo> =
            mine.iter().filter(|p| jumpable(p)).collect();
        out.push(NavRow {
            agent_idx: ai,
            host: drover_core::workflow::row_name(&a.name, &a.id, agents),
            target: None,
            command: String::new(),
            state: None,
            send_only,
            unseen,
            pane_count: panes.len(),
        });
        for p in panes {
            out.push(NavRow {
                agent_idx: ai,
                // The host word rides EVERY row (the fleet-search rule:
                // a hit names where it lives) — the haystack needs it
                // (`kkk opencode` must find kkk's opencode pane), and the
                // render shows it when the group head is filtered out.
                host: drover_core::workflow::row_name(&a.name, &a.id, agents),
                target: Some(p.target.clone()),
                command: p.command.clone(),
                state: Some(state_of(&a.id, &p.target).unwrap_or(AgentState::Idle)),
                send_only,
                unseen,
                pane_count: 0,
            });
        }
    }
    out
}

/// How many rows the popup paints before the fold — one screen of jumps,
/// the palette's own budget (a fleet of rows folds; the window rides the
/// cursor so a fold can never hide a highlight).
pub const NAV_PAGE: usize = crate::palette::PAL_PAGE;

/// The footer hint — the popup's longest fixed row and its width floor.
pub const NAV_HINT: &str = "type to filter · ↑↓ pick · ⏎ jump · esc close";

/// Filter rows by the query: tokens split on whitespace match
/// INDEPENDENTLY (the herdr contract — `kkk opencode` finds the opencode
/// pane on kkk in any token order), each a case-insensitive substring of
/// the row's haystack. A state word is an ordinary token: `waiting`
/// narrows the fleet to the panes holding questions. Empty query shows
/// everything; the result is clamped to [`NAV_PAGE`].
pub fn nav_filter(rows: &[NavRow], query: &str) -> Vec<usize> {
    let tokens: Vec<String> = query
        .split_whitespace()
        .map(|t| t.to_ascii_lowercase())
        .collect();
    let mut out = Vec::new();
    for (i, r) in rows.iter().enumerate() {
        if tokens.is_empty() {
            out.push(i);
            continue;
        }
        let hay = r.haystack().to_ascii_lowercase();
        if tokens.iter().all(|t| hay.contains(t.as_str())) {
            out.push(i);
        }
    }
    out.truncate(NAV_PAGE);
    out
}

/// The popup's width: the elastic 44% is only the FLOOR — never narrower
/// than the hint (the palette's wave-645 rule).
pub fn popup_width(area_w: u16) -> u16 {
    let elastic = (u32::from(area_w) * 44 / 100).max(6) as u16;
    let content = (NAV_HINT.chars().count() as u16).saturating_add(2); // + borders
    elastic.max(content).min(area_w)
}

/// The popup's own height from the content it will paint: query line + up
/// to [`NAV_PAGE`] rows + the hint, plus the border (the palette's
/// wave-644 rule). Clamped to the area.
pub fn popup_height(n_filtered: usize, area_h: u16) -> u16 {
    (n_filtered.min(NAV_PAGE) as u16 + 4).min(area_h)
}

/// The navigator's keys — the palette's interactive grammar over the
/// fleet's rows: type to filter (a typed char NARROWS, never jumps), the
/// arrows pick, ⏎ lands, esc closes ALWAYS, and the opener chord toggles.
///
/// The rows recompute from the caches EVERY key (the journal's live rule —
/// no snapshot): a pane that died or a host that joined while the popup is
/// open shows up (or leaves) on the next press.
pub(crate) fn nav_key(
    ui: &mut Ui,
    query: crate::text_editor::TextEditor,
    cursor: usize,
    key: &KeyEvent,
) -> Result<()> {
    // Esc FIRST and alone: the navigator closes on esc ALWAYS (the
    // invariant) — no arm below may swallow it.
    if key.code == KeyCode::Esc {
        ui.modal = None;
        return Ok(());
    }
    // The opener toggles (the 891 family rule): ctrl+g again closes.
    if key.code == KeyCode::Char('g') && key.modifiers.contains(KeyModifiers::CONTROL) {
        ui.modal = None;
        return Ok(());
    }
    let rows = fleet_rows(ui);
    let hits = nav_filter(&rows, query.as_str());
    let n = hits.len();
    let cursor = crate::palette::clamp_cursor(cursor, n);
    // Re-open (write the mutated state back) after filter/nav edits.
    let reopen = |ui: &mut Ui, query, cursor: usize| {
        ui.modal = Some(Modal::Navigator { query, cursor });
    };
    match key.code {
        KeyCode::Char(_) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            let mut q = query;
            q.handle_key(key);
            reopen(ui, q, 0);
            Ok(())
        }
        KeyCode::Backspace => {
            let mut q = query;
            q.handle_key(key);
            reopen(ui, q, cursor);
            Ok(())
        }
        KeyCode::Down => {
            reopen(ui, query, (cursor + 1).min(n.saturating_sub(1)));
            Ok(())
        }
        KeyCode::Up => {
            reopen(ui, query, cursor.saturating_sub(1));
            Ok(())
        }
        KeyCode::Enter => {
            ui.modal = None;
            let Some(&row_i) = hits.get(cursor) else {
                return Ok(());
            };
            let row = rows[row_i].clone();
            land(ui, &row)
        }
        // The editor arm (the 795 family): every other key edits the
        // query when it can (←/→, Home/End, Delete, ctrl-chords) — a
        // typo is fixable, not fatal. A genuinely foreign key closes,
        // as the palette's catch-all does.
        _ => {
            let mut q = query;
            if q.handle_key(key) {
                reopen(ui, q, cursor);
            } else {
                ui.modal = None;
            }
            Ok(())
        }
    }
}

/// Land on a row: the agent row switches the aim (an honest move — the
/// same agent does not re-clear, the 917 rule); a pane row lands the
/// cursor on the pane — directly when the strip already holds it, via the
/// pending jump when the strip is still empty (the ctrl+n path: the list
/// arrives, the cursor drops, the landing speaks `→ pane (host)`).
fn land(ui: &mut Ui, row: &NavRow) -> Result<()> {
    if ui.view != crate::ui::View::Screen {
        ui.view = crate::ui::View::Screen;
    }
    let id = ui
        .agents()
        .get(row.agent_idx)
        .map(|a| a.id.clone())
        .unwrap_or_default();
    match &row.target {
        None => {
            if ui.agent_idx != row.agent_idx {
                ui.select_agent(row.agent_idx);
            }
        }
        Some(target) => {
            if ui.agent_idx != row.agent_idx {
                ui.select_agent(row.agent_idx);
                // select_agent clears a pending jump (a manual switch
                // outranks it) — the jump is set AFTER the move, exactly
                // the ctrl+n order.
                ui.fleet.set_pending_jump(id, target.clone());
            } else {
                match ui.panes.iter().position(|p| &p.target == target) {
                    Some(pi) => ui.select_pane(pi),
                    None => ui.fleet.set_pending_jump(id, target.clone()),
                }
            }
        }
    }
    Ok(())
}

/// The fleet's rows from the LIVE caches: the roster, the aimed strip and
/// the fleet pane cache, with each pane's detected state. The console's
/// own session rides in (the strip's rule: your own panes don't show).
pub(crate) fn fleet_rows(ui: &Ui) -> Vec<NavRow> {
    let board = ui.board.blocking_read().clone();
    nav_rows(
        &board.agents,
        ui.agent_idx,
        &ui.panes,
        ui.fleet.cached_panes(),
        ui.own_session.as_deref(),
        &|a, t| ui.pane_state(a, t),
    )
}

/// Render the navigator popup: the query line, the filtered rows with the
/// selected one highlighted, the honest empty state, the hint. Same shape
/// as the palette (the family renderer); rows carry their state icon in
/// the state's color — the strip's own grammar.
pub(crate) fn render_navigator(
    f: &mut ratatui::Frame,
    area: Rect,
    ui: &Ui,
    query: &crate::text_editor::TextEditor,
    cursor: &mut usize,
) {
    let rows = fleet_rows(ui);
    let total = rows.len();
    let hits = nav_filter(&rows, query.as_str());
    let n = hits.len();
    *cursor = crate::palette::clamp_cursor(*cursor, n);

    let inner_h = area.height.saturating_sub(2) as usize;
    let body_h = n.min(NAV_PAGE).min(inner_h.saturating_sub(2)).max(1);
    let top = crate::palette::window_top(*cursor, body_h, n);
    let row_w = area.width.saturating_sub(2) as usize;
    let mut lines: Vec<Line> = Vec::with_capacity(body_h + 3);
    lines.push(Line::from(crate::filter_line::filter_line_spans(
        " ",
        query,
        &format!("  {n} of {total}"),
        area.width.saturating_sub(2),
        true,
    )));
    for (k, &i) in hits.iter().enumerate().skip(top).take(body_h) {
        let row = &rows[i];
        // The host rides the row when its group head is filtered out — a
        // narrowed list must still say WHERE the pane lives (the
        // fleet-search rule).
        let head_visible = hits
            .iter()
            .any(|&j| rows[j].target.is_none() && rows[j].agent_idx == row.agent_idx);
        let label = if row.target.is_some() && !head_visible {
            format!("{} · {}", row.host, row.target.clone().unwrap_or_default())
        } else {
            row.label()
        };
        let label = shorten(&label, row_w.saturating_sub(4));
        match row.target.clone() {
            None => {
                // The agent row: the fold's group head.
                if k == *cursor {
                    lines.push(Line::from(vec![
                        Span::styled(" ▸ ", Style::new().fg(PAL.accent)),
                        Span::styled(label, Style::new().fg(PAL.accent).bold()),
                    ]));
                } else {
                    lines.push(Line::from(Span::styled(
                        format!("   {label}"),
                        Style::new().fg(PAL.text).bold(),
                    )));
                }
            }
            Some(_) => {
                let icon = row.state.map(|s| s.icon()).unwrap_or("✓");
                let icon_style = row
                    .state
                    .map(crate::ui::state_color)
                    .map(|c| Style::new().fg(c))
                    .unwrap_or_else(|| Style::new().fg(PAL.subtext));
                let mark = if k == *cursor { " ▸ " } else { "   " };
                lines.push(Line::from(vec![
                    Span::styled(mark, Style::new().fg(PAL.accent)),
                    Span::styled(format!("{icon} "), icon_style),
                    if k == *cursor {
                        Span::styled(label, Style::new().fg(PAL.accent).bold())
                    } else {
                        Span::styled(label, Style::new().fg(PAL.text))
                    },
                ]));
            }
        }
    }
    // The empty state SPEAKS (the family): a query nobody matches says so
    // — never a silent box under a truthful "0 of N" counter.
    if hits.is_empty() {
        lines.push(Line::from(Span::styled(
            " no panes match",
            Style::new().fg(PAL.subtext),
        )));
    }
    lines.push(Line::from(Span::styled(
        NAV_HINT,
        Style::new().fg(PAL.subtext),
    )));
    let p = Paragraph::new(lines).block(
        Block::new()
            .borders(Borders::ALL)
            .border_style(Style::new().fg(PAL.accent))
            .title(" fleet navigator "),
    );
    f.render_widget(p, area);
}
