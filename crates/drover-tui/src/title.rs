//! The outer terminal's title speaks (OSC 0) — herdr `ui.window_title`
//! (#2627): the tab bar carries the place you drive and the `!! N needs you`
//! shout, so the one loud words in the product reach you from ANOTHER tab,
//! where the in-app toast and the header badge cannot. Pure layer: compose,
//! sanitize, the change guard, the bytes; `ui::app` syncs once per tick and
//! `run`'s teardown restores a plain `drover` (a dead console must not keep
//! shouting in the tab bar).
//!
//! Byte contract (the OSC52 family law): the raw sequence always rides, and
//! inside tmux a passthrough-wrapped twin rides with it — modern tmux
//! forwards the raw title itself, locked-down tmuxes only forward the
//! wrapped copy (`allow-passthrough on`). The raw copy also sets the tmux
//! pane title, so tmux's own window list speaks the same words.

/// herdr `MAX_WINDOW_TITLE_CHARS`: a tab bar is narrow — a long agent name
/// or pane window must not eat it (chars, not bytes: CJK names count by
/// glyphs).
pub const MAX_TITLE_CHARS: usize = 200;

/// The restore word: what the title says after the console is gone.
pub const RESTORE: &str = "drover";

/// Strip anything that could break out of the OSC 0 sequence or spam the
/// terminal: control bytes (ESC, BEL, C1-ST — every control char), newlines
/// flattened to spaces, the cut at [`MAX_TITLE_CHARS`] by chars, trimmed.
/// Empty stays empty — [`osc0_bytes`] falls back to [`RESTORE`].
pub fn sanitize_title(text: &str) -> String {
    let flat: String = text
        .chars()
        .map(|ch| match ch {
            '\n' | '\r' | '\t' => ' ',
            _ => ch,
        })
        .filter(|ch| !ch.is_control())
        .take(MAX_TITLE_CHARS)
        .collect();
    flat.trim().to_string()
}

/// The place words for one tick: ON THE SCREEN VIEW the aimed agent IS the
/// place (the screen view is the agent's keyboard — who you drive), the
/// pane riding only when there are several to tell apart (a lone `bash` in
/// the title says nothing). On the list views the place is the view's own
/// word (`workflows` / `hosts`) — the operator standing on the board is not
/// driving anyone. A screen with an empty roster falls back to the view
/// word too (`screen`).
pub fn focus_word(
    view_word: &str,
    on_screen: bool,
    agent: &str,
    pane: Option<&str>,
    panes: usize,
) -> String {
    if !on_screen || agent.is_empty() {
        return view_word.to_string();
    }
    match pane.filter(|_| panes > 1) {
        Some(p) if !p.is_empty() => format!("{agent} · {p}"),
        _ => agent.to_string(),
    }
}

/// The title itself: the shout LEADS (a tab bar truncates the tail — the
/// alarm must survive, the same ranking as the header's critical tail) with
/// the fixed `!! N needs you` phrase the header, the toasts and the OSC 9
/// notification all speak.
pub fn compose(focus: &str, needs: usize) -> String {
    if needs > 0 {
        format!("!! {needs} needs you · {RESTORE} · {focus}")
    } else {
        format!("{RESTORE} · {focus}")
    }
}

/// Bytes for one title write: OSC 0 (`icon + window title`, the widest
/// support), sanitized, empty → [`RESTORE`] (a title slot is never left
/// holding a stale word — herdr `write_window_title`'s None arm). Inside
/// tmux the raw sequence AND the passthrough twin ride (the OSC52 family
/// law, see the module doc).
pub fn osc0_bytes(title: &str, tmux: bool) -> Vec<u8> {
    let safe = sanitize_title(title);
    let word = if safe.is_empty() {
        RESTORE
    } else {
        safe.as_str()
    };
    let seq = format!("\x1b]0;{word}\x07").into_bytes();
    if !tmux {
        return seq;
    }
    let mut bytes = seq.clone();
    bytes.extend_from_slice(&crate::notify::wrap_tmux_passthrough(&seq));
    bytes
}

/// The change guard: the title writes ONLY when the words moved. Every tick
/// recomputes (aim, panes, the shout) — the tab bar never flickers and the
/// terminal never eats a re-write storm for an unchanged string. The tmux
/// flag rides at construction (the env does not change under a running
/// console): every write carries the passthrough twin inside tmux, not just
/// the quit-path restore.
#[derive(Debug, Default)]
pub struct WinTitle {
    last: Option<String>,
    tmux: bool,
}

impl WinTitle {
    /// `tmux` = the console runs inside tmux (`TMUX` set) — `detect_caps_env`.
    pub fn new(tmux: bool) -> Self {
        Self { last: None, tmux }
    }

