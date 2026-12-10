
use super::*;

#[test]
fn a_wide_glyph_cell_fits_its_column_budget_and_names_the_cut() {
    // Four CJK glyphs = 8 columns in a 5-column cell: the ellipsis is
    // budgeted, the paint never exceeds the budget (a char-counted
    // cut would have painted 8 columns into a 5-column row).
    let s = shorten("中文测试", 5);
    assert_eq!(s, "中文…", "two glyphs + the cut word: {s}");
    let w = unicode_width::UnicodeWidthStr::width(s.as_str());
    assert!(w <= 5, "the cell fits its budget: {w}");
    // A fitting cell rides whole — the cut names itself only on a cut.
    assert_eq!(shorten("中文", 5), "中文");
    // ASCII: the old contract byte for byte.
    assert_eq!(shorten("abcdefgh", 5), "abcd…");
    assert_eq!(shorten("abc", 5), "abc");
}
