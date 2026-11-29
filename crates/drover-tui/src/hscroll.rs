//! Horizontal scroll (P1.4/P2 #9 dobór): long lines in the text modals
//! (task transcript, event journal) were clipped at the popup width with no
//! way to read the tail — a failed task's runner output, a journal line with
//! a long workflow name, a wrapped log. `clamp_h` keeps the offset inside
//! the last full screen; `window` returns the visible slice of a line at an
//! offset, char-safe (multibyte never panics) and empty past the end.
//!
//! Both call sites (transcript modal, journal modal) use the same two pure
//! functions and the same rule: lines SHORTER than the view are never cut —
//! only the long ones scroll, so headers and separators stay readable.

/// Clamp a horizontal offset so the view never scrolls past the last full
/// screen of the widest line. A line no wider than the view fits with x = 0.
pub fn clamp_h(x: usize, line_w: usize, view_w: usize) -> usize {
    if view_w == 0 || line_w <= view_w {
        0
    } else {
        x.min(line_w - view_w)
    }
}

/// The visible window of `s` at horizontal offset `x`, `w` wide: skip `x`
/// chars, take `w`. Past the end the result is shorter (or empty) — nobody
/// pads with spaces. Char-based so multibyte text survives intact.
pub fn window(s: &str, x: usize, w: usize) -> String {
    if w == 0 || x >= s.chars().count() {
        return String::new();
    }
    s.chars().skip(x).take(w).collect()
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
    fn window_survives_multibyte_and_offsets_are_char_based() {
        assert_eq!(window("аг-1:-длиннаЯ", 4, 5), ":-дли");
        assert_eq!(window("→→→abc", 3, 3), "abc", "arrows are one char each");
    }
}