    /// `Some(bytes)` when the title changed (the first call always does).
    pub fn sync(&mut self, title: &str) -> Option<Vec<u8>> {
        if self.last.as_deref() == Some(title) {
            return None;
        }
        self.last = Some(title.to_string());
        Some(osc0_bytes(title, self.tmux))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // --- compose ---

    #[test]
    fn the_shout_leads_and_keeps_the_fixed_phrase() {
        assert_eq!(compose("kkk · sh", 2), "!! 2 needs you · drover · kkk · sh");
        assert_eq!(
            compose("workflows", 1),
            "!! 1 needs you · drover · workflows"
        );
    }

    #[test]
    fn calm_title_is_brand_then_place() {
        assert_eq!(compose("kkk", 0), "drover · kkk");
        assert_eq!(compose("hosts", 0), "drover · hosts");
    }

    // --- focus_word ---

    #[test]
    fn the_screen_speaks_the_agent_you_drive() {
        assert_eq!(focus_word("screen", true, "kkk", Some("bash"), 1), "kkk");
        assert_eq!(
            focus_word("screen", true, "kkk", Some("shell"), 3),
            "kkk · shell"
        );
    }

    #[test]
    fn the_pane_rides_only_when_several_and_named() {
        assert_eq!(focus_word("screen", true, "kkk", None, 2), "kkk");
        assert_eq!(focus_word("screen", true, "kkk", Some(""), 2), "kkk");
        assert_eq!(focus_word("screen", true, "kkk", Some("bash"), 0), "kkk");
    }

    #[test]
    fn the_list_views_speak_their_word_even_with_an_agent_aimed() {
        assert_eq!(
            focus_word("workflows", false, "kkk", Some("sh"), 3),
            "workflows"
        );
        assert_eq!(focus_word("hosts", false, "kkk", None, 1), "hosts");
    }

    #[test]
    fn no_agent_speaks_the_view_word() {
        assert_eq!(focus_word("screen", true, "", Some("bash"), 1), "screen");
        assert_eq!(focus_word("workflows", false, "", None, 0), "workflows");
    }

    // --- sanitize ---

    #[test]
    fn a_title_cannot_break_out_of_the_sequence() {
        let safe = sanitize_title("kkk\nsh\x1b]0;evil\x07\u{9c}x\t");
        assert_eq!(safe, "kkk sh]0;evilx");
        let bytes = osc0_bytes("a\x1b]0;evil\x07", false);
        let s = String::from_utf8(bytes).unwrap();
        assert_eq!(s.matches("\x1b]0;").count(), 1);
        assert_eq!(s.matches('\x07').count(), 1);
    }

    #[test]
    fn the_cap_counts_chars_not_bytes() {
        let long = "ё".repeat(MAX_TITLE_CHARS + 50);
        assert_eq!(sanitize_title(&long).chars().count(), MAX_TITLE_CHARS);
    }

    #[test]
    fn empty_sanitizes_to_the_restore_word_in_bytes() {
        assert_eq!(
            osc0_bytes("   \x1b\x07", false),
            b"\x1b]0;drover\x07".to_vec()
        );
    }

    // --- bytes ---

    #[test]
    fn osc0_raw_shape() {
        assert_eq!(
            osc0_bytes("drover · kkk", false),
            "\x1b]0;drover · kkk\x07".as_bytes().to_vec()
        );
    }

    #[test]
    fn osc0_inside_tmux_rides_raw_and_wrapped() {
        let bytes = osc0_bytes("hi", true);
        let s = String::from_utf8(bytes).unwrap();
        assert!(s.contains("\x1b]0;hi\x07"), "the raw copy rides: {s:?}");
        assert!(
            s.contains("\x1bPtmux;"),
            "the passthrough twin rides: {s:?}"
        );
        // ESC-doubling inside the wrapper (the OSC52 law).
        let wrapped = s.split("\x1bPtmux;").nth(1).unwrap();
        assert!(wrapped.contains("\x1b\x1b]0;hi\x07\x1b\\"));
    }

    // --- the guard ---

    #[test]
    fn the_title_writes_only_when_the_words_moved() {
        let mut t = WinTitle::default();
        let first = t.sync("drover · kkk");
        assert!(first.is_some(), "the first sync speaks");
        assert_eq!(
            first.unwrap(),
            "\x1b]0;drover · kkk\x07".as_bytes().to_vec()
        );
        assert!(
            t.sync("drover · kkk").is_none(),
            "the same words stay silent"
        );
        let moved = t.sync("!! 1 needs you · drover · kkk");
        assert!(moved.is_some(), "the shout speaks");
        assert!(t.sync("!! 1 needs you · drover · kkk").is_none());
        assert!(
            t.sync("drover · kkk").is_some(),
            "the shout clearing speaks"
        );
    }

    /// The twin is EVERY write's passenger, not just the quit-path restore
    /// (the live byte-proof caught the guard writing raw-only inside tmux:
    /// the outer terminal never saw the live title).
    #[test]
    fn every_guard_write_carries_the_tmux_twin() {
        let mut t = WinTitle::new(true);
        let bytes = t.sync("drover · kkk").expect("first sync speaks");
        let s = String::from_utf8(bytes).unwrap();
        assert!(s.contains("\x1b]0;drover · kkk\x07"), "raw first: {s:?}");
        assert!(s.contains("\x1bPtmux;"), "the twin rides: {s:?}");
        assert!(t.sync("drover · kkk").is_none(), "silent when unchanged");
        let s2 = String::from_utf8(t.sync("drover · hosts").unwrap()).unwrap();
        assert!(
            s2.contains("\x1bPtmux;"),
            "the twin rides every CHANGED write: {s2:?}"
        );
    }
}
