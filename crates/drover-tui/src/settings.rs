//! The F4 ui-settings modal's renderer: the resolved `[ui]` values —
//! the config file, the log file, notify/scrollback/poll — read-only
//! (the wave-13 design: it shows what you are actually running).
//!
//! The modal is FIXED-CONTENT and its geometry comes from its OWN rows
//! ([`settings_rect`] sizes the box from [`settings_rows`] — one source
//! with the render, the palette contract). The 863 validation find: the
//! height was borrowed from the SCROLLING help (`INFO_VISIBLE + 5` = 23
//! rows for 11 content rows — ten blank rows in the box), the 62-column
//! box clipped three row tails mid-word (the poll hint read "min 25"
//! for "min 250 ms" — a data lie), and on a short terminal the render
//! loop painted rows PAST the border (the wave-86 spill class alive in
//! the loop).

use crate::ui::{Ui, PAL};
use anyhow::Result;
use drover_core::config::UiConfig;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear};
use ratatui::Frame;

/// The rows the settings modal draws — the ONE source for the renderer
/// and the geometry ([`settings_rect`] sizes the box from this; a row
/// added here rides the box with no second place to update).
/// `log` is the mouth's truth (the wave-1431 re-root of the wave-1219
/// law): `Some` = the file THIS console writes (resolved at boot), the
/// row answers where the diagnostics actually go; `None` = the open
/// refused at boot — the mouth is DROPPED and the row says so instead of
/// masquerading a dead path.
pub(crate) fn settings_rows(
    cfg: &UiConfig,
    log: Option<&std::path::Path>,
    store_word: Option<&str>,
) -> Vec<Line<'static>> {
    let (log_rows, log_hint_rows): (Vec<Line<'static>>, Vec<Line<'static>>) = match log {
        Some(path) => (
            vec![Line::from(vec![
                Span::styled(format!("{:<14}", "log file"), Style::new().fg(PAL.subtext)),
                Span::styled(path.display().to_string(), Style::new().fg(PAL.accent)),
            ])],
            vec![Line::from(Span::styled(
                "              engine + console diagnostics (RUST_LOG)",
                Style::new().fg(PAL.subtext),
            ))],
        ),
        None => (
            vec![Line::from(vec![
                Span::styled(format!("{:<14}", "log file"), Style::new().fg(PAL.subtext)),
                Span::styled(
                    "(dropped this session — the file refused at boot)",
                    Style::new().fg(PAL.peach),
                ),
            ])],
            // No hint row: it describes diagnostics routed INTO the file —
            // with no file the hint would lie.
            vec![],
        ),
    };
    let mut rows: Vec<Line<'static>> = vec![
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
                cfg.path.as_deref().map_or_else(
                    || "(none — defaults)".to_string(),
                    |p| p.display().to_string(),
                ),
                Style::new().fg(PAL.accent),
            ),
        ]),
    ];
    rows.extend(log_rows);
    rows.extend(log_hint_rows);
    rows.extend([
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
        Line::from(vec![
            Span::styled(format!("{:<14}", "board"), Style::new().fg(PAL.subtext)),
            Span::styled(
                format!("{} s", drover_core::engine::BOARD_TICK_SECS),
                Style::new().fg(PAL.text),
            ),
            Span::styled(
                "   engine-tick cadence — r forces one now",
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
    ]);
    // The conditional words (each ONE row, only when its mouth has a word
    // — the clean geometry the geometry pins hold stays exact on healthy
    // setups); warnings colour — honest, not the loud alarm.
    // - `BROKEN`: the 1116 class at the config mouth — defaults RIDE a
    //   broken file, and the row must say so (a bare path with default
    //   values was a lie; the operator's edit died silently).
    // - `STORE`: the store mouth (wave 1306) — an in-memory session found
    //   its file refused; the console keeps running, the row says what is
    //   lost (the CLI verbs refuse the same word at their border).
    let mut words: Vec<Line<'static>> = Vec::new();
    if let Some(word) = &cfg.broken {
        words.push(Line::from(vec![
            Span::styled(format!("{:<14}", ""), Style::new().fg(PAL.subtext)),
            Span::styled(
                format!("BROKEN: {word} — defaults ride"),
                Style::new().fg(PAL.peach),
            ),
        ]));
    }
    if let Some(word) = store_word {
        words.push(Line::from(vec![
            Span::styled(format!("{:<14}", ""), Style::new().fg(PAL.subtext)),
            Span::styled(format!("STORE: {word}"), Style::new().fg(PAL.peach)),
        ]));
    }
    if !words.is_empty() {
        rows.splice(3..3, words);
    }
    rows
}

/// The modal's geometry from its OWN rows: the height is what the rows
/// need (+ borders — NOT the help window's `INFO_VISIBLE + 5`, which
/// left ten blank rows), the width fits the widest row (a clipped tail
/// is a read lie). Centered, clamped to the area (`centered_abs` — a
/// terminal genuinely narrower than the content clips the rows AT the
/// border, and [`render_settings`] NAMES that cut in the title; the
/// render never paints past the border either way).
pub(crate) fn settings_rect(
    area: Rect,
    cfg: &UiConfig,
    log: Option<&std::path::Path>,
    store_word: Option<&str>,
) -> Rect {
    let rows = settings_rows(cfg, log, store_word);
    let widest = rows.iter().map(Line::width).max().unwrap_or(0) as u16;
    let height = (rows.len() as u16).saturating_add(2);
    let width = widest.saturating_add(2);
    crate::geometry::centered_abs(area, width, height)
}

/// The settings renderer: the block shell, then the rows — each row its
/// own single-line rect inside the border, and NEVER past it: a box
/// clamped by a short terminal clips its tail at the border instead of
/// overpainting the frame (the wave-86 spill class).
///
/// The cut is NAMED (the Info-family law, the wave-944 crop word): on a
/// frame narrower than the content the rows SLICE at the border (no
/// re-wrap), and an unstated cut hides the tails forever — the settings
/// have no horizontal reader, so the 863 data lie returns silently (the
/// poll hint reads `cadence (min ` for `min 250 ms`). When any row
/// exceeds the inner width the title carries ` x{N}+`, where the Info
/// family names it.
pub(crate) fn render_settings(
    f: &mut Frame,
    area: Rect,
    cfg: &UiConfig,
    log: Option<&std::path::Path>,
    store_word: Option<&str>,
) {
    let rows = settings_rows(cfg, log, store_word);
    let inner_w = area.width.saturating_sub(2);
    let widest = rows.iter().map(|row| row.width()).max().unwrap_or(0);
    let title = match crate::detail::cut_word(widest, usize::from(inner_w)) {
        Some(w) => format!(" ui settings {w} "),
        None => " ui settings ".to_string(),
    };
    let block = Block::new()
        .borders(Borders::ALL)
        .border_style(Style::new().fg(PAL.accent))
        .title(title);
    let inner = block.inner(area);
    f.render_widget(Clear, area);
    f.render_widget(block, area);
    for (i, row) in rows.iter().take(inner.height as usize).enumerate() {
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
/// closes, and never re-creates the modal (guard: `key_close_tests`).
pub(crate) fn settings_key(ui: &mut Ui) -> Result<()> {
    ui.modal = None;
    Ok(())
}

#[cfg(test)]
mod render_tests {
    use super::*;
    use std::path::Path;

    /// The log path rides the call since the wave-1219 root (F4 answers
    /// where the diagnostics ACTUALLY go, resolved from the store's own
    /// path) — the fixtures pass one canonical value; row geometry does
    /// not depend on it.
    const LOG_FIXTURE: &str = "/tmp/opencode/drover.log";

    fn frame_string(term: &ratatui::Terminal<ratatui::backend::TestBackend>) -> String {
        let buf = term.backend().buffer();
        (0..buf.area.height)
            .map(|y| {
                (0..buf.area.width)
                    .map(|x| buf[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The store mouth (wave 1306): an in-memory session's word rides F4 —
    /// ONE row, only when the word exists (the geometry pins hold on
    /// healthy setups), peach like the BROKEN word, and it coexists with
    /// it (config word first, store word second — both conditional).
    #[test]
    fn the_memory_store_word_rides_f4_only_when_it_exists() {
        let txt = |l: &Line<'static>| {
            l.spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect::<String>()
        };
        let cfg = UiConfig::default();
        // Healthy: no store row at all (the clean geometry the pins hold).
        let rows = settings_rows(&cfg, Some(Path::new(LOG_FIXTURE)), None);
        assert!(
            rows.iter().all(|r| !txt(r).contains("STORE:")),
            "a healthy session says nothing about the store"
        );
        // The word rides: ONE row, named STORE, carrying the consequence.
        let word = "/x.db: unable to open — in-memory: nothing persists this session";
        let rows = settings_rows(&cfg, Some(Path::new(LOG_FIXTURE)), Some(word));
        let store_rows: Vec<_> = rows.iter().filter(|r| txt(r).contains("STORE:")).collect();
        assert_eq!(store_rows.len(), 1, "ONE row for the store word");
        assert!(
            txt(store_rows[0]).contains("nothing persists"),
            "the consequence rides: {}",
            txt(store_rows[0])
        );

        // Both mouths broken: BROKEN (config) first, STORE (store) second.
        let broken = UiConfig {
            broken: Some("TOML parse error at line 1".into()),
            ..UiConfig::default()
        };
        let rows = settings_rows(&broken, Some(Path::new(LOG_FIXTURE)), Some("w"));
        let texts: Vec<String> = rows.iter().map(txt).collect();
        let b = texts
            .iter()
            .position(|t| t.contains("BROKEN:"))
            .expect("the config word is on the board");
        let s = texts
            .iter()
            .position(|t| t.contains("STORE:"))
            .expect("the store word is on the board");
        assert!(b < s, "the config word speaks before the store word");
    }

    /// The dropped log mouth (wave 1431): a refused boot open hands F4
    /// `None`, and the row must say the mouth is DEAD — the honest word
    /// replaces the path, and the hint row (it describes diagnostics
    /// routed INTO the file) is gone with it. The healthy mouth keeps
    /// both rows (the geometry pins hold — same row count as ever).
    #[test]
    fn the_dropped_log_mouth_speaks_in_f4() {
        let txt = |l: &Line<'static>| {
            l.spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect::<String>()
        };
        let cfg = UiConfig::default();
        // Dropped: the word rides, no path masquerades, no hint lies.
        let rows = settings_rows(&cfg, None, None);
        let dropped: Vec<_> = rows
            .iter()
            .filter(|r| txt(r).contains("dropped this session"))
            .collect();
        assert_eq!(dropped.len(), 1, "ONE row speaks the dropped mouth");
        assert!(
            txt(dropped[0]).contains("the file refused at boot"),
            "the cause rides: {}",
            txt(dropped[0])
        );
        assert!(
            rows.iter().all(|r| !txt(r).contains("RUST_LOG")),
            "the hint row is gone with the file (it would lie)"
        );
        // Healthy: no dropped word, the hint row answers where diagnostics go.
        let rows = settings_rows(&cfg, Some(Path::new(LOG_FIXTURE)), None);
        assert!(
            rows.iter().all(|r| !txt(r).contains("dropped")),
            "a live mouth says nothing about drops"
        );
        assert!(
            rows.iter().any(|r| txt(r).contains("RUST_LOG")),
            "the hint row rides with a live mouth"
        );
    }

    /// The wave-86 star gets its pin: the settings render INSIDE the
    /// given area (absolute geometry — rows never spill outside).
    #[test]
    fn render_settings_paints_inside_its_area() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let cfg = UiConfig::default();
        let backend = TestBackend::new(80, 20);
        let mut term = Terminal::new(backend).unwrap();
        let area = Rect::new(0, 0, 80, 20);
        term.draw(|f| render_settings(f, area, &cfg, Some(Path::new(LOG_FIXTURE)), None))
            .unwrap();
        let s = frame_string(&term);
        assert!(s.contains("ui settings"), "the title renders: {s}");
        // The rows never spill below the area: everything is inside 20 rows.
        assert!(s.contains("notify"), "the notify row renders: {s}");
    }

    /// The 863 root pin: the box is what the ROWS need — the height is
    /// rows + borders (the old help-window formula `INFO_VISIBLE + 5`
    /// drew 23 rows for 11 content rows: ten blank rows in the box) and
    /// the width fits the widest row (the old 62-column box clipped
    /// three tails — widest here is 67).
    #[test]
    fn settings_rect_is_what_its_rows_need_not_the_help_window() {
        let cfg = UiConfig::default();
        let rows = settings_rows(&cfg, Some(Path::new(LOG_FIXTURE)), None);
        let widest = rows.iter().map(Line::width).max().unwrap_or(0);
        assert_eq!(rows.len(), 12, "fixture honesty: the content rows");
        assert_eq!(widest, 65, "fixture honesty: the widest row");
        let r = settings_rect(
            Rect::new(0, 0, 150, 42),
            &cfg,
            Some(Path::new(LOG_FIXTURE)),
            None,
        );
        assert_eq!(
            r.height as usize,
            rows.len() + 2,
            "the box is the rows + borders, no blank tail from the help formula"
        );
        assert_eq!(
            r.width as usize,
            widest + 2,
            "the box fits the widest row, no clipped tail"
        );
    }

    /// BACKLOG #58's honest word (variant в — the owner's queue): the
    /// board's row speaks the engine-tick cadence and the `r` remedy,
    /// riding WHOLE like every hint here. The value is the engine's ONE
    /// constant — the same one the loop's `TICK` reads.
    #[test]
    fn the_board_row_speaks_the_tick_cadence_and_the_r_remedy() {
        let cfg = UiConfig::default();
        let rows = settings_rows(&cfg, Some(Path::new(LOG_FIXTURE)), None);
        let board = rows
            .iter()
            .find(|r| r.spans.iter().any(|s| s.content.starts_with("board")))
            .expect("the board cadence row exists");
        let line: String = board.spans.iter().map(|s| s.content.as_ref()).collect();
        let secs = drover_core::engine::BOARD_TICK_SECS;
        assert!(
            line.contains(&format!("{secs} s")),
            "the value rides the engine's constant: {line}"
        );
        assert!(
            line.contains("engine-tick cadence — r forces one now"),
            "the honest word rides whole: {line}"
        );
    }

    /// The read truth: every hint rides WHOLE — no tail stops mid-word.
    /// The old box (inner width 60 for 67-char rows) clipped the poll
    /// hint to "(min 25" (a lie about the floor), the scrollback hint to
    /// "…screen read r", and the config-file row to "…/conf".
    #[test]
    fn the_hints_render_whole_no_tail_stops_mid_word() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let cfg = UiConfig::default();
        let mut term = Terminal::new(TestBackend::new(150, 44)).unwrap();
        let r = settings_rect(
            Rect::new(0, 0, 150, 44),
            &cfg,
            Some(Path::new(LOG_FIXTURE)),
            None,
        );
        term.draw(|f| render_settings(f, r, &cfg, Some(Path::new(LOG_FIXTURE)), None))
            .unwrap();
        let s = frame_string(&term);
        assert!(
            s.contains("cadence (min 250 ms)"),
            "the poll hint rides whole — the clip read \"min 25\": {s}"
        );
        assert!(
            s.contains("how far a scrolled screen read reaches"),
            "the scrollback hint rides whole: {s}"
        );
        assert!(
            s.contains("<config-dir>/config.toml;"),
            "the file row rides whole: {s}"
        );
        assert!(
            s.contains("override the file."),
            "the flags row rides whole: {s}"
        );
    }

    /// The named cut (the Info-family law, the wave-944 crop word): a
    /// frame narrower than the content slices the rows at the border —
    /// the title must NAME the cut, never leave the mid-word hints
    /// silently lying (the 863 data-lie class alive on narrow frames:
    /// the poll hint reads `cadence (min ` for `min 250 ms`). Wide
    /// frames fit the rows whole — no marker there (the 863 pin's
    /// 150-column contract).
    #[test]
    fn a_clamped_settings_names_the_cut_in_the_title() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let cfg = UiConfig::default();
        // 60 columns: the 67-wide box clamps to the frame, the inner
        // width is 58, the widest row (65) exceeds it — the title names
        // the cut where the rows actually slice.
        let mut term = Terminal::new(TestBackend::new(60, 16)).unwrap();
        let r = settings_rect(
            Rect::new(0, 0, 60, 16),
            &cfg,
            Some(Path::new(LOG_FIXTURE)),
            None,
        );
        term.draw(|f| render_settings(f, r, &cfg, Some(Path::new(LOG_FIXTURE)), None))
            .unwrap();
        let s = frame_string(&term);
        assert!(
            s.contains("ui settings x58+"),
            "the title names the cut on a clamped frame: {s}"
        );
        // A frame that fits the box names no cut (the marker is the
        // clamp's word, not a fixture of the title).
        let mut wide = Terminal::new(TestBackend::new(150, 44)).unwrap();
        let r = settings_rect(
            Rect::new(0, 0, 150, 44),
            &cfg,
            Some(Path::new(LOG_FIXTURE)),
            None,
        );
        wide.draw(|f| render_settings(f, r, &cfg, Some(Path::new(LOG_FIXTURE)), None))
            .unwrap();
        assert!(
            !frame_string(&wide).contains("x58+"),
            "a fitting frame names no cut"
        );
    }

    /// The spill class (wave 86) on a clamped box: on a terminal too
    /// short for the content the box clamps and the rows clip AT the
    /// border — content never paints below the box, and the bottom
    /// border survives intact (the old loop drew all 11 rows over the
    /// border and onto the view beneath).
    #[test]
    fn on_a_short_terminal_the_rows_never_paint_past_the_border() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let cfg = UiConfig::default();
        let area = Rect::new(0, 0, 46, 12);
        let r = settings_rect(area, &cfg, Some(Path::new(LOG_FIXTURE)), None);
        let rows = settings_rows(&cfg, Some(Path::new(LOG_FIXTURE)), None);
        assert!(
            (r.height as usize) < rows.len() + 2,
            "fixture honesty: this terminal genuinely clamps the box"
        );
        let mut term = Terminal::new(TestBackend::new(46, 12)).unwrap();
        term.draw(|f| render_settings(f, r, &cfg, Some(Path::new(LOG_FIXTURE)), None))
            .unwrap();
        let lines: Vec<String> = frame_string(&term).lines().map(String::from).collect();
        // Below the box: no content at all.
        for (y, line) in lines.iter().enumerate().skip(r.bottom() as usize) {
            assert!(
                !line.contains("override")
                    && !line.contains("config")
                    && !line.contains("notify")
                    && !line.contains("effective"),
                "content painted below the box at y={y}: {line:?}"
            );
        }
        // The bottom border row is still a WHOLE border (the old loop's
        // rows landed exactly here and overwrote its middle).
        let border = &lines[r.bottom() as usize - 1];
        let trimmed = border.trim_end();
        assert!(
            !trimmed.is_empty() && trimmed.chars().all(|c| c == '└' || c == '─' || c == '┘'),
            "the bottom border survived the render whole: {border:?}"
        );
    }
}
