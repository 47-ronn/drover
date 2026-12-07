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

use crate::copy_mode::{yankable, CopyState, Pos};

/// A selection gesture on the screen body: the anchor cell (button down)
/// and the cursor cell (where the pointer is now).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MouseSel {
    pub anchor: Pos,
    pub cursor: Pos,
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

/// Screen cell → buffer `Pos` for the pane box `screen` (borders included).
/// `first_row` is the buffer row painted at the box's top inner edge —
/// \[1] records it while slicing the viewport (`Hit::screen_first_row`), so
/// the mapping shares the render's one source of truth. The mapping is
/// geometric only: the left border maps onto column 0, the right
/// border/scrollbar one past the text — the routing clamps the result
/// against the buffer itself (`copy_mode::clamp_to`), so edges always land
/// ON the text, never outside it.
pub fn buffer_pos(screen: ratatui::prelude::Rect, col: u16, row: u16, first_row: usize) -> Pos {
    let inner_col = col.saturating_sub(screen.x.saturating_add(1));
    let inner_row = row.saturating_sub(screen.y.saturating_add(1));
    Pos {
        row: first_row + inner_row as usize,
        col: inner_col as usize,
    }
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
        // Top-left inner cell with the viewport starting at buffer row 100.
        assert_eq!(
            buffer_pos(screen, 31, 6, 100),
            Pos { row: 100, col: 0 },
            "the first inner cell is the viewport's first buffer row"
        );
        // A cell deeper in the box rides both offsets.
        assert_eq!(buffer_pos(screen, 35, 9, 100), Pos { row: 103, col: 4 });
        // Border cells map to the nearest inner edge; the routing clamps
        // the whole Pos against the buffer (clamp_to), so a border click
        // selects ON the text: left border = first column.
        assert_eq!(
            buffer_pos(screen, 30, 9, 0).col,
            0,
            "the left border counts as the first column"
        );
        assert_eq!(
            buffer_pos(screen, 89, 9, 0).col,
            58,
            "the scrollbar/border column maps past the text; clamp_to brings it onto the last char"
        );
    }

    #[test]
    fn a_just_click_is_not_a_drag() {
        let p = Pos { row: 3, col: 7 };
        let click = MouseSel {
            anchor: p,
            cursor: p,
        };
        assert!(
            !click.is_drag(),
            "release on the anchor = a click, not a selection"
        );
        let drag = MouseSel {
            anchor: p,
            cursor: Pos { row: 5, col: 2 },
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
        };
        assert_eq!(fwd.yank_text(&ls), Some("beta\ngamma".into()));
        // Backward drag (the pointer went up): the same text, normalized.
        let back = MouseSel {
            anchor: fwd.cursor,
            cursor: fwd.anchor,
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
        };
        assert_eq!(sel.yank_text(&ls), Some("\n".into()));
        // Empty text stays honest: nothing to copy.
        assert_eq!(sel.yank_text(&[]), None);
    }
}
