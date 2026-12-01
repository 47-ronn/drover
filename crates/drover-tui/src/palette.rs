//! Command palette (P2 #5) — a discoverable, context-aware menu of the
//! management views' commands.
//!
//! The herdr `global_menu` lesson: a menu item maps to a keybind, and
//! "running" it just dispatches that binding. Here every palette item maps to
//! the SAME key the view handler already implements, so selecting an item is
//! re-routing that key through `handle_key` — the palette surfaces commands,
//! it never reimplements them.
//!
//! Scope decision (documented, wave 6): the palette opens with `ctrl+k` only
//! in the **Workflows** and **Hosts** views. In the **Screen** view `ctrl+k`
//! already means *kill pane* — and the screen view is the agent's own
//! terminal, not a place for a command menu (the "terminal is the product"
//! model). The palette serves the management views where the many-letters
//! shortcuts (`a/s/x/t/y`, `d/m/K//`) are easy to forget.

use crate::board::Board;
use crate::ui::{shorten, Modal, Ui, PAL};
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};

/// One discoverable action in the palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cmd {
    /// Human label — shown to the user and matched by the filter.
    pub label: &'static str,
    /// Short key hint rendered on the right edge.
    pub hint: &'static str,
    /// The key that runs this action once routed through the view handler.
    pub key: KeyEvent,
}

