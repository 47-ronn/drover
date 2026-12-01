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
    let w = (area.width as u32 * percent_w as u32 / 100).max(6) as u16;
    let h = (area.height as u32 * percent_h as u32 / 100).max(4) as u16;
    Rect {
        x: area.x + area.width.saturating_sub(w) / 2,
        y: area.y + area.height.saturating_sub(h) / 2,
        width: w.min(area.width),
        height: h.min(area.height),
    }
}
