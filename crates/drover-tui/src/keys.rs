//! Direct (raw) keyboard mode: every key goes to the pane.
//!
//! The compose-line model (type locally, ⏎ sends the line) is right for "send a
//! prompt to the agent", but it cannot drive a terminal program: bash
//! completion needs Tab, the shell needs arrows and ctrl+c, opencode/claude
//! need Esc to cancel. In direct mode drover stops interpreting keys and
//! forwards each one to the pane as a tmux key name (`PaneSend{keys}`).
//!
//! This module is the PURE mapping (key event → what to send); the UI owns the
//! mode, the coalescing buffer and the wire.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

/// What one key sends to the pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Send {
    /// Printable text. The UI coalesces consecutive text into one send.
    Text(String),
    /// A tmux key name: `Enter`, `Tab`, `BSpace`, `C-c`, `M-x`, `F5`, …
    Key(String),
    /// Nothing to send (dead key / unsupported combination).
    Nothing,
}

/// Translate one key event. drover's own escape hatches (`ctrl+t` compose,
/// `ctrl+q` quit) are handled by the UI before this sees the key.
///
/// The fidelity law (the wave-1014 law, extended in 1148 to the keys whose
/// bytes actually differ): **the byte decides**. A modifier that a real
/// terminal ENCODES into distinct bytes gets forwarded (tmux combined names
/// — herdr's #4581/#5017 class: ctrl+arrows are word-jumps, shift+arrows
/// select, alt+arrows are their own binds; a pane behind a wrapper must
/// receive what a local keyboard would have produced). A modifier that
/// FOLDS into the same byte (ctrl+Enter == Enter's 0x0d, ctrl+shift+letter
/// == the letter's control byte) stays folded — the fold speaks when the
/// chord arrives as an event: through tmux's legacy encoding a modified
/// Enter never arrives (tmux sends the bare newline, the raw reader drops
/// it), and that press honestly sends nothing. A chord with NO legacy byte
/// at all (super/meta/hyper + letter) sends NOTHING — typing the bare
/// letter would be a lie, and escape-code junk is worse.
pub fn translate(key: &KeyEvent) -> Send {
    // The exotic-chord gate: SUPER/META/HYPER have no legacy byte — a plain
    // terminal never even delivers them (the desktop eats them), and a
    // kitty-protocol terminal delivers bytes no shell can read. The honest
    // send is NOTHING, everywhere, before any arm folds them into a
    // different real chord (herdr 0.9.4: those shortcuts "no longer type
    // escape-code junk into apps that can't read them" — and a bare letter
    // typed by accident reads as the agent's intent, which is worse).
    if key
        .modifiers
        .intersects(KeyModifiers::SUPER | KeyModifiers::META | KeyModifiers::HYPER)
    {
        return Send::Nothing;
    }
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    fn prefixed(ctrl: bool, alt: bool, shift: bool, base: &str) -> Send {
        let mut name = String::new();
        if ctrl {
            name.push_str("C-");
        }
        if alt {
            name.push_str("M-");
        }
        if shift {
            name.push_str("S-");
        }
        name.push_str(base);
        Send::Key(name)
    }
    match key.code {
        // The byte-folded keys: their modifier forms share the plain key's
        // byte on every real terminal, so the fold IS the fidelity (a
        // plain-shell pane cannot read more).
        KeyCode::Enter => Send::Key("Enter".into()),
        KeyCode::Tab => Send::Key(if shift { "BTab" } else { "Tab" }.into()),
        KeyCode::BackTab => Send::Key("BTab".into()),
        KeyCode::Backspace => Send::Key("BSpace".into()),
        KeyCode::Esc => Send::Key("Escape".into()),
        // The byte-distinct keys: forward the chord the pane's terminal
        // would have received locally.
        KeyCode::Up => prefixed(ctrl, alt, shift, "Up"),
        KeyCode::Down => prefixed(ctrl, alt, shift, "Down"),
        KeyCode::Left => prefixed(ctrl, alt, shift, "Left"),
        KeyCode::Right => prefixed(ctrl, alt, shift, "Right"),
        KeyCode::Home => prefixed(ctrl, alt, shift, "Home"),
        KeyCode::End => prefixed(ctrl, alt, shift, "End"),
        KeyCode::PageUp => prefixed(ctrl, alt, shift, "PPage"),
        KeyCode::PageDown => prefixed(ctrl, alt, shift, "NPage"),
        KeyCode::Insert => prefixed(ctrl, alt, shift, "IC"),
        KeyCode::Delete => prefixed(ctrl, alt, shift, "DC"),
        KeyCode::F(n) => prefixed(ctrl, alt, shift, &format!("F{n}")),
        KeyCode::Char(c) if ctrl => {
            // tmux control notation. LETTERS are canonical LOWERCASE: real
            // terminals cannot distinguish ctrl+shift+a from ctrl+a (the
            // terminal folds both to 0x01), so both must send the key tmux
            // has bound since forever — `C-a`. The old code formatted the
            // ORIGINAL char (`C-A` for the shift form) while its comment
            // claimed "normalises to the same name" — a name `C-C` is not
            // (the wave-1014 truth; the old pin pinned the lie by name).
            // Punctuation: the forms a terminal actually produces for
            // ctrl+@ [ \ ] ^ _ — single characters, tmux's own grammar.
            // alt stacked (C-M-x): the legacy terminal sends ESC + the
            // control byte — two bytes tmux composes from the one name.
            let m = if alt { "M-" } else { "" };
            let name = match c.to_ascii_lowercase() {
                'a'..='z' => Some(format!("C-{m}{}", c.to_ascii_lowercase())),
                '@' => Some(format!("C-{m}Space")),
                '[' => Some(format!("C-{m}[")),
                '\\' => Some(format!("C-{m}\\")),
                ']' => Some(format!("C-{m}]")),
                '^' => Some(format!("C-{m}^")),
                '_' => Some(format!("C-{m}_")),
                ' ' => Some(format!("C-{m}Space")),
                // The LEGACY-byte forms: terminals send ctrl+\ ] ^ _ as the
                // bytes 0x1c-0x1f (and ctrl+Space as 0x00), and crossterm
                // decodes THOSE as the digit chars 4/5/6/7 (and space) with
                // CONTROL — the punctuation arms above only fire on the
                // kitty-protocol path. Without the digit mirror every
                // legacy-terminal ctrl+\ ] ^ _ was a dead key in direct
                // mode (the wave-1014 live find: ^\ never landed). A
                // literal ctrl+4 is the same byte on real terminals — the
                // byte decides, the name is tmux's canonical form.
                '4' => Some(format!("C-{m}\\")),
                '5' => Some(format!("C-{m}]")),
                '6' => Some(format!("C-{m}^")),
                '7' => Some(format!("C-{m}_")),
                _ => None,
            };
            name.map_or(Send::Nothing, Send::Key)
        }
        KeyCode::Char(c) if alt => Send::Key(format!("M-{c}")),
        KeyCode::Char(c) => Send::Text(c.to_string()),
        _ => Send::Nothing,
    }
}

