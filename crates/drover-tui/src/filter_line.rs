//! The one honest typed-line renderer for every filter surface (wave 793/794
//! — the 792/793 class): the query's editor VIEWPORT (the caret rides its
//! position however long the query grows; mid-line edits are visible, not
//! silent) and the honest suffix (`N of M`, `· 3 of 40`) that KEEPS its
//! columns instead of being pushed off the modal/board edge by a long query.
//! The old renders printed the whole query plus a glyph glued to its END —
//! a lie once the caret can sit mid-line. Pure — pinned by tests.

use crate::text_editor::TextEditor;
use crate::ui::PAL;
use ratatui::style::{Style, Stylize};
use ratatui::text::Span;

/// `prefix + [left]▕[right] + suffix` with the caret span drawn only when
/// the surface is actually being edited (`caret=false` = an APPLIED filter
/// — a glyph there would claim a focus the field does not have). The
/// viewport gets every column the prefix and suffix leave free (min 3).
pub(crate) fn filter_line_spans(
    prefix: &str,
    query: &TextEditor,
    suffix: &str,
    width: u16,
    caret: bool,
) -> Vec<Span<'static>> {
    let budget = (width as usize)
        .saturating_sub(unicode_width::UnicodeWidthStr::width(prefix))
        .saturating_sub(unicode_width::UnicodeWidthStr::width(suffix))
        // The ▕ glyph is a column of the painted line — budget it, or any
        // long query overflowed the surface by one column (the old byte
        // shrink hid this on cyrillic; the full-width window exposes it).
        .saturating_sub(usize::from(caret))
        .max(3);
    let (vis, off) = query.viewport(budget as u16);
    let off = off as usize; // the caret's BYTE offset in vis (boundary-safe)
    let mut spans = vec![Span::styled(
        prefix.to_string(),
        Style::new().fg(PAL.accent).bold(),
    )];
    if caret {
        // The column discipline (the wave-872 live repro): the viewport's
        // budget is CHARs, and a wide-glyph query paints up to TWICE it —
        // the line wrapped into a second display row, pushed the popup's
        // body down and carried the suffix off (a 50-char CJK query at
        // 150×44, photographed live). The caret stays in frame: the LEFT
        // of the caret is re-windowed from the right, the RIGHT gets the
        // columns that remain; a glyph straddling an edge is dropped.
        let (l, r) = (vis[..off].to_string(), vis[off..].to_string());
        let caret_cols = usize::from(caret);
        let mut left = l;
        let mut left_w = unicode_width::UnicodeWidthStr::width(left.as_str());
        if left_w + caret_cols > budget {
            let window_w = budget.saturating_sub(caret_cols).max(1);
            left = crate::hscroll::window(&left, left_w.saturating_sub(window_w), window_w);
            left_w = window_w.min(unicode_width::UnicodeWidthStr::width(left.as_str()));
        }
        let right =
            crate::hscroll::window(&r, 0, budget.saturating_sub(left_w + caret_cols).max(1));
        spans.push(Span::raw(left));
        spans.push(Span::styled("▕", Style::new().fg(PAL.accent).bold()));
        spans.push(Span::raw(right));
    } else {
        // An applied filter paints the viewport COLUMN-windowed — the
        // same overrun wrapped it off the surface's edge (the same live
        // repro, one keypress apart).
        spans.push(Span::raw(crate::hscroll::window(&vis, 0, budget)));
    }
    spans.push(Span::styled(
        suffix.to_string(),
        Style::new().fg(PAL.subtext),
    ));
    spans.retain(|s| !s.content.is_empty());
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_suffix_keeps_its_columns_on_a_long_cyrillic_query() {
        let q = TextEditor::new("фильтр-доски-".repeat(10).as_str(), false);
        let spans = filter_line_spans("filter · ", &q, " · 2 of 40 ", 60, true);
        let joined: String = spans.iter().map(|s| s.content.to_string()).collect();
        assert!(
            joined.ends_with(" · 2 of 40 "),
            "the counter keeps its columns: …{last}",
            last = &joined[joined.len().saturating_sub(20)..]
        );
        let total: usize = spans.iter().map(|s| s.width()).sum();
        assert!(total <= 60, "the line fits the surface: {total}");
    }

    #[test]
    fn the_caret_rides_its_position_and_applied_filters_show_none() {
        let mut q = TextEditor::new("поиск-задач", false);
        q.set_cursor("поиск-".len());
        let spans = filter_line_spans("", &q, " 9 of 51", 60, true);
        let joined: String = spans.iter().map(|s| s.content.to_string()).collect();
        assert!(
            joined.contains("поиск-▕задач"),
            "the caret sits between the halves: {joined}"
        );
        let applied = filter_line_spans("", &q, " 9 of 51", 60, false);
        let joined: String = applied.iter().map(|s| s.content.to_string()).collect();
        assert!(
            !joined.contains('▕'),
            "an applied filter claims no caret: {joined}"
        );
        assert!(
            joined.contains("поиск-задач"),
            "the text is whole: {joined}"
        );
    }

    /// The wave-872 live repro: a wide-glyph query paints up to TWICE its
    /// char budget — the line wrapped into a second display row, pushed
    /// the popup's body down and carried the suffix onto the wrong row (a
    /// 50-char CJK query at 150×44, photographed live on the pre-fix
    /// binary). The painted line fits the surface, the caret stays in
    /// frame, the suffix keeps its columns.
    #[test]
    fn a_wide_glyph_query_stays_in_its_columns_with_the_caret_and_suffix() {
        let q = TextEditor::new("过滤".repeat(30).as_str(), false); // 60 chars, 120 cols
        let spans = filter_line_spans("", &q, " 0 of 4 ", 60, true);
        let total: usize = spans.iter().map(|s| s.width()).sum();
        assert!(total <= 60, "the line fits the surface: {total}");
        let joined: String = spans.iter().map(|s| s.content.to_string()).collect();
        assert!(
            joined.ends_with(" 0 of 4 "),
            "the suffix keeps its columns: …{last}",
            last = &joined[joined.len().saturating_sub(20)..]
        );
        assert!(joined.contains('▕'), "the caret is in frame: {joined}");
    }

    /// The applied branch (caret=false) had the same overrun: the char
    /// window painted up to twice its budget. It stays column-windowed.
    #[test]
    fn an_applied_wide_glyph_filter_stays_column_windowed() {
        let q = TextEditor::new("过滤".repeat(30).as_str(), false);
        let spans = filter_line_spans("", &q, " · 0 of 4 ", 50, false);
        let total: usize = spans.iter().map(|s| s.width()).sum();
        assert!(total <= 50, "the line fits the surface: {total}");
        let joined: String = spans.iter().map(|s| s.content.to_string()).collect();
        assert!(
            joined.ends_with(" · 0 of 4 "),
            "the counter survives: {joined}"
        );
        assert!(!joined.contains('▕'), "applied claims no caret: {joined}");
    }
}
