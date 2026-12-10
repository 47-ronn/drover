
//! The copy cursor's visible cell (wave 932, BACKLOG #41): the paint
//! reverses `copy_mode::cursor_cell` — the cursor's own glyph while it
//! fits the pane, the LAST paintable glyph when a search landed past the
//! cut. The old paint reversed the raw char and let `hslice_line` drop
//! the cell: `h/l` at the tail of a wide row moved a cursor nobody saw.

use super::*;

/// The index of the one span carrying REVERSED (the cursor cell).
fn reversed_span(line: &Line<'_>) -> Option<usize> {
    use ratatui::style::Modifier;
    line.spans
        .iter()
        .position(|s| s.style.add_modifier.contains(Modifier::REVERSED))
}

#[test]
fn the_painted_cell_parks_at_the_edge_of_a_wide_row() {
    // 100 CJK glyphs + ` err`: the match (char 101) paints at column
    // 202 — past the 148-column pane. The cell parks on glyph 73.
    let text = format!("{} err", "日".repeat(100));
    let line = styled_copy_line(&text, 0, Some(Pos { row: 0, col: 101 }), None, &[], 148);
    assert_eq!(reversed_span(&line), Some(73), "the parked edge glyph");
    // Mid-window the cell is the cursor's own glyph.
    let line = styled_copy_line(&text, 0, Some(Pos { row: 0, col: 5 }), None, &[], 148);
    assert_eq!(reversed_span(&line), Some(5));
    // A fitting (ASCII) row keeps the plain contract: the cell is the
    // cursor's char, even at the line's end.
    let line = styled_copy_line(
        "plain text",
        0,
        Some(Pos { row: 0, col: 9 }),
        None,
        &[],
        148,
    );
    assert_eq!(reversed_span(&line), Some(9));
    // Other rows are untouched by this row's cursor.
    let line = styled_copy_line(&text, 1, Some(Pos { row: 0, col: 5 }), None, &[], 148);
    assert_eq!(reversed_span(&line), None);
}
