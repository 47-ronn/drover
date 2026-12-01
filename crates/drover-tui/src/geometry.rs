//! Popup geometry for the modal layer. The AREA these take is the
//! frame's body (the pane minus the header/footer) — on the standard
//! e2e pane (92×42; tmux clamps detached sessions to the attached
//! server's size, see plan.md's Константы стенда) that is 92×40.
//! PERCENT helpers scale against that base (fine for elastic popups);
//! FIXED-CONTENT popups must use [`centered_abs`] — percents silently
//! overflowed the border (the wave-86 live find: F4 at 18% height was
//! 8 rows for 11 content rows).

use ratatui::layout::Rect;

/// Like [`centered`], but the SIZE is absolute (content-fixed popups):
/// centered in the area, clamped to fit.
pub(crate) fn centered_abs(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width).max(6);
    let h = h.min(area.height).max(4);
    Rect {
        x: area.x + area.width.saturating_sub(w) / 2,
        y: area.y + area.height.saturating_sub(h) / 2,
        width: w,
        height: h,
    }
}

/// Herdr's popup geometry: centered, ≥6×4.
pub(crate) fn centered(area: Rect, percent_w: u16, percent_h: u16) -> Rect {
    let w = (u32::from(area.width) * u32::from(percent_w) / 100).max(6) as u16;
    let h = (u32::from(area.height) * u32::from(percent_h) / 100).max(4) as u16;
    Rect {
        x: area.x + area.width.saturating_sub(w) / 2,
        y: area.y + area.height.saturating_sub(h) / 2,
        width: w.min(area.width),
        height: h.min(area.height),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centered_clamps_to_the_area_and_never_below_6x4() {
        let area = Rect::new(0, 0, 40, 12);
        let p = centered(area, 92, 88); // 92% of 40 = 36 wide, 88% of 12 = 10
        assert_eq!(p.width, 36);
        assert_eq!(p.height, 10);
        assert_eq!(p.x, 2, "centered horizontally");
        assert_eq!(p.y, 1, "centered vertically");
        // A tiny area: the minimums hold (≥6×4), never over the area.
        let p = centered(Rect::new(0, 0, 8, 6), 92, 88);
        assert_eq!((p.width, p.height), (7, 5));
        let p = centered(Rect::new(0, 0, 4, 3), 92, 88);
        assert_eq!(p.width, 4, "clamped to the area width");
        assert_eq!(p.height, 3, "clamped to the area height");
    }

    #[test]
    fn centered_abs_takes_absolute_sizes_and_clamps() {
        let area = Rect::new(0, 0, 92, 42);
        let p = centered_abs(area, 62, 16);
        assert_eq!((p.width, p.height), (62, 16));
        assert_eq!(p.x, 15, "centered horizontally");
        // Requesting more than the area has: clamped, never negative.
        let p = centered_abs(Rect::new(0, 0, 50, 10), 62, 14);
        assert_eq!(p.width, 50);
        assert_eq!(p.height, 10);
    }
}
