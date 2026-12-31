//! Mouse drag selection on the agent's screen (\[1]).
//!
//! drover captures the mouse (wheel, clicks), so the outer terminal's
//! native selection is swallowed — until now a drag did literally nothing.
//! herdr's answer is a first-class mouse selection with `copy_on_select`
//! as its documented default; this module is drover's honest core of it:
//! press → drag → release selects, release yanks via OSC52, a just-click
//! selects nothing, and any key press or agent/pane switch clears the
//! gesture — the keyboard takes the screen back.
//!
//! Selection rides the pane's screen buffer as `Pos` — the same currency
//! copy_mode's selection uses — so it survives wheel scrolling and reuses
//! one slice path (`yankable`) with copy_mode's `y`: same text, same
//! char-boundary safety, same toast. Known simplification, shared with
//! copy_mode's own cursor: wrapped rows (`Wrap`) paint several screen rows
//! while the mapping is one buffer row per screen row.
//!
//! The gesture completes like herdr's: a double-click selects the WORD
//! under the cell (and the drag that follows extends by whole words),
//! and a drag held at the pane's top/bottom edge walks the buffer
//! (`Gestures.drag_edge` + the idle tick — mouse events only arrive on
//! movement, so a HELD edge must be fed by the tick, herdr
//! selection_autoscroll).

use crate::copy_mode::{clamp_to, yankable, CopyState, Pos};

/// A selection gesture on the screen body: the anchor cell (button down)
/// and the cursor cell (where the pointer is now). `word` marks a
/// double-click gesture: the drag extends by WHOLE WORDS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MouseSel {
    pub anchor: Pos,
    pub cursor: Pos,
    pub word: bool,
    /// The pointer MOVED since the press, even when the clamped cells
    /// collapsed back onto one point (an empty row's `max_col` is 0 — a
    /// drag over empty space clamps anchor and cursor onto the same cell,
    /// and `is_drag()` can no longer tell it from a just-click). The
    /// release needs the distinction: a just-click is silent, a moved
    /// pointer that yanked nothing must speak the refusal (the 839 law:
    /// an advertised gesture never swallows).
    pub moved: bool,
}

impl MouseSel {
    /// The gesture is real once the pointer left the anchor cell; a
    /// release on the anchor is a just-click — a terminal treats that as
    /// "no selection", so drover must not yank a single glyph (and the
    /// pane strip / sidebar clicks must stay what they were).
    pub fn is_drag(&self) -> bool {
        self.anchor != self.cursor
    }

    /// The same currency copy_mode yanks and renders: a charwise selection
    /// CopyState (linewise is a copy-mode key, not a mouse gesture).
    pub fn as_copy(&self) -> CopyState {
        CopyState {
            cursor: self.cursor,
            anchor: Some(self.anchor),
            linewise: false,
        }
    }

    /// The text the gesture covers — identical semantics to copy_mode's
    /// `y` (same slicing, clamps, blank-line rule). `None` on empty text.
    pub fn yank_text(&self, lines: &[String]) -> Option<String> {
        yankable(&self.as_copy(), lines)
    }
}

/// Double-click detection + the edge-hold of a live drag — one struct so
/// `Ui` carries a single constructor line (the `Hit::default` precedent).
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Gestures {
    /// The last press on the pane body: a second press on the SAME cell
    /// within the window is a double-click — the word gesture.
    pub last_press: Option<PanePress>,
    /// The pane edge a live drag is held at (`edge_zone`): the idle tick
    /// walks the buffer while it is set. Cleared by the release, any key
    /// press, and every agent/pane switch.
    pub drag_edge: Option<i32>,
    /// A scrollbar-thumb grab: the pointer's row offset WITHIN the thumb
    /// (the finger's place, so the scrub doesn't jerk to the pointer). The
    /// drag scrubs the reading place to the thumb's carried row; the
    /// release, any key press and every agent/pane switch drop it.
    pub thumb_grab: Option<usize>,
}

/// A press on the pane body, for double-click detection.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PanePress {
    pub col: u16,
    pub row: u16,
    pub at: std::time::Instant,
}

/// herdr's double-click window (`is_double_click_for`).
const DOUBLE_CLICK_MS: u64 = 350;

impl PanePress {
    /// The same cell, again, inside the window.
    pub fn is_double_click_for(&self, col: u16, row: u16, now: std::time::Instant) -> bool {
        self.col == col
            && self.row == row
            && now.duration_since(self.at).as_millis() as u64 <= DOUBLE_CLICK_MS
    }
}

