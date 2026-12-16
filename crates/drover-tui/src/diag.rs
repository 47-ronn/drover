//! The `D` host-diagnostics modal (wave 1157): one read-only probe on the
//! host's own exec path — uptime / memory / disk — and the wire's
//! round-trip time leading the report (it is THE diagnostic for "why is
//! this host slow"). The engine answers; this surface only shows the
//! honest words: reading while the probe rides the wire, the report when
//! it lands, the engine's refusal verbatim when it doesn't.
//!
//! FIXED-CONTENT, settings contract ([`crate::settings`]): the geometry
//! comes from the modal's OWN rows (one source with the render), and any
//! key closes — the modal is never re-created after closing (guard:
//! `key_close_tests`). The fill rides the drain by job id (the 822
//! contract: a closed modal is never resurrected).

use crate::ui::{Ui, PAL};
use anyhow::Result;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear};
use ratatui::Frame;

/// The rows the diag modal draws — the ONE source for the renderer and
/// the geometry ([`diag_rect`] sizes the box from this). While the probe
/// is on the wire the modal says so in words; the answer's first line
/// (the wire round-trip) is painted ACCENT, the body verbatim.
pub(crate) fn diag_rows(
    name: &str,
    res: Option<&std::result::Result<String, String>>,
) -> Vec<Line<'static>> {
    let mut rows = vec![
        Line::from(Span::styled(
            format!("diagnostics of {name} · esc close"),
            Style::new().fg(PAL.subtext),
        )),
        Line::from(""),
    ];
    match res {
        None => rows.push(Line::from(Span::styled(
            format!("reading {name} — one probe on the wire…"),
            Style::new().fg(PAL.accent),
        ))),
        Some(Ok(report)) => {
            for (i, l) in report.lines().map(String::from).enumerate() {
                if l.is_empty() {
                    rows.push(Line::from(""));
                } else if i == 0 {
                    rows.push(Line::from(Span::styled(l, Style::new().fg(PAL.accent))));
                } else {
                    rows.push(Line::from(Span::styled(l, Style::new().fg(PAL.text))));
                }
            }
        }
        Some(Err(words)) => rows.push(Line::from(Span::styled(
            words.clone(),
            Style::new().fg(PAL.peach),
        ))),
    }
    rows
}

/// The modal's geometry from its OWN rows (the settings contract): the
/// height is rows + borders, the width fits the widest row — a clipped
/// tail is a read lie. Centered, clamped to the area.
pub(crate) fn diag_rect(
    area: Rect,
    name: &str,
    res: Option<&std::result::Result<String, String>>,
) -> Rect {
    let rows = diag_rows(name, res);
    let widest = rows.iter().map(Line::width).max().unwrap_or(0) as u16;
    let height = (rows.len() as u16).saturating_add(2);
    let width = widest.saturating_add(2);
    crate::geometry::centered_abs(area, width, height)
}

