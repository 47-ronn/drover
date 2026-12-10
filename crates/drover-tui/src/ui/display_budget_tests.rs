
use super::*;

/// Full-console draw (toasts are the LAST layer of render()).
fn draw(ui: &mut Ui, w: u16, h: u16) -> String {
    let backend = ratatui::backend::TestBackend::new(w, h);
    let mut term = ratatui::Terminal::new(backend).unwrap();
    term.draw(|f| render(f, &Board::default(), ui)).unwrap();
    let buf = term.backend().buffer();
    (0..h)
        .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

/// THE wave-873 toast pin (the last char-counted height joins the
/// column contract): a wide-glyph toast wraps TWICE the display rows
/// its char count claims, and the old char estimate clipped the box —
/// the tail row (the operator's next action) was invisible. The
/// estimate counts columns now: an unspaced 128-column toast paints
/// its third row IN FRAME.
#[test]
fn a_wide_glyph_toast_boxes_its_whole_wrap() {
    let (mut ui, _cap) = direct_mode_tests::ui_with_engine();
    // "!! w873 " (8 cols) + 58 CJK (116) + "TAIL" (4) = 128 columns,
    // 70 chars — the char estimate said 2 rows, the paint wants 3.
    toast(&mut ui, format!("!! w873 {}TAIL", "中".repeat(58)), true);
    let s = draw(&mut ui, 150, 44);
    // TAIL paints only if the box grew a third row: under the old
    // char estimate (70 chars → 2 rows) the tail row never painted.
    // (TestBackend interleaves spaces between wide glyphs.)
    assert!(
        s.contains("TAIL"),
        "the wide-glyph toast's tail row stays in frame (the box counts columns): {s}"
    );
}

/// THE wave-873 live find, pinned at the pure layer: `!! ` + a
/// 111-column name word + ` needs you — [2] then y` paints FOUR rows —
/// `!!` holds row 1 alone (the wide word hard-breaks after it, the
/// greedy boundary wastes the row) — and the div-ceil estimate said 3.
/// The counter ports the paint's own math: exact, not approximate.
#[test]
fn wrapped_rows_counts_the_greedy_word_boundaries_exactly() {
    let name = "测试工作流名字很长".repeat(6); // 54 glyphs = 108 cols
    let text = format!("!! {name}-r5 needs you — [2] then y"); // 137 cols
    assert_eq!(
        wrapped_rows(&text, 60),
        4,
        "greedy rows: !! | 30 glyphs | 24+r5+needs | you…y"
    );
    // The unspaced wide run hard-breaks at exact 60s: 130 cols → 3.
    assert_eq!(wrapped_rows(&format!("{}TAIL", "中".repeat(63)), 60), 3);
    // Plain ASCII under the limit is one row; empty is one row.
    assert_eq!(wrapped_rows("no pane to kill — ctrl+p starts one", 60), 1);
    assert_eq!(wrapped_rows("", 60), 1);
    // The div-ceil approximation lied exactly here (137/60 = 3 < 4).
    assert_ne!(text.chars().count().div_ceil(60), wrapped_rows(&text, 60));
}

/// The live find itself, at the render layer: `!! <111-col name>
/// needs you — [2] then y` — greedy wrap paints FOUR rows (`!!` holds
/// row 1 alone) and the box must admit all four: the operator's next
/// action (`then y`) is the LAST row. The char estimate said 2 rows,
/// the width div-ceil said 3 — both clipped it.
#[test]
fn the_needs_you_toasts_fourth_row_stays_in_frame() {
    let (mut ui, _cap) = direct_mode_tests::ui_with_engine();
    let name = "测试工作流名字很长".repeat(6);
    toast(
        &mut ui,
        format!("!! {name}-r5 needs you — [2] then y"),
        true,
    );
    let s = draw(&mut ui, 150, 44);
    assert!(
        s.contains("then y"),
        "the toast's LAST row (the operator's verb) stays in frame: {s}"
    );
}

/// The toast box still clamps to the body: a toast wider than the
/// whole terminal paints what fits, never panics.
#[test]
fn a_toast_wider_than_the_terminal_clamps_to_the_body() {
    let (mut ui, _cap) = direct_mode_tests::ui_with_engine();
    toast(&mut ui, "中".repeat(120), true); // 240 columns on a 150-wide terminal
    let s = draw(&mut ui, 150, 44);
    assert!(s.contains("中 中 中"), "the clamped toast paints: {s}");
}