/// The cursor cell a drag event lands on. A plain drag uses the raw
/// clamped cell; a word gesture drags WHOLE WORDS (herdr
/// `drag_word_selection`): forward of the anchor the word END under the
/// pointer, backward its word START. A pointer on whitespace keeps the
/// raw cell — the honest boundary of the gesture stays where it is.
pub(crate) fn drag_cursor(sel: &MouseSel, lines: &[String], raw: Pos) -> Pos {
    let clamped = clamp_to(lines, raw);
    if !sel.word {
        return clamped;
    }
    let (row, col) = (clamped.row, clamped.col);
    let span = crate::copy_mode::word_span(lines, row, col);
    if clamped >= sel.anchor {
        span.map_or(clamped, |(_, we)| Pos { row, col: we })
    } else {
        span.map_or(clamped, |(ws, _)| Pos { row, col: ws })
    }
}

/// The autoscroll zone while a drag is live: `+1` = the pointer holds the
/// pane's top edge (walk back in time), `-1` = the bottom edge (toward
/// live). The border row AND its first inner row count — a flick along
/// the frame should not have to aim at one exact row.
pub(crate) fn edge_zone(screen: ratatui::prelude::Rect, row: u16) -> Option<i32> {
    if screen.height < 4 {
        return None; // a tiny box has overlapping zones — no autoscroll
    }
    let top = screen.y + 1;
    let bottom = screen.y + screen.height - 2;
    if row <= top {
        Some(1)
    } else if row >= bottom {
        Some(-1)
    } else {
        None
    }
}

/// Screen cell → buffer `Pos` for the pane box `screen` (borders included).
/// `first_row` is the buffer row painted at the box's top inner edge —
/// \[1] records it while slicing the viewport (`Hit::screen_first_row`), so
/// the mapping shares the render's one source of truth. The mapping is
/// geometric only: the left border maps onto column 0, the right
/// border/scrollbar one past the text — the routing clamps the result
/// against the buffer itself (`copy_mode::clamp_to`), so edges always land
/// ON the text, never outside it.
pub fn buffer_pos(
    screen: ratatui::prelude::Rect,
    col: u16,
    row: u16,
    first_row: usize,
    lines: &[String],
) -> Pos {
    let inner_col = col.saturating_sub(screen.x.saturating_add(1)) as usize;
    let buffer_row = first_row + row.saturating_sub(screen.y.saturating_add(1)) as usize;
    let line = lines.get(buffer_row).map(String::as_str).unwrap_or("");
    Pos {
        row: buffer_row,
        col: char_at_column(line, inner_col),
    }
}