/// Translate one mouse event over the pane's own surface into the SGR 1006
/// cell bytes. `row`/`col` are the pane's 1-based viewport coordinates — the
/// caller owns the geometry (which box cell is which pane cell); this is the
/// pure byte mapping, the same as `translate` above.
///
/// The fidelity law is the wave-1014/1148 one, extended to the pointing
/// device (herdr #4685's reason: with mouse bytes forwarded, "bridge clients
/// can click buttons in apps that enable mouse reporting"): the encoding is
/// what a real terminal delivers and tmux itself forwards — press `M`,
/// release `m`, wheel 64/65 press-only (xterm never sends wheel releases),
/// button-motion 32-34; shift/alt/ctrl ride +4/+8/+16 in the button byte.
/// Plain motion (`Moved`) forwards nothing: no drover surface ever had
/// hover, and a wire call per pixel is junk with no reader.
pub fn translate_mouse(m: &MouseEvent, row: usize, col: usize) -> Option<String> {
    fn button_of(b: MouseButton) -> u8 {
        match b {
            MouseButton::Left => 0,
            MouseButton::Middle => 1,
            MouseButton::Right => 2,
        }
    }
    let mut byte = match m.kind {
        MouseEventKind::Down(b) => button_of(b),
        MouseEventKind::Up(b) => button_of(b),
        MouseEventKind::Drag(b) => 32 + button_of(b),
        MouseEventKind::ScrollUp => 64,
        MouseEventKind::ScrollDown => 65,
        _ => return None,
    };
    if m.modifiers.contains(KeyModifiers::SHIFT) {
        byte += 4;
    }
    if m.modifiers.contains(KeyModifiers::ALT) {
        byte += 8;
    }
    if m.modifiers.contains(KeyModifiers::CONTROL) {
        byte += 16;
    }
    let final_byte = if matches!(m.kind, MouseEventKind::Up(_)) {
        'm'
    } else {
        'M'
    };
    Some(format!("\x1b[<{byte};{col};{row}{final_byte}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, mods)
    }

    #[test]
    fn printable_chars_are_text_and_keep_case() {
        assert_eq!(
            translate(&press(KeyCode::Char('a'), KeyModifiers::NONE)),
            Send::Text("a".into())
        );
        assert_eq!(
            translate(&press(KeyCode::Char('A'), KeyModifiers::SHIFT)),
            Send::Text("A".into())
        );
        // The keys that used to be swallowed by drover's own bindings.
        assert_eq!(
            translate(&press(KeyCode::Char('?'), KeyModifiers::NONE)),
            Send::Text("?".into())
        );
        assert_eq!(
            translate(&press(KeyCode::Char('q'), KeyModifiers::NONE)),
            Send::Text("q".into())
        );
        assert_eq!(
            translate(&press(KeyCode::Char('1'), KeyModifiers::NONE)),
            Send::Text("1".into())
        );
    }

    #[test]
    fn editing_and_navigation_keys_use_tmux_names() {
        let n = KeyModifiers::NONE;
        for (code, name) in [
            (KeyCode::Enter, "Enter"),
            (KeyCode::Tab, "Tab"),
            (KeyCode::BackTab, "BTab"),
            (KeyCode::Backspace, "BSpace"),
            (KeyCode::Esc, "Escape"),
            (KeyCode::Up, "Up"),
            (KeyCode::Down, "Down"),
            (KeyCode::Left, "Left"),
            (KeyCode::Right, "Right"),
            (KeyCode::Home, "Home"),
            (KeyCode::End, "End"),
            (KeyCode::PageUp, "PPage"),
            (KeyCode::PageDown, "NPage"),
            (KeyCode::Insert, "IC"),
            (KeyCode::Delete, "DC"),
        ] {
            assert_eq!(
                translate(&press(code, n)),
                Send::Key(name.into()),
                "{code:?}"
            );
        }
        assert_eq!(translate(&press(KeyCode::F(5), n)), Send::Key("F5".into()));
    }

    #[test]
    fn control_keys_become_c_notation() {
        let c = KeyModifiers::CONTROL;
        assert_eq!(
            translate(&press(KeyCode::Char('c'), c)),
            Send::Key("C-c".into())
        );
        assert_eq!(
            translate(&press(KeyCode::Char('d'), c)),
            Send::Key("C-d".into())
        );
        assert_eq!(
            translate(&press(KeyCode::Char('z'), c)),
            Send::Key("C-z".into())
        );
        // The shift form folds to the SAME LOWERCASE key the terminal
        // itself produces for plain ctrl (a terminal cannot tell them
        // apart — both ride 0x01): `C-A` would name a key tmux's grammar
        // does not bind (the wave-1014 truth; the old pin asserted the
        // uppercase form under a comment that claimed "the same name").
        assert_eq!(
            translate(&press(KeyCode::Char('C'), c)),
            Send::Key("C-c".into())
        );
        assert_eq!(
            translate(&press(KeyCode::Char(' '), c)),
            Send::Key("C-Space".into())
        );
    }

    #[test]
    fn alt_is_meta_and_unknown_combos_send_nothing() {
        assert_eq!(
            translate(&press(KeyCode::Char('b'), KeyModifiers::ALT)),
            Send::Key("M-b".into())
        );
        assert_eq!(
            translate(&press(KeyCode::Null, KeyModifiers::NONE)),
            Send::Nothing
        );
    }

    /// The byte-distinct keys forward their modifiers (the wave-1148
    /// fidelity): a real terminal ENCODES ctrl+Left as CSI 1;5D — the pane
    /// behind the wrapper deserves the same bytes a local keyboard would
    /// have produced (herdr #4581/#5017 class; the tmux combined names are
    /// the grammar, verified live: `C-Left` lands as ^[[1;5D, `C-M-S-Left`
    /// as ^[[1;8D).
    #[test]
    fn navigation_keys_forward_their_modifiers_as_tmux_names() {
        let c = KeyModifiers::CONTROL;
        let s = KeyModifiers::SHIFT;
        let a = KeyModifiers::ALT;
        assert_eq!(
            translate(&press(KeyCode::Left, c)),
            Send::Key("C-Left".into()),
            "ctrl+Left is bash word-jump — plain Left loses it"
        );
        assert_eq!(translate(&press(KeyCode::Up, s)), Send::Key("S-Up".into()));
        assert_eq!(
            translate(&press(KeyCode::Down, a)),
            Send::Key("M-Down".into())
        );
        assert_eq!(
            translate(&press(KeyCode::Right, c | s)),
            Send::Key("C-S-Right".into())
        );
        assert_eq!(
            translate(&press(KeyCode::Home, c)),
            Send::Key("C-Home".into())
        );
        assert_eq!(
            translate(&press(KeyCode::End, s)),
            Send::Key("S-End".into())
        );
        assert_eq!(
            translate(&press(KeyCode::PageUp, c)),
            Send::Key("C-PPage".into())
        );
        assert_eq!(
            translate(&press(KeyCode::PageDown, a)),
            Send::Key("M-NPage".into())
        );
        assert_eq!(
            translate(&press(KeyCode::Insert, s)),
            Send::Key("S-IC".into())
        );
        assert_eq!(
            translate(&press(KeyCode::Delete, c)),
            Send::Key("C-DC".into())
        );
        assert_eq!(
            translate(&press(KeyCode::F(5), c)),
            Send::Key("C-F5".into())
        );
        // The stacked form: every modifier the terminal encoded rides.
        assert_eq!(
            translate(&press(KeyCode::Left, c | a | s)),
            Send::Key("C-M-S-Left".into())
        );
    }

    /// The byte-FOLDED keys keep the fold (the other half of the law):
    /// their modifier forms share the plain key's byte on every real
    /// terminal, so a plain-shell pane cannot read more — and forwarding a
    /// combined name would send junk (tmux `C-Enter` is a sequence the
    /// shell prints literally, the herdr 0.9.4 junk class).
    #[test]
    fn byte_folding_keys_keep_the_fold() {
        let c = KeyModifiers::CONTROL;
        let s = KeyModifiers::SHIFT;
        assert_eq!(
            translate(&press(KeyCode::Enter, c)),
            Send::Key("Enter".into()),
            "ctrl+Enter byte == Enter byte"
        );
        assert_eq!(
            translate(&press(KeyCode::Enter, s)),
            Send::Key("Enter".into())
        );
        // shift+Tab is CSI Z — crossterm decodes it as BackTab on legacy
        // terminals; where a kitty outer reports Tab|SHIFT instead, the
        // pane still gets the BTab byte.
        assert_eq!(
            translate(&press(KeyCode::BackTab, KeyModifiers::NONE)),
            Send::Key("BTab".into())
        );
        assert_eq!(translate(&press(KeyCode::Tab, s)), Send::Key("BTab".into()));
        assert_eq!(
            translate(&press(KeyCode::Backspace, c)),
            Send::Key("BSpace".into())
        );
        assert_eq!(
            translate(&press(KeyCode::Esc, c)),
            Send::Key("Escape".into())
        );
    }

    /// The exotic-chord gate: SUPER/META/HYPER chords have no legacy byte
    /// anywhere (the desktop eats them on plain terminals; kitty delivers
    /// bytes no shell reads). They die as honest NOTHINGS — a bare letter
    /// typed by accident reads as the agent's intent, which is worse
    /// (herdr 0.9.4, the junk class).
    #[test]
    fn exotic_chords_die_as_nothing_everywhere() {
        let sup = KeyModifiers::SUPER;
        assert_eq!(
            translate(&press(KeyCode::Char('t'), sup)),
            Send::Nothing,
            "super+t must not type a lying t"
        );
        assert_eq!(
            translate(&press(KeyCode::Char('h'), KeyModifiers::META)),
            Send::Nothing
        );
        assert_eq!(
            translate(&press(
                KeyCode::Char('k'),
                KeyModifiers::HYPER | KeyModifiers::ALT
            )),
            Send::Nothing,
            "exotic beats alt — no junk, no fold"
        );
        assert_eq!(
            translate(&press(
                KeyCode::Char('x'),
                KeyModifiers::CONTROL | KeyModifiers::SUPER
            )),
            Send::Nothing,
            "no fold to C-x either: the operator pressed something the pane cannot say"
        );
        assert_eq!(
            translate(&press(KeyCode::Left, sup)),
            Send::Nothing,
            "the gate is total: navigation keys too"
        );
    }

    /// alt stacked on the ctrl-char arm: ctrl+alt+x is ESC + the control
    /// byte on a legacy terminal — two bytes tmux composes from `C-M-x`.
    #[test]
    fn ctrl_alt_letters_stack_the_meta_prefix() {
        assert_eq!(
            translate(&press(
                KeyCode::Char('x'),
                KeyModifiers::CONTROL | KeyModifiers::ALT
            )),
            Send::Key("C-M-x".into())
        );
    }

    /// The punctuation ctrl-forms speak tmux's SINGLE-character grammar:
    /// ctrl+\ is `C-\` — the old code sent `C-\\` (a doubled backslash),
    /// a name tmux's key table does not bind (the wave-1014 truth).
    /// The LEGACY-byte digit forms (crossterm decodes 0x1c-0x1f as
    /// ctrl+4/5/6/7) map to the same names — the live find: ctrl+\
    /// never landed in the pane until this mirror existed.
    #[test]
    fn backslash_ctrl_sends_the_single_character_form() {
        let c = KeyModifiers::CONTROL;
        assert_eq!(
            translate(&press(KeyCode::Char('\\'), c)),
            Send::Key("C-\\".into())
        );
        assert_eq!(
            translate(&press(KeyCode::Char('4'), c)),
            Send::Key("C-\\".into())
        );
        assert_eq!(
            translate(&press(KeyCode::Char('5'), c)),
            Send::Key("C-]".into())
        );
        assert_eq!(
            translate(&press(KeyCode::Char('6'), c)),
            Send::Key("C-^".into())
        );
        assert_eq!(
            translate(&press(KeyCode::Char('7'), c)),
            Send::Key("C-_".into())
        );
    }

    /// The mouse mapping speaks SGR 1006 cells: press `M`, release `m`,
    /// wheel 64/65 press-only, drag rides 32+, modifiers +4/+8/+16 in the
    /// button byte, coordinates 1-based (the caller's pane cells). `Moved`
    /// forwards nothing — bytes with no reader are junk.
    #[test]
    fn mouse_events_speak_sgr_cell_bytes() {
        use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
        fn ev(kind: MouseEventKind, mods: KeyModifiers) -> MouseEvent {
            MouseEvent {
                kind,
                column: 0,
                row: 0,
                modifiers: mods,
            }
        }
        let none = KeyModifiers::NONE;
        let (l, m, r) = (MouseButton::Left, MouseButton::Middle, MouseButton::Right);
        // A click at pane cell (col 4, row 5): col then row, 1-based.
        assert_eq!(
            translate_mouse(&ev(MouseEventKind::Down(l), none), 5, 4),
            Some("\x1b[<0;4;5M".into())
        );
        assert_eq!(
            translate_mouse(&ev(MouseEventKind::Up(l), none), 5, 4),
            Some("\x1b[<0;4;5m".into()),
            "the release speaks the lowercase byte"
        );
        // Wheel is press-only, 64 up / 65 down.
        assert_eq!(
            translate_mouse(&ev(MouseEventKind::ScrollUp, none), 2, 7),
            Some("\x1b[<64;7;2M".into())
        );
        assert_eq!(
            translate_mouse(&ev(MouseEventKind::ScrollDown, none), 2, 7),
            Some("\x1b[<65;7;2M".into())
        );
        // Drag = button-motion 32+; middle/right buttons keep their numbers.
        assert_eq!(
            translate_mouse(&ev(MouseEventKind::Drag(l), none), 9, 1),
            Some("\x1b[<32;1;9M".into())
        );
        assert_eq!(
            translate_mouse(&ev(MouseEventKind::Down(m), none), 1, 1),
            Some("\x1b[<1;1;1M".into())
        );
        assert_eq!(
            translate_mouse(&ev(MouseEventKind::Up(r), none), 1, 1),
            Some("\x1b[<2;1;1m".into())
        );
        // Modifiers ride the button byte: ctrl=16, alt=8, shift=4, stacked.
        let c = KeyModifiers::CONTROL;
        assert_eq!(
            translate_mouse(&ev(MouseEventKind::Down(l), c), 3, 3),
            Some("\x1b[<16;3;3M".into())
        );
        assert_eq!(
            translate_mouse(&ev(MouseEventKind::Down(l), KeyModifiers::ALT), 3, 3),
            Some("\x1b[<8;3;3M".into())
        );
        assert_eq!(
            translate_mouse(&ev(MouseEventKind::Down(l), KeyModifiers::SHIFT), 3, 3),
            Some("\x1b[<4;3;3M".into())
        );
        assert_eq!(
            translate_mouse(&ev(MouseEventKind::ScrollUp, c | KeyModifiers::SHIFT), 3, 3),
            Some("\x1b[<84;3;3M".into()),
            "64 + 16 + 4: the wheel keeps its modifiers too"
        );
        // Plain motion forwards nothing.
        assert_eq!(
            translate_mouse(&ev(MouseEventKind::Moved, none), 1, 1),
            None
        );
    }
}
