//! Terminal notifications (P1.3): OSC 9 / BEL on NEEDS YOU transitions.
//!
//! The compozy/herdr lesson: a workflow parked on a human must not be quiet.
//! The in-app toast lives 5 s and the header badge is easy to miss while you
//! watch a pane on another machine — a *terminal* notification reaches you
//! wherever you are. This module is the pure decision layer; `ui::note_changes`
//! emits.
//!
//! Policy (herdr `notification_policy` + backlog P1.3):
//! - only on the *transition* into `needs_human`, once per transition — a
//!   `needs_human:reason` change while parked is NOT a new transition;
//! - `[ui] notify = "osc9" | "bell" | "off"` in `<config-dir>/config.toml`,
//!   default `osc9`; unknown/missing → `osc9`;
//! - `osc9`: OSC 9 `\x1b]9;<msg>\x1b\\` when the terminal looks like it
//!   supports it (ghostty / iTerm2 / `WezTerm` / kitty), otherwise **BEL**
//!   (`\x07`) fallback; inside tmux the OSC 9 is wrapped in tmux passthrough;
//! - `bell`: always BEL; `off`: nothing.

use std::path::Path;

/// What to emit on a NEEDS YOU transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NotifyMode {
    /// OSC 9 desktop notification where supported, BEL fallback. (default)
    #[default]
    Osc9,
    /// Terminal bell only.
    Bell,
    /// Nothing.
    Off,
}

impl NotifyMode {
    /// Parse a config value; unknown → `None` (caller uses the default).
    pub fn parse(s: &str) -> Option<NotifyMode> {
        match s.trim().to_ascii_lowercase().as_str() {
            "osc9" => Some(NotifyMode::Osc9),
            "bell" => Some(NotifyMode::Bell),
            "off" => Some(NotifyMode::Off),
            _ => None,
        }
    }

    /// `[ui] notify` from `<config_dir>/config.toml`; missing file, missing
    /// key, invalid TOML or unknown value → `Osc9` (with a warning).
    /// Delegates to the full `UiConfig` loader (P3 #11) so there is exactly
    /// one place that reads config.toml. (The console itself resolves the
    /// file once in `UiConfig::load`; this stays for the tests.)
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn load(config_dir: &Path) -> NotifyMode {
        let cfg = drover_core::config::UiConfig::load(config_dir, None, None);
        let mode = NotifyMode::parse(&cfg.notify).unwrap_or_default();
        if cfg.notify != "osc9" && mode == NotifyMode::Osc9 {
            tracing::warn!(
                "drover: unknown [ui] notify {:?} in {}; using osc9",
                cfg.notify,
                cfg.path
                    .as_deref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default()
            );
        }
        mode
    }
}

/// Pure: `[ui] notify` out of a config.toml body. `None` = absent/invalid.
#[cfg_attr(not(test), allow(dead_code))]
pub fn notify_from_config(text: &str) -> Option<NotifyMode> {
    let value: toml::Value = toml::from_str(text).ok()?;
    let raw = value.get("ui")?.get("notify")?.as_str()?;
    NotifyMode::parse(raw)
}

// === terminal capabilities ===============================================

/// BEL byte (`\x07`).
pub const BEL: u8 = 0x07;

/// What the terminal in front of us can do (heuristic, herdr `detect_backend`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TermCaps {
    /// Looks like OSC 9 notifications are understood
    /// (ghostty / iTerm2 / `WezTerm` / kitty). Inside tmux alone this is NOT
    /// set — the outer terminal is unknown → BEL fallback.
    pub osc9: bool,
    /// Inside tmux: wrap OSC 9 in tmux passthrough.
    pub tmux: bool,
}

/// Pure terminal sniffing. `kitty_window_id` = `KITTY_WINDOW_ID`, `tmux` =
/// `TMUX` present.
pub fn detect_caps(
    term_program: Option<&str>,
    term: Option<&str>,
    kitty_window_id: Option<&str>,
    tmux: bool,
) -> TermCaps {
    let term_program = term_program.unwrap_or("");
    let term = term.unwrap_or("");
    let osc9 = match term_program {
        "ghostty" | "iTerm.app" | "WezTerm" => true,
        _ => {
            kitty_window_id.is_some_and(|k| !k.is_empty())
                || matches!(term, "xterm-ghostty" | "xterm-kitty")
                || term.contains("wezterm")
        }
    };
    TermCaps { osc9, tmux }
}

