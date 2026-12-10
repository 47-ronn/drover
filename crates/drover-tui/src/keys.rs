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

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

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
pub fn translate(key: &KeyEvent) -> Send {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    match key.code {
        KeyCode::Enter => Send::Key("Enter".into()),
        KeyCode::Tab => Send::Key("Tab".into()),
        KeyCode::BackTab => Send::Key("BTab".into()),
        KeyCode::Backspace => Send::Key("BSpace".into()),
        KeyCode::Esc => Send::Key("Escape".into()),
        KeyCode::Up => Send::Key("Up".into()),
        KeyCode::Down => Send::Key("Down".into()),
        KeyCode::Left => Send::Key("Left".into()),
        KeyCode::Right => Send::Key("Right".into()),
        KeyCode::Home => Send::Key("Home".into()),
        KeyCode::End => Send::Key("End".into()),
        KeyCode::PageUp => Send::Key("PPage".into()),
        KeyCode::PageDown => Send::Key("NPage".into()),
        KeyCode::Insert => Send::Key("IC".into()),
        KeyCode::Delete => Send::Key("DC".into()),
        KeyCode::F(n) => Send::Key(format!("F{n}")),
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
            let name = match c.to_ascii_lowercase() {
                'a'..='z' => Some(format!("C-{}", c.to_ascii_lowercase())),
                '@' => Some("C-Space".to_string()),
                '[' => Some("C-[".to_string()),
                '\\' => Some("C-\\".to_string()),
                ']' => Some("C-]".to_string()),
                '^' => Some("C-^".to_string()),
                '_' => Some("C-_".to_string()),
                ' ' => Some("C-Space".to_string()),
                // The LEGACY-byte forms: terminals send ctrl+\ ] ^ _ as the
                // bytes 0x1c-0x1f (and ctrl+Space as 0x00), and crossterm
                // decodes THOSE as the digit chars 4/5/6/7 (and space) with
                // CONTROL — the punctuation arms above only fire on the
                // kitty-protocol path. Without the digit mirror every
                // legacy-terminal ctrl+\ ] ^ _ was a dead key in direct
                // mode (the wave-1014 live find: ^\ never landed). A
                // literal ctrl+4 is the same byte on real terminals — the
                // byte decides, the name is tmux's canonical form.
                '4' => Some("C-\\".to_string()),
                '5' => Some("C-]".to_string()),
                '6' => Some("C-^".to_string()),
                '7' => Some("C-_".to_string()),
                _ => None,
            };
            name.map_or(Send::Nothing, Send::Key)
        }
        KeyCode::Char(c) if alt => Send::Key(format!("M-{c}")),
        KeyCode::Char(c) => Send::Text(c.to_string()),
        _ => Send::Nothing,
    }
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
}