fn k(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

/// Commands offered on the workflows board (master/detail view).
pub fn workflow_cmds() -> Vec<Cmd> {
    vec![
        Cmd {
            label: "arm workflow",
            hint: "a",
            key: k(KeyCode::Char('a')),
        },
        Cmd {
            label: "re-arm ended workflow",
            hint: "R",
            key: k(KeyCode::Char('R')),
        },
        Cmd {
            label: "inbox — messages and replies",
            hint: "M",
            key: k(KeyCode::Char('M')),
        },
        // The label carries the FOOTER's word: the view says `s msg`, so
        // an operator typing "msg" must find it (the wave-76 live find —
        // "send message" had no substring relation to "msg").
        Cmd {
            label: "send msg (message to an agent)",
            hint: "s",
            key: k(KeyCode::Char('s')),
        },
        Cmd {
            label: "cancel workflow",
            hint: "x",
            key: k(KeyCode::Char('x')),
        },
        Cmd {
            label: "task transcript",
            hint: "t",
            key: k(KeyCode::Char('t')),
        },
        Cmd {
            label: "approve / continue",
            hint: "y",
            key: k(KeyCode::Char('y')),
        },
        Cmd {
            label: "open workflow",
            hint: "enter",
            key: k(KeyCode::Enter),
        },
        Cmd {
            label: "jump to screen",
            hint: "1",
            key: k(KeyCode::Char('1')),
        },
        Cmd {
            label: "help",
            hint: "?",
            key: k(KeyCode::Char('?')),
        },
    ]
}

/// Commands offered on the fleet tree (hosts view).
pub fn host_cmds() -> Vec<Cmd> {
    vec![
        Cmd {
            label: "rescan host",
            hint: "d",
            key: k(KeyCode::Char('d')),
        },
        Cmd {
            label: "edit model",
            hint: "m",
            key: k(KeyCode::Char('m')),
        },
        Cmd {
            label: "edit provider key",
            hint: "K",
            key: k(KeyCode::Char('K')),
        },
        Cmd {
            label: "search dialogs",
            hint: "/",
            key: k(KeyCode::Char('/')),
        },
        Cmd {
            label: "open dialogs",
            hint: "enter",
            key: k(KeyCode::Enter),
        },
        Cmd {
            label: "jump to workflows",
            hint: "2",
            key: k(KeyCode::Char('2')),
        },
        Cmd {
            label: "jump to screen",
            hint: "1",
            key: k(KeyCode::Char('1')),
        },
        Cmd {
            label: "help",
            hint: "?",
            key: k(KeyCode::Char('?')),
        },
    ]
}

/// Commands for a view (`View` lives in ui.rs; we match by a bool here to
/// keep this layer free of UI wiring and easy to test).
pub fn cmds_for(is_workflows: bool) -> Vec<Cmd> {
    if is_workflows {
        workflow_cmds()
    } else {
        host_cmds()
    }
}

/// Most rows the palette shows at once (BACKLOG limit: "не больше 12 на экран").
pub const PAL_PAGE: usize = 12;

/// Filter commands by a case-insensitive substring of label or hint.
/// An empty query shows everything. The result is clamped to `PAL_PAGE`.
pub fn cmd_filter(cmds: &[Cmd], query: &str) -> Vec<Cmd> {
    let q = query.to_ascii_lowercase();
    if q.is_empty() {
        return cmds.iter().take(PAL_PAGE).cloned().collect();
    }
    cmds.iter()
        .filter(|c| {
            c.label.to_ascii_lowercase().contains(&q) || c.hint.to_ascii_lowercase().contains(&q)
        })
        .take(PAL_PAGE)
        .cloned()
        .collect()
}

/// Clamp a palette cursor to the filtered result length (guards the render
/// and the Enter-dispatch against an out-of-range index after filtering).
pub fn clamp_cursor(cursor: usize, n: usize) -> usize {
    if n == 0 {
        0
    } else {
        cursor.min(n - 1)
    }
}

/// The palette modal's keys — the interactive layer over the pure
/// filtering: type-to-filter (a typed char NARROWS the list, it is not
/// dispatched as a shortcut), backspace, ↑↓/j/k, and ⏎ running the
/// highlighted command by re-routing its key through the view handler
/// (that is what makes the palette discoverability-only). Esc and any
/// other key close.
pub(crate) fn palette_key(
    ui: &mut Ui,
    board: &Board,
    items: Vec<Cmd>,
    mut query: String,
    mut cursor: usize,
    key: &KeyEvent,
) -> Result<()> {
    let filtered = cmd_filter(&items, &query);
    let n = filtered.len();
    cursor = clamp_cursor(cursor, n);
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
                crate::ui::handle_key(ui, board, cmd.key)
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

// === the modal's own renderer (the wave-147 mirror) =======================

/// Render the command palette (P2 #5): a query line, then the filtered
/// commands with the selected one highlighted and its key hint right-aligned.
pub(crate) fn render_palette(
    f: &mut ratatui::Frame,
    area: Rect,
    items: &[Cmd],
    query: &str,
    cursor: &mut usize,
) {
    let filtered = cmd_filter(items, query);
    let n = filtered.len();
    *cursor = clamp_cursor(*cursor, n);

    let inner_h = area.height.saturating_sub(2) as usize;
    let body_h = inner_h.saturating_sub(3).max(1);
    let mut rows: Vec<Line> = Vec::with_capacity(body_h + 3);
    rows.push(Line::from(Span::styled(
        format!(" {query}▕  {n} of {}", cmd_filter(items, "").len()),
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

#[cfg(test)]
mod render_smoke_tests {
    use super::*;
    use crossterm::event::KeyModifiers;

    fn frame_string(w: u16, h: u16, draw: impl FnOnce(&mut ratatui::Frame, Rect)) -> String {
        let backend = ratatui::backend::TestBackend::new(w, h);
        let mut term = ratatui::Terminal::new(backend).unwrap();
        term.draw(|f| draw(f, Rect::new(0, 0, w, h))).unwrap();
        let buf = term.backend().buffer();
        (0..h)
            .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn items() -> Vec<Cmd> {
        vec![
            Cmd {
                label: "arm",
                hint: "a",
                key: KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE),
            },
            Cmd {
                label: "rescan host",
                hint: "d",
                key: KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE),
            },
        ]
    }

    #[test]
    fn render_palette_paints_its_title_query_and_rows() {
        let items = items();
        let mut cursor = 0usize;
        let s = frame_string(60, 12, |f, a| {
            render_palette(f, a, &items, "", &mut cursor);
        });
        assert!(s.contains(" command palette "), "title: {s}");
        assert!(s.contains(" 2 of 2"), "the counter: {s}");
        assert!(s.contains("arm"), "the row renders: {s}");
        assert!(s.contains("type to filter"), "the hint: {s}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_query_returns_all_within_page() {
        let cmds = workflow_cmds();
        let all = cmd_filter(&cmds, "");
        assert_eq!(all, cmds);
        assert!(cmds.len() <= PAL_PAGE, "workflow list must fit one screen");
        assert!(
            host_cmds().len() <= PAL_PAGE,
            "host list must fit one screen"
        );
    }

    #[test]
    fn filter_matches_label_substring_case_insensitive() {
        let hit = cmd_filter(&host_cmds(), "MODEL");
        assert_eq!(hit.len(), 1);
        assert_eq!(hit[0].label, "edit model");
    }

    #[test]
    fn filter_matches_hint_too() {
        // "t" matches the "task transcript" label and its "t" hint.
        let hit = cmd_filter(&workflow_cmds(), "t");
        assert!(hit.iter().any(|c| c.label == "task transcript"));
    }

    #[test]
    fn no_match_is_empty() {
        assert!(cmd_filter(&host_cmds(), "zzzz").is_empty());
    }

    /// The palette speaks the OPERATOR's vocabulary: the words the
    /// footer uses must find the commands (the wave-76 live find — the
    /// footer says `s msg`, but a palette labeled "send message" filtered
    /// to 0 of 10 on "msg").
    #[test]
    fn the_footers_words_find_the_commands() {
        let wf = workflow_cmds();
        assert!(
            cmd_filter(&wf, "msg").iter().any(|c| c.hint == "s"),
            "\"msg\" finds the send command"
        );
        assert!(
            cmd_filter(&wf, "arm").iter().any(|c| c.hint == "a"),
            "\"arm\" finds the arm command"
        );
        assert!(
            cmd_filter(&wf, "replies").iter().any(|c| c.hint == "M"),
            "\"replies\" finds the inbox"
        );
        let hosts = host_cmds();
        assert!(
            cmd_filter(&hosts, "dial").len() >= 2,
            "\"dial\" finds both dialog commands"
        );
    }

    #[test]
    fn the_two_view_lists_are_distinct() {
        // A workflows command is not offered in hosts, and vice versa.
        assert!(cmd_filter(&workflow_cmds(), "rescan host").is_empty());
        assert!(cmd_filter(&host_cmds(), "arm workflow").is_empty());
        assert!(!cmd_filter(&host_cmds(), "rescan host").is_empty());
    }

    #[test]
    fn page_clamp_bounds_the_result() {
        let cmds = workflow_cmds();
        let big = vec![cmds[0].clone(); 30];
        assert_eq!(cmd_filter(&big, "").len(), PAL_PAGE);
    }

    #[test]
    fn clamp_guards_the_cursor() {
        assert_eq!(clamp_cursor(99, 3), 2);
        assert_eq!(clamp_cursor(1, 0), 0);
    }
}