/// `detect_caps` from the process environment.
pub fn detect_caps_env() -> TermCaps {
    let env = |k: &str| std::env::var(k).ok();
    let term_program = env("TERM_PROGRAM");
    let term = env("TERM");
    let kitty = env("KITTY_WINDOW_ID");
    let tmux = env("TMUX").is_some_and(|v| !v.is_empty());
    detect_caps(
        term_program.as_deref(),
        term.as_deref(),
        kitty.as_deref(),
        tmux,
    )
}

// === sequences ============================================================

/// OSC 9 notification, ST-terminated; message sanitized. `\x1b]9;msg\x1b\\`.
pub fn osc9_sequence(message: &str) -> Vec<u8> {
    format!("\x1b]9;{}\x1b\\", sanitize(message)).into_bytes()
}

/// herdr `wrap_tmux_passthrough`: `\x1bPtmux;` + ESC-doubled seq + `\x1b\\`.
pub fn wrap_tmux_passthrough(seq: &[u8]) -> Vec<u8> {
    let mut wrapped = Vec::with_capacity(seq.len() + 16);
    wrapped.extend_from_slice(b"\x1bPtmux;");
    for &byte in seq {
        if byte == 0x1b {
            wrapped.push(0x1b);
        }
        wrapped.push(byte);
    }
    wrapped.extend_from_slice(b"\x1b\\");
    wrapped
}

/// Strip anything that could break out of the sequence or spam the terminal:
/// ESC, BEL, ST; newlines/tabs → space.
pub fn sanitize(text: &str) -> String {
    text.chars()
        .filter(|ch| *ch != '\u{1b}' && *ch != '\u{7}' && *ch != '\u{9c}')
        .map(|ch| match ch {
            '\n' | '\r' | '\t' => ' ',
            _ => ch,
        })
        .collect()
}

/// Bytes to write for one notification. Empty = emit nothing.
pub fn notification_bytes(mode: NotifyMode, caps: TermCaps, message: &str) -> Vec<u8> {
    match mode {
        NotifyMode::Off => Vec::new(),
        NotifyMode::Bell => vec![BEL],
        NotifyMode::Osc9 => {
            if caps.osc9 {
                let seq = osc9_sequence(message);
                if caps.tmux {
                    wrap_tmux_passthrough(&seq)
                } else {
                    seq
                }
            } else {
                vec![BEL] // BEL fallback on terminals without OSC 9
            }
        }
    }
}

// === NEEDS YOU transitions (pure decision) ===============================
//
// The decision itself (the edge, once-per-transition, re-park-is-news,
// first-snapshot-seeds) moved to `drover_core::needs_you` — one
// detector, two fronts: the console turns an edge into OSC 9/BEL
// bytes, the app turns one into a desktop notification. What stays
// here is the console's channel vocabulary and the envelope toasts.

/// Char-safe truncation for a toast: one line (newlines flatten), the
/// ellipsis marks the cut.
fn truncate_for_toast(s: &str, max: usize) -> String {
    let one_line = s.replace('\n', " ");
    if one_line.chars().count() <= max {
        return one_line;
    }
    let cut: String = one_line.chars().take(max).collect();
    format!("{cut}…")
}

/// The FAILED sentence — one spelling for both failure mouths (the
/// transition arm and the born-dead arm, the 978 law): the verdict, then
/// the hand's path WITH its place (the 983 grammar — M is a list-view
/// verb, on \[1\] it types into the agent's pane, so the place rides
/// first).
fn failed_words(to: &str) -> String {
    format!("mail → {to} FAILED — [2] then M then R to resend")
}