/// The renderer: the block shell, then the rows — each row its own
/// single-line rect inside the border, NEVER past it (the wave-86 spill
/// class).
///
/// The cut is NAMED (the 944 law, the settings' 1169 word): the report
/// rides VERBATIM from the host — its lines can be longer than a narrow
/// frame, where they slice at the border silently. An unstated cut hides
/// the tails forever ("an honest AT-the-border clip" is the 863 lie in
/// miniature), so a frame narrower than the report names the cut in the
/// title (` x{N}+`), where the Info/settings family names it.
pub(crate) fn render_diag(
    f: &mut Frame,
    area: Rect,
    name: &str,
    res: Option<&std::result::Result<String, String>>,
) {
    let rows = diag_rows(name, res);
    let inner_w = area.width.saturating_sub(2);
    let widest = rows.iter().map(|row| row.width()).max().unwrap_or(0);
    let title = match crate::detail::cut_word(widest, usize::from(inner_w)) {
        Some(w) => format!(" diag · {name} {w} "),
        None => format!(" diag · {name} "),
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

/// The diag keys: read-only — any key (esc, enter, an arrow — anything)
/// closes, and never re-creates the modal (guard: `key_close_tests`).
/// While the probe is still on the wire a key closes too: the drain only
/// fills an OPEN modal, so closing mid-read drops the answer honestly.
pub(crate) fn diag_key(ui: &mut Ui) -> Result<()> {
    ui.modal = None;
    Ok(())
}

#[cfg(test)]
mod diag_tests {
    use super::*;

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

    const REPORT: &str = "wire answered in 41 ms\n\n 09:41:12 up 2 days, load average: 0, 0, 0";

    /// The reading state says so in words — the modal is never blank
    /// while the probe rides the wire.
    #[test]
    fn while_reading_the_modal_says_so_in_words() {
        let rows = diag_rows("kkk", None);
        let text: Vec<String> = rows
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.to_string())
                    .collect::<String>()
            })
            .collect();
        let flat = text.join("\n");
        assert!(
            flat.contains("reading kkk — one probe on the wire"),
            "the honest reading words: {flat}"
        );
    }

    /// The report's FIRST line (the wire round-trip) rides whole and the
    /// body rides verbatim — the report is not re-summarized.
    #[test]
    fn the_report_rides_verbatim_with_the_wire_leading() {
        let rows = diag_rows("kkk", Some(&Ok(REPORT.into())));
        let flat = rows
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.to_string())
                    .collect::<String>()
            })
            .collect::<String>();
        assert!(
            flat.contains("wire answered in 41 ms"),
            "the wire line leads: {flat}"
        );
        assert!(
            flat.contains("load average: 0, 0, 0"),
            "the body rides verbatim: {flat}"
        );
    }

    /// A refusal rides as the engine said it — no invented comfort words.
    #[test]
    fn a_refusal_rides_verbatim_in_warn() {
        let rows = diag_rows(
            "drover",
            Some(&Err("drover is send-only (it runs nothing)".into())),
        );
        let flat = rows
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.to_string())
                    .collect::<String>()
            })
            .collect::<String>();
        assert!(
            flat.contains("drover is send-only (it runs nothing)"),
            "the refusal verbatim: {flat}"
        );
    }

    /// The box is what the ROWS need (the 863 contract): height = rows +
    /// borders, width fits the widest line — the report never clips.
    #[test]
    fn the_box_is_what_its_rows_need() {
        let res = Some(&Ok(REPORT.to_string()));
        let rows = diag_rows("kkk", res);
        let widest = rows.iter().map(Line::width).max().unwrap_or(0);
        let r = diag_rect(Rect::new(0, 0, 150, 44), "kkk", res);
        assert_eq!(r.height as usize, rows.len() + 2, "rows + borders only");
        assert_eq!(r.width as usize, widest + 2, "the widest line fits");
    }

    /// The render paints inside its area: title, wire line, body — and
    /// the empty report lines stay gaps, not lies.
    #[test]
    fn the_render_paints_inside_its_area() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;
        let res = Some(&Ok(REPORT.to_string()));
        let backend = TestBackend::new(80, 20);
        let mut term = Terminal::new(backend).unwrap();
        let area = Rect::new(0, 0, 80, 20);
        term.draw(|f| render_diag(f, area, "kkk", res)).unwrap();
        let s = frame_string(&term);
        assert!(s.contains(" diag · kkk "), "the title renders: {s}");
        assert!(s.contains("wire answered"), "the wire line: {s}");
        assert!(s.contains("load average"), "the body: {s}");
    }

    /// The named cut (the 944 law, the settings' 1169 word): a frame
    /// narrower than the report slices the verbatim lines silently —
    /// the title must NAME the cut (the report has no horizontal
    /// reader). A frame that fits the report names no cut — the marker
    /// is the clamp's word, not a fixture of the title.
    #[test]
    fn a_clamped_diag_names_the_cut_in_the_title() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;
        let res = Some(&Ok(REPORT.to_string()));
        // 40 columns: the widest report line (43) exceeds the 38-wide
        // inner — the title names the cut where the lines actually
        // slice.
        let mut term = Terminal::new(TestBackend::new(40, 14)).unwrap();
        let r = diag_rect(Rect::new(0, 0, 40, 14), "kkk", res);
        term.draw(|f| render_diag(f, r, "kkk", res)).unwrap();
        let s = frame_string(&term);
        assert!(
            s.contains(" diag · kkk x38+ "),
            "the title names the cut on a clamped frame: {s}"
        );
        // A frame that fits the report names no cut.
        let mut wide = Terminal::new(TestBackend::new(150, 44)).unwrap();
        let r = diag_rect(Rect::new(0, 0, 150, 44), "kkk", res);
        wide.draw(|f| render_diag(f, r, "kkk", res)).unwrap();
        assert!(
            !frame_string(&wide).contains("x38+"),
            "a fitting frame names no cut"
        );
    }

    /// Any key closes for real, and nothing re-creates the modal (the
    /// invisible-modal class dies here too).
    #[test]
    fn any_key_closes_and_nothing_resurrects() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.modal = Some(crate::ui::Modal::HostDiag {
            name: "kkk".into(),
            job: 1,
            res: Some(Ok(REPORT.into())),
        });
        diag_key(&mut ui).unwrap();
        assert!(ui.modal.is_none(), "the modal closed");
        diag_key(&mut ui).unwrap();
        assert!(ui.modal.is_none(), "closing twice stays closed");
    }
}
