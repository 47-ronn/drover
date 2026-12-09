//! Horizontal scroll (P1.4/P2 #9 dobór): long lines in the text modals
//! (task transcript, event journal) were clipped at the popup width with no
//! way to read the tail — a failed task's runner output, a journal line with
//! a long workflow name, a wrapped log. `clamp_h` keeps the offset inside
//! the last full screen; `window` returns the visible slice of a line at an
//! offset. Both speak DISPLAY COLUMNS (the wave-871 discipline, mirroring
//! `detail::hslice_line`): glyphs are 1 or 2 cells and a char-counted
//! window overtook the budget on wide text — the paint clipped mid-line,
//! the counter promised a fit, and the tail was unreachable. Whole glyphs
//! only, so multibyte never panics; empty past the end.
//!
//! All call sites (transcript modal, journal modal, envelope detail, the
//! screen crop, inbox previews) use the same two pure functions and the
//! same rule: lines SHORTER than the view are never cut — only the long
//! ones scroll, so headers and separators stay readable.

/// Clamp a horizontal offset (DISPLAY COLUMNS) so the view never scrolls
/// past the last full screen of the widest line. A line no wider than the
/// view fits with x = 0.
pub fn clamp_h(x: usize, line_w: usize, view_w: usize) -> usize {
    if view_w == 0 || line_w <= view_w {
        0
    } else {
        x.min(line_w - view_w)
    }
}

/// The visible window of `s` at display-column offset `x`, `w` columns
/// wide (the wave-871 discipline, mirroring `detail::hslice_line`): glyphs
/// are skipped and taken by their DISPLAY width — a glyph straddling
/// either edge is dropped, so the paint never exceeds the budget and
/// ←/→ (which step one column) land where the eye is. A char-counted
/// window overtook the budget on wide glyphs (CJK, emoji): the paint
/// clipped mid-line while the counter promised a fit, the clamp let the
/// offset overshoot the display tail, and chunks of the line were never
/// visible at any offset. Char-safe by construction (whole glyphs only).
pub fn window(s: &str, x: usize, w: usize) -> String {
    use unicode_width::UnicodeWidthChar;
    if w == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut consumed = 0usize; // display columns of the ORIGINAL line consumed
    for ch in s.chars() {
        let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
        if consumed + cw > x + w {
            break; // the glyph would cross the RIGHT edge
        }
        if consumed >= x {
            out.push(ch); // starts at/after the LEFT edge — in frame
        }
        consumed += cw;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_stays_before_the_last_full_screen() {
        assert_eq!(clamp_h(0, 100, 30), 0);
        assert_eq!(clamp_h(70, 100, 30), 70);
        assert_eq!(clamp_h(1000, 100, 30), 70, "no scroll past the end");
        assert_eq!(clamp_h(5, 100, 100), 0, "narrower than the view");
        assert_eq!(clamp_h(9, 30, 30), 0, "exactly a view fits");
        assert_eq!(clamp_h(0, 0, 30), 0, "empty line");
        assert_eq!(clamp_h(3, 50, 0), 0, "zero view");
    }

    #[test]
    fn window_skips_and_takes_by_char() {
        assert_eq!(window("abcdef", 2, 3), "cde");
        assert_eq!(window("abcdef", 0, 3), "abc");
        assert_eq!(window("abcdef", 4, 100), "ef", "past the end is shorter");
        assert_eq!(window("abcdef", 6, 3), "", "offset at the end is empty");
        assert_eq!(window("abcdef", 0, 0), "");
        assert_eq!(window("", 0, 3), "");
    }

    #[test]
    fn window_survives_multibyte_and_offsets_are_column_based() {
        assert_eq!(window("аг-1:-длиннаЯ", 4, 5), ":-дли");
        assert_eq!(window("→→→abc", 3, 3), "abc", "arrows are one cell each");
    }

    // --- the wave-871 discipline: the window speaks DISPLAY columns -------

    #[test]
    fn wide_glyphs_measure_two_cells_and_the_window_stays_in_budget() {
        // Four CJK glyphs = 8 display cells: a 4-cell window holds two
        // glyphs, not four — a char-counted window would paint all four
        // (8 cells) and let the popup clip the tail mid-line.
        assert_eq!(window("中文测试", 0, 4), "中文");
        assert_eq!(window("中文测试", 4, 4), "测试");
        assert_eq!(window("中文测试", 2, 4), "文测", "the offset skips columns");
    }

    #[test]
    fn a_glyph_straddling_an_edge_is_dropped() {
        // Left edge inside the first glyph (offset 1 of a 2-cell glyph):
        // the glyph is dropped — half a glyph is not a paintable truth.
        assert_eq!(window("日本語", 1, 5), "本語");
        // Right edge inside the last glyph (budget 3 holds 日 2 cells,
        // 本 would cross): dropped, the paint never exceeds the budget.
        assert_eq!(window("日本語", 0, 3), "日");
        // x=3, w=2 covers only glyph halves (right half of 本, left of
        // 語) — nothing paintable, the honest answer is empty.
        assert_eq!(window("日本語", 3, 2), "");
        assert_eq!(
            window("日本語", 4, 2),
            "語",
            "columns land where the eye is"
        );
    }

    #[test]
    fn ascii_windows_are_unchanged_by_the_column_discipline() {
        assert_eq!(window("abcdef", 2, 3), "cde");
        assert_eq!(window("хвост-маркер", 6, 6), "маркер");
    }

    #[test]
    fn the_clamped_max_offset_brings_the_wide_tail_into_frame() {
        // The live repro (the letter of w871): 88 CJK chars + an ASCII
        // marker = 180 display cells. A 134-cell view: the max column
        // offset must show the marker — a char-based clamp stopped at
        // (100 chars − 134) ≤ 0 and the marker was unreachable FOREVER.
        let line = format!("{}TAIL-marker", "中文测试".repeat(22));
        let line_w = unicode_width::UnicodeWidthStr::width(line.as_str());
        assert_eq!(line_w, 187, "88 CJK glyphs (176) + 11 ASCII cells");
        let x = clamp_h(usize::MAX, line_w, 134);
        assert_eq!(x, 53);
        let tail = window(&line, x, 134);
        assert!(
            tail.ends_with("TAIL-marker"),
            "the tail is in frame: {tail}"
        );
        assert!(
            unicode_width::UnicodeWidthStr::width(tail.as_str()) <= 134,
            "the paint never exceeds the budget: {}",
            unicode_width::UnicodeWidthStr::width(tail.as_str())
        );
    }
}