pub fn envelope_transitions(
    prev: &std::collections::HashMap<String, String>,
    cur: &[drover_core::envelope::Envelope],
    quiet_failed: &[String],
    first_snapshot: bool,
) -> (
    Vec<(String, bool)>,
    std::collections::HashMap<String, String>,
) {
    let mut now = prev.clone();
    let mut events = Vec::new();
    for e in cur {
        let Some(p) = prev.get(&e.id) else {
            now.insert(e.id.clone(), e.state.clone());
            // The FIRST snapshot seeds silently — boot history is not
            // news (the console joining a room must not re-tell every
            // old letter). While WATCHING, though, a letter that arrives
            // already dead is news: the CLI twin queued it, and a
            // roster-provable refusal (send-only) dies within the SAME
            // tick — the console's first sighting is the verdict, and
            // the operator who sent it is waiting for exactly that
            // word. The quiet set filters first (an id can only join it
            // by a press this console made, and a never-seen letter
            // cannot have been withdrawn — belt and braces anyway).
            if !first_snapshot && e.state == "failed" && !quiet_failed.contains(&e.id) {
                events.push((failed_words(&e.to_agent), true));
            }
            continue;
        };
        if *p == e.state {
            continue;
        }
        now.insert(e.id.clone(), e.state.clone());
        match e.state.as_str() {
            "delivered" => events.push((
                // The topic rides: with several messages in flight the
                // operator knows WHICH landed (parity with the replied head).
                format!("mail → {} delivered — {}", e.to_agent, e.topic),
                false,
            )),
            "replied" => {
                // The head of the answer rides in the toast: the operator
                // decides whether to open M without opening M. The hint
                // names the DOOR's place (the 983 grammar, the FAILED
                // pointer's law): M is a list-view verb — on [1] the key
                // types into the agent's pane, so a placeless "M to read"
                // advised a hand that does not exist where the operator
                // stands.
                let head = e
                    .reply
                    .as_deref()
                    .map(str::trim)
                    .filter(|r| !r.is_empty())
                    .map_or_else(
                        || "[2] then M to read".into(),
                        |r| truncate_for_toast(r, 48),
                    );
                events.push((format!("mail → {} replied — {head}", e.to_agent), false));
            }
            "failed" if quiet_failed.contains(&e.id) => {
                // The operator's OWN withdraw lands here as the board
                // catching up (the press already spoke its verdict, and
                // `locally_failed_mail` holds the id until the row
                // agrees). Stale reads cannot rewind this: a publish
                // between press and tick still shows `queued`, the map
                // follows the board — the quiet set, not the map, is
                // what keeps the recall silent (the 961 live ghost).
            }
            "failed" => events.push((
                // The signpost rides the loud words (the needs-you toast's
                // grammar, "[2] then n·y"): the bell brings the operator
                // back — desktop notifications sit in the notification
                // centre long after the toast died, so the words name the
                // hand. The builder is shared with the born-dead arm (the
                // 978 law — one spelling, every mouth).
                failed_words(&e.to_agent),
                true,
            )),
            _ => {}
        }
    }
    (events, now)
}

// === tests ================================================================

#[cfg(test)]
mod tests {
    use super::*;

    // --- mode parsing & config ---

    #[test]
    fn mode_parses_osc9_bell_off_case_insensitive() {
        assert_eq!(NotifyMode::parse("osc9"), Some(NotifyMode::Osc9));
        assert_eq!(NotifyMode::parse("Bell"), Some(NotifyMode::Bell));
        assert_eq!(NotifyMode::parse(" OFF "), Some(NotifyMode::Off));
        assert_eq!(NotifyMode::parse("osc99"), None);
        assert_eq!(NotifyMode::parse(""), None);
        assert_eq!(NotifyMode::parse("beep"), None);
    }

    #[test]
    fn default_mode_is_osc9() {
        assert_eq!(NotifyMode::default(), NotifyMode::Osc9);
    }

    #[test]
    fn config_reads_ui_notify_section() {
        let text = "[ui]\nnotify = \"bell\"\n\n[other]\nx = 1\n";
        assert_eq!(notify_from_config(text), Some(NotifyMode::Bell));
        assert_eq!(
            notify_from_config("[ui]\nnotify = \"off\""),
            Some(NotifyMode::Off)
        );
        assert_eq!(
            notify_from_config("[ui]\nnotify = \"osc9\""),
            Some(NotifyMode::Osc9)
        );
    }

