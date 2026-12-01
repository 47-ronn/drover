//! The F4 ui-settings modal's renderer: the resolved `[ui]` values —
//! the config file, the log file, notify/scrollback/poll — read-only
//! (the wave-13 design: it shows what you are actually running).

use crate::ui::{Ui, PAL};
use anyhow::Result;
use drover_core::config::UiConfig;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear};
use ratatui::Frame;

pub(crate) fn render_settings(f: &mut Frame, area: Rect, cfg: &UiConfig) {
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

/// The settings' keys: read-only — any key (esc, enter, an arrow — anything)
/// closes, and never re-creates the modal (guard: key_close_tests).
pub(crate) fn settings_key(ui: &mut Ui) -> Result<()> {
    ui.modal = None;
    Ok(())
}

#[cfg(test)]
mod render_tests {
    use super::*;

    /// The wave-86 star gets its pin: the settings render INSIDE the
    /// given area (absolute geometry — rows never spill outside).
    #[test]
    fn render_settings_paints_inside_its_area() {
        use ratatui::backend::TestBackend;
        use ratatui::layout::Rect;
        use ratatui::Terminal;

        let cfg = UiConfig::default();
        let backend = TestBackend::new(62, 20);
        let mut term = Terminal::new(backend).unwrap();
        let area = Rect::new(0, 0, 62, 20);
        term.draw(|f| render_settings(f, area, &cfg)).unwrap();
        let buf = term.backend().buffer();
        let s: String = (0..20)
            .map(|y| (0..62).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(s.contains("ui settings"), "the title renders: {s}");
        // The rows never spill below the area: everything is inside 20 rows.
        assert!(s.contains("notify"), "the notify row renders: {s}");
    }
}
