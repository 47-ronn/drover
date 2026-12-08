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
        .saturating_sub(prefix.chars().count())
        .saturating_sub(suffix.chars().count())
        // The ▕ glyph is a column of the painted line — budget it, or any
        // long query overflowed the surface by one column (the old byte
        // shrink hid this on cyrillic; the full-width window exposes it).
        .saturating_sub(usize::from(caret))
        .max(3);
    let (vis, off) = query.viewport(budget as u16);
    let off = off as usize;
    let mut spans = vec![Span::styled(
        prefix.to_string(),
        Style::new().fg(PAL.accent).bold(),
    )];
    if caret {
        spans.push(Span::raw(vis[..off].to_string()));
        spans.push(Span::styled("▕", Style::new().fg(PAL.accent).bold()));
        spans.push(Span::raw(vis[off..].to_string()));
    } else {
        spans.push(Span::raw(vis.clone()));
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
}