/// The char whose glyph cell holds display column `col` — the mouse speaks
/// DISPLAY columns (wave 933, the 871 discipline in the gesture layer; found
/// beside #41 in wave 932's live pass). The old naive map returned the CHAR
/// of the same index: on a wide row a glyph is 2 cells, so a click/drag at
/// column C pointed at char C — a cell painted near twice as far right as
/// the pointer; the highlight covered cells the drag never touched and the
/// yank grabbed text outside it. A click inside a wide glyph is that glyph's
/// char; past the line's width it is the char length (the append position —
/// callers clamp to the line); on a fitting row char == column (unchanged).
pub fn char_at_column(line: &str, col: usize) -> usize {
    use unicode_width::UnicodeWidthChar;
    let mut taken = 0usize;
    for (i, ch) in line.chars().enumerate() {
        let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
        if taken + cw > col {
            return i;
        }
        taken += cw;
    }
    line.chars().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: u16, y: u16, w: u16, h: u16) -> ratatui::prelude::Rect {
        ratatui::prelude::Rect::new(x, y, w, h)
    }

    fn lines(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn buffer_pos_maps_the_box_with_borders_and_scroll_offset() {
        // The box sits at (30, 5), 60×20: inner origin is (31, 6).
        let screen = rect(30, 5, 60, 20);
        // Buffer row 103 carries the line; the viewport starts at row 100.
        let mut ls = vec![String::new(); 103];
        ls.push("hello world".to_string());
        // Top-left inner cell with the viewport starting at buffer row 100.
        assert_eq!(
            buffer_pos(screen, 31, 6, 100, &ls),
            Pos { row: 100, col: 0 },
            "the first inner cell is the viewport's first buffer row"
        );
        // A cell deeper in the box rides both offsets.
        assert_eq!(
            buffer_pos(screen, 35, 9, 100, &ls),
            Pos { row: 103, col: 4 }
        );
        // Border cells map to the nearest inner edge; the routing clamps
        // the whole Pos against the buffer (clamp_to), so a border click
        // selects ON the text: left border = first column.
        assert_eq!(
            buffer_pos(screen, 30, 9, 100, &ls).col,
            0,
            "the left border counts as the first column"
        );
        assert_eq!(
            buffer_pos(screen, 89, 9, 100, &ls).col,
            11,
            "the scrollbar/border column maps past the text (the append position); clamp_to brings it onto the last char"
        );
    }

    // --- the mouse speaks display columns (wave 933, beside #41) ----------

    /// THE wave-933 pin: a click maps to the GLYPH under the pointer, not to
    /// the char of the same index. On a CJK row a glyph is 2 cells — the old
    /// naive map pointed a click at column 6 onto char 6 (painted at column
    /// 12): the highlight ran ~twice as far right as the drag and the yank
    /// grabbed text the pointer never touched.
    #[test]
    fn a_click_maps_the_glyph_cell_under_the_pointer() {
        // Four CJK glyphs = 8 cells, then " end" (ASCII): columns 8+.
        let wide = format!("{} end", "日".repeat(4));
        let ls = lines(&[wide.as_str()]);
        // Column 0 and its right half — both inside glyph 0.
        assert_eq!(char_at_column(&ls[0], 0), 0);
        assert_eq!(char_at_column(&ls[0], 1), 0, "the wide glyph's right half");
        // Column 2 is glyph 1; column 7 is glyph 3's right half.
        assert_eq!(char_at_column(&ls[0], 2), 1);
        assert_eq!(char_at_column(&ls[0], 7), 3);
        // The ASCII tail: column 8 is the space (char 4), column 9 the 'e'.
        assert_eq!(char_at_column(&ls[0], 8), 4);
        assert_eq!(char_at_column(&ls[0], 9), 5);
        // Past the line's width → the append position (callers clamp).
        assert_eq!(char_at_column(&ls[0], 99), 8, "4 glyphs + ` end` = 8 chars");
        // A fitting ASCII row keeps char == column (the old contract).
        assert_eq!(char_at_column("plain", 3), 3);
        assert_eq!(char_at_column("", 0), 0, "the empty row's floor");
        // buffer_pos carries the map: a click at inner column 6 of the wide
        // row lands on glyph 3 (the cell the pointer was on). Row 6 is the
        // box's first inner row — the wide line is buffer row 0.
        let screen = rect(30, 5, 60, 20);
        assert_eq!(
            buffer_pos(screen, 37, 6, 0, &ls),
            Pos { row: 0, col: 3 },
            "inner column 6 = the left half of glyph 3"
        );
        // A drag plants anchor and cursor on the cells under its ends: the
        // release yank reads exactly the glyphs the drag crossed.
        let a = buffer_pos(screen, 31, 6, 0, &ls); // inner col 0 → glyph 0
        let b = buffer_pos(screen, 34, 6, 0, &ls); // inner col 3 → glyph 1
        assert_eq!((a.col, b.col), (0, 1), "columns 0..=3 hold glyphs 0 and 1");
    }

    #[test]
    fn a_just_click_is_not_a_drag() {
        let p = Pos { row: 3, col: 7 };
        let click = MouseSel {
            anchor: p,
            cursor: p,
            word: false,
            moved: false,
        };
        assert!(
            !click.is_drag(),
            "release on the anchor = a click, not a selection"
        );
        let drag = MouseSel {
            anchor: p,
            cursor: Pos { row: 5, col: 2 },
            word: false,
            moved: false,
        };
        assert!(drag.is_drag(), "any cell change makes the gesture a drag");
    }

    #[test]
    fn yank_text_reads_rows_between_anchor_and_cursor_in_both_directions() {
        let ls = lines(&["alpha beta", "gamma delta", "epsilon zeta"]);
        // Forward: anchor (0,6) → cursor (1,4): "beta\ngamma"
        let fwd = MouseSel {
            anchor: Pos { row: 0, col: 6 },
            cursor: Pos { row: 1, col: 4 },
            word: false,
            moved: false,
        };
        assert_eq!(fwd.yank_text(&ls), Some("beta\ngamma".into()));
        // Backward drag (the pointer went up): the same text, normalized.
        let back = MouseSel {
            anchor: fwd.cursor,
            cursor: fwd.anchor,
            word: false,
            moved: false,
        };
        assert_eq!(
            back.yank_text(&ls),
            fwd.yank_text(&ls),
            "selection direction must not change what is copied"
        );
    }

    #[test]
    fn yank_over_blank_rows_says_what_copy_mode_says() {
        let ls = lines(&["prompt$ ", ""]);
        // A charwise drag over blank rows yanks the newline — the same
        // truth as copy_mode's `y` over the same range (the single-cell
        // click never reaches here: the routing refuses is_drag == false).
        let sel = MouseSel {
            anchor: Pos { row: 0, col: 8 },
            cursor: Pos { row: 1, col: 0 },
            word: false,
            moved: false,
        };
        assert_eq!(sel.yank_text(&ls), Some("\n".into()));
        // Empty text stays honest: nothing to copy.
        assert_eq!(sel.yank_text(&[]), None);
    }

    // === the gesture completes (herdr parity, BACKLOG #30) =================

    #[test]
    fn a_double_click_inside_the_window_is_detected() {
        let press = PanePress {
            col: 30,
            row: 5,
            at: std::time::Instant::now(),
        };
        assert!(
            press.is_double_click_for(30, 5, std::time::Instant::now()),
            "same cell again within the window = a double-click"
        );
        assert!(
            !press.is_double_click_for(31, 5, std::time::Instant::now()),
            "a different cell is a new gesture, not a double-click"
        );
        let old = PanePress {
            col: 30,
            row: 5,
            at: std::time::Instant::now() - std::time::Duration::from_millis(400),
        };
        assert!(
            !old.is_double_click_for(30, 5, std::time::Instant::now()),
            "past the window: two slow clicks are just two clicks"
        );
    }

    #[test]
    fn a_plain_drag_keeps_the_raw_cell() {
        let ls = lines(&["alpha beta", "gamma delta"]);
        let sel = MouseSel {
            anchor: Pos { row: 0, col: 0 },
            cursor: Pos { row: 0, col: 0 },
            word: false,
            moved: false,
        };
        // (1,2) lands inside "gamma" — a plain drag stops exactly there.
        assert_eq!(
            drag_cursor(&sel, &ls, Pos { row: 1, col: 2 }),
            Pos { row: 1, col: 2 }
        );
    }

    #[test]
    fn a_word_drag_extends_by_whole_words() {
        let ls = lines(&["alpha beta", "gamma delta"]);
        let word_sel = |anchor: Pos| MouseSel {
            anchor,
            cursor: anchor,
            word: true,
            moved: false,
        };
        // Forward: the pointer inside "gamma" grows the cursor to gamma's
        // END — the drag takes whole words, not chars.
        assert_eq!(
            drag_cursor(
                &word_sel(Pos { row: 0, col: 6 }),
                &ls,
                Pos { row: 1, col: 2 }
            ),
            Pos { row: 1, col: 4 },
            "forward of the anchor = the word end under the pointer"
        );
        // Backward: the pointer inside "alpha"'s tail starts the cursor at
        // alpha's FIRST char — the covered range stays word-aligned.
        assert_eq!(
            drag_cursor(
                &word_sel(Pos { row: 1, col: 2 }),
                &ls,
                Pos { row: 0, col: 3 }
            ),
            Pos { row: 0, col: 0 },
            "backward of the anchor = the word start under the pointer"
        );
        // Whitespace under the pointer keeps the raw cell.
        assert_eq!(
            drag_cursor(
                &word_sel(Pos { row: 0, col: 0 }),
                &ls,
                Pos { row: 0, col: 5 }
            ),
            Pos { row: 0, col: 5 },
            "the space between the words is an honest boundary"
        );
    }

    #[test]
    fn edge_zones_are_the_frame_plus_one_inner_row() {
        // The pane box at (26, 1), 118×36: top edge rows ≤ 2, bottom ≥ 35.
        let screen = rect(26, 1, 118, 36);
        assert_eq!(edge_zone(screen, screen.y), Some(1), "the top border");
        assert_eq!(
            edge_zone(screen, screen.y + 1),
            Some(1),
            "the first inner row"
        );
        assert_eq!(
            edge_zone(screen, screen.y + screen.height - 2),
            Some(-1),
            "the last inner row"
        );
        assert_eq!(
            edge_zone(screen, screen.y + screen.height - 1),
            Some(-1),
            "the bottom border"
        );
        assert_eq!(
            edge_zone(screen, 15),
            None,
            "the middle of the pane is not an edge"
        );
        // A tiny box has overlapping zones — no autoscroll there.
        assert_eq!(edge_zone(rect(0, 0, 10, 3), 1), None);
    }
}