    #[test]
    fn config_missing_unknown_or_invalid_is_none() {
        assert_eq!(notify_from_config(""), None);
        assert_eq!(notify_from_config("[ui]\nother = 1"), None);
        assert_eq!(notify_from_config("[ui]\nnotify = \"loud\""), None);
        assert_eq!(notify_from_config("[ui]\nnotify = 3"), None);
        assert_eq!(notify_from_config("not toml = = ="), None);
        // notify outside [ui] doesn't count
        assert_eq!(notify_from_config("notify = \"off\""), None);
    }

    #[test]
    fn load_missing_config_is_default() {
        let dir = std::env::temp_dir().join("drover-notify-nonexistent");
        assert_eq!(NotifyMode::load(&dir), NotifyMode::Osc9);
    }

    #[test]
    fn load_reads_config_toml_from_disk() {
        let dir = std::env::temp_dir().join(format!("drover-notify-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.toml"), "[ui]\nnotify = \"off\"\n").unwrap();
        assert_eq!(NotifyMode::load(&dir), NotifyMode::Off);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // --- terminal caps ---

    #[test]
    fn detect_caps_known_osc9_terminals() {
        assert!(detect_caps(Some("ghostty"), None, None, false).osc9);
        assert!(detect_caps(Some("iTerm.app"), None, None, false).osc9);
        assert!(detect_caps(Some("WezTerm"), None, None, false).osc9);
        assert!(detect_caps(None, Some("xterm-ghostty"), None, false).osc9);
        assert!(detect_caps(None, Some("xterm-kitty"), None, false).osc9);
        assert!(detect_caps(None, Some("wezterm-256color"), None, false).osc9);
        assert!(detect_caps(None, None, Some("1"), false).osc9);
    }

    #[test]
    fn detect_caps_unknown_terminal_is_not_osc9() {
        assert!(!detect_caps(None, None, None, false).osc9);
        assert!(!detect_caps(None, Some("xterm-256color"), None, false).osc9);
        assert!(!detect_caps(Some("tmux"), Some("screen-256color"), None, true).osc9);
        assert!(!detect_caps(None, None, Some(""), false).osc9);
    }

    #[test]
    fn detect_caps_tmux_flag() {
        assert!(detect_caps(None, None, None, true).tmux);
        assert!(!detect_caps(None, None, None, false).tmux);
    }

    // --- sequences ---

    #[test]
    fn osc9_sequence_shape() {
        assert_eq!(osc9_sequence("hi"), b"\x1b]9;hi\x1b\\".to_vec());
    }

    #[test]
    fn sanitize_strips_control_and_flattens() {
        assert_eq!(sanitize("a\n\tb\u{1b}c\u{7}d\u{9c}e"), "a  bcde");
        assert_eq!(sanitize("x\ry"), "x y");
    }

    #[test]
    fn osc9_message_cannot_break_out() {
        let seq = osc9_sequence("a\x1b]9;evil\x07\x1b\\");
        let s = String::from_utf8(seq).unwrap();
        // exactly one OSC9 open + one ST close, injected controls gone
        assert_eq!(s.matches("\x1b]9;").count(), 1);
        assert_eq!(s.matches("\x1b\\").count(), 1);
        assert!(!s.contains('\x07'));
    }

    #[test]
    fn tmux_passthrough_wraps_and_escapes() {
        let wrapped = wrap_tmux_passthrough(b"\x1b]9;hi\x1b\\");
        assert_eq!(wrapped, b"\x1bPtmux;\x1b\x1b]9;hi\x1b\x1b\\\x1b\\".to_vec());
    }

    // --- notification_bytes ---

    #[test]
    fn notification_bytes_off_is_empty() {
        assert!(notification_bytes(NotifyMode::Off, TermCaps::default(), "x").is_empty());
    }

    #[test]
    fn notification_bytes_bell_is_bel() {
        assert_eq!(
            notification_bytes(NotifyMode::Bell, TermCaps::default(), "x"),
            vec![BEL]
        );
    }

    #[test]
    fn notification_bytes_osc9_when_supported() {
        let caps = TermCaps {
            osc9: true,
            tmux: false,
        };
        assert_eq!(
            notification_bytes(NotifyMode::Osc9, caps, "needs you"),
            b"\x1b]9;needs you\x1b\\".to_vec()
        );
    }

    #[test]
    fn notification_bytes_osc9_wrapped_in_tmux() {
        let caps = TermCaps {
            osc9: true,
            tmux: true,
        };
        let bytes = notification_bytes(NotifyMode::Osc9, caps, "x");
        assert!(bytes.starts_with(b"\x1bPtmux;"));
        assert!(bytes.ends_with(b"\x1b\\"));
    }

    #[test]
    fn notification_bytes_osc9_falls_back_to_bel() {
        let caps = TermCaps {
            osc9: false,
            tmux: false,
        };
        assert_eq!(
            notification_bytes(NotifyMode::Osc9, caps, "x"),
            vec![BEL],
            "BEL fallback when terminal can't do OSC 9"
        );
    }

    #[test]
    fn envelope_transitions_toast_once_per_state() {
        use drover_core::envelope::Envelope;
        let mk = |id: &str, state: &str| Envelope {
            id: id.into(),
            to_agent: "local".into(),
            topic: "proof".into(),
            payload: "p".into(),
            from: "drover-kkk".into(),
            state: state.into(),
            task_id: None,
            reply: None,
            created_at: 1,
            delivered_at: None,
            delivery_note: None,
        };
        let prev = std::collections::HashMap::new();
        // First sight: seeds silently (history is not news).
        let (events, prev) = envelope_transitions(&prev, &[mk("e1", "queued")], &[], true);
        assert!(events.is_empty(), "the seed is silent: {events:?}");
        // queued → delivered: informational.
        let (events, prev) = envelope_transitions(&prev, &[mk("e1", "delivered")], &[], false);
        assert_eq!(events.len(), 1);
        assert!(events[0].0.contains("delivered — proof") && !events[0].1);
        // delivered → replied: the toast carries the reply's head.
        let mut with_reply = mk("e1", "replied");
        with_reply.reply = Some("INBOXPROOF\nsecond line".into());
        let (events, prev) = envelope_transitions(&prev, &[with_reply], &[], false);
        assert!(
            events[0].0.contains("INBOXPROOF line two") || events[0].0.contains("INBOXPROOF"),
            "the head rides: {events:?}"
        );
        assert!(!events[0].0.contains('\n'), "one line: {events:?}");
        // No change: silent.
        let (events, prev) = envelope_transitions(&prev, &[mk("e1", "replied")], &[], false);
        assert!(events.is_empty());
        // A long reply truncates with the ellipsis (e2 first seeds as
        // delivered silently, then transitions to replied).
        let (events, prev) = envelope_transitions(&prev, &[mk("e2", "delivered")], &[], false);
        assert!(events.is_empty(), "e2 seeds silently: {events:?}");
        let mut long = mk("e2", "replied");
        long.reply = Some("x".repeat(80));
        let (events, prev) = envelope_transitions(&prev, &[long], &[], false);
        assert_eq!(events.len(), 1);
        assert!(events[0].0.contains("…"), "truncated: {events:?}");
        // The empty-reply fallback (e2 again: replied → FAILED keeps prev).
        let (events, _) = envelope_transitions(&prev, &[mk("e2", "failed")], &[], false);
        assert!(events[0].1, "the failure stays loud: {events:?}");
        // → FAILED: loud, AND the words signpost the hand (the needs-you
        // grammar: the bell brings the operator back, the words name the
        // verb — [2] then M inbox, R resend).
        let (events, _) = envelope_transitions(&prev, &[mk("e1", "failed")], &[], false);
        assert!(events[0].1, "the failure is loud: {events:?}");
        assert!(events[0].0.contains("FAILED"));
        assert!(
            events[0].0.contains("[2] then M then R to resend"),
            "the failed letter's words carry the hand WITH its place: {events:?}"
        );
        // The signpost is an offer of help — no failure, no arrow.
        let (events, prev) = envelope_transitions(&prev, &[mk("e3", "queued")], &[], false);
        assert!(events.is_empty());
        let (events, _) = envelope_transitions(&prev, &[mk("e3", "delivered")], &[], false);
        assert!(
            !events[0].0.contains("then R"),
            "forward progress never signposts a hand: {events:?}"
        );
    }

    /// The empty-reply fallback speaks the door's hint WITH its place (the
    /// 983 grammar): "M to read" without a place advised a hand that does
    /// not exist on [1] — the screen view owns M (it types into the
    /// agent's pane), the inbox door opens from the lists.
    #[test]
    fn the_replied_hint_names_the_doors_place() {
        fn bare(id: &str, state: &str) -> drover_core::envelope::Envelope {
            drover_core::envelope::Envelope {
                id: id.into(),
                to_agent: "local".into(),
                topic: "w983".into(),
                payload: "x".into(),
                from: "drover-kkk".into(),
                state: state.into(),
                task_id: None,
                reply: None,
                created_at: 1,
                delivered_at: None,
                delivery_note: None,
            }
        }
        let prev = std::collections::HashMap::new();
        let (events, prev) = envelope_transitions(&prev, &[bare("e-f", "queued")], &[], true);
        assert!(events.is_empty(), "the seed is silent: {events:?}");
        let (events, prev) = envelope_transitions(&prev, &[bare("e-f", "delivered")], &[], false);
        assert_eq!(events.len(), 1, "delivered speaks: {events:?}");
        let (events, _) = envelope_transitions(&prev, &[bare("e-f", "replied")], &[], false);
        assert_eq!(events.len(), 1, "replied speaks: {events:?}");
        assert!(
            events[0].0.contains("— [2] then M to read"),
            "the empty-reply hint carries the door's place: {events:?}"
        );
        assert!(!events[0].1, "replied stays quiet: {events:?}");
    }

    /// The born-dead letter (the 983 second root): a CLI-twin letter
    /// refused inside the SAME tick (the send-only refusal is
    /// roster-provable — no wire) arrives at the console's FIRST sighting
    /// already `failed`. Boot history is still not news (first_snapshot
    /// seeds silently — the console joining a room must not re-tell old
    /// letters), but while WATCHING the verdict is news: the operator who
    /// sent it is waiting for exactly that word, and the words carry the
    /// place (the pointer's law).
    #[test]
    fn a_letter_born_dead_between_snapshots_speaks_its_failure() {
        let dead = drover_core::envelope::Envelope {
            id: "e-born".into(),
            to_agent: "drover".into(),
            topic: "w983".into(),
            payload: "x".into(),
            from: "me".into(),
            state: "failed".into(),
            task_id: None,
            reply: None,
            created_at: 1,
            delivered_at: None,
            delivery_note: Some("drover is send-only (it runs nothing)".into()),
        };
        // The boot pass (first_snapshot): the same dead letter predating
        // the console seeds SILENTLY — old letters are history.
        let prev = std::collections::HashMap::new();
        let (events, prev) = envelope_transitions(&prev, std::slice::from_ref(&dead), &[], true);
        assert!(
            events.is_empty(),
            "the boot seed stays silent for pre-existing letters: {events:?}"
        );
        // The SAME letter never re-tells (the state is in the map now).
        let (events, _) = envelope_transitions(&prev, std::slice::from_ref(&dead), &[], false);
        assert!(events.is_empty(), "boot-quiet is permanent: {events:?}");
        // While WATCHING (the seed pass long done): the letter arrives
        // already dead — the verdict speaks, loud, WITH its place.
        let fresh = std::collections::HashMap::new();
        let (events, _) = envelope_transitions(&fresh, std::slice::from_ref(&dead), &[], false);
        assert_eq!(events.len(), 1, "the born-dead verdict speaks: {events:?}");
        assert!(events[0].1, "loud: {events:?}");
        assert!(
            events[0]
                .0
                .contains("mail → drover FAILED — [2] then M then R to resend"),
            "the words carry the verdict and the hand's place: {events:?}"
        );
        // The quiet set filters the born-dead arm too (belt and braces: a
        // never-seen letter cannot have been withdrawn by this console,
        // but the filter sits before the arm — the 961 family's shape).
        let (events, _) = envelope_transitions(&fresh, &[dead], &["e-born".to_string()], false);
        assert!(events.is_empty(), "the quiet set filters first: {events:?}");
    }
}
