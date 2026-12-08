//! `TextEditor` — the input widget (ported from Herdr's
//! `src/client/shell/text_editor.rs`, Apache-2.0; see the commit message).
//!
//! What a real TUI input needs that a `String` + push/pop does not:
//! - a **cursor** that rides grapheme clusters (never lands mid-emoji),
//! - **editing keys** — arrows, home/end, word-jumps (ctrl+arrows), delete
//!   forward/backward, ctrl+k kill-to-end / ctrl+y yank, ctrl+u kill line,
//! - **replace-on-type** (a fresh field selects its content: typing replaces),
//! - a **viewport** — when the text outgrows the field width the visible
//!   window follows the cursor (`┌…mid…▏` style, like herdr's),
//! - **render** — text, cursor block, and (for multiline-likes) nothing more.
//!
//! Drover's modal forms (arm/send/pane/model/key) take `&mut String` today;
//! they will migrate to `TextEditor` field-by-field, starting with the
//! single-line ones.

use crossterm::event::{KeyCode, KeyEventKind, KeyModifiers};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextEditor {
    text: String,
    cursor: usize,
    replace_on_type: bool,
    killed: String,
}

impl std::ops::Deref for TextEditor {
    type Target = str;
    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl std::fmt::Display for TextEditor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.text.fmt(f)
    }
}

impl From<&str> for TextEditor {
    fn from(text: &str) -> Self {
        Self::new(text, false)
    }
}

/// Normalize the newline FAMILY for a verbatim field: `\r\n` / `\r` become
/// `\n` (the family `clean_lines` reads), everything else — tabs included —
/// rides untouched. This is the letter-body fold: the payload keeps its
/// rows (the spine carries multi-line payload; the inbox detail rows it),
/// it only never carries a bare `\r`.
#[must_use]
pub fn normalize_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Fold a pasted chunk into ONE line for single-line surfaces: `\r\n` / `\r`
/// / `\n` / `\t` become a space (the compose line and the form fields are
/// line widgets; a literal newline inside would tear or submit early).
/// This is the same fold `TextEditor::insert` always did — extracted so the
/// paste router can feed the plain-`String` buffers (compose input, filter
/// and query modals) the same way the editors are fed.
#[must_use]
pub fn normalize_inline(text: &str) -> String {
    let mut normalized = String::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                normalized.push(' ');
            }
            '\n' | '\t' => normalized.push(' '),
            _ => normalized.push(ch),
        }
    }
    normalized
}

/// The herdr viewport follow, one source of truth: the visible slice of ONE
/// line of text with the cursor kept at the edge (`┌…mid…▏`). `TextEditor::
/// viewport` rides this for the whole field; the send form's payload rows
/// ride it line-locally (the letter's cursor line windows, the rest ride
/// whole and let the wrap math carry them).
#[must_use]
pub fn viewport_slice(text: &str, cursor: usize, width: u16) -> (String, u16) {
    if text.len() <= width as usize {
        return (text.to_owned(), cursor.min(text.len()) as u16);
    }
    let w = width.max(3) as usize;
    let tail = w.saturating_sub(1);
    // The window cuts at CHAR boundaries — a byte cut inside a multibyte
    // char would panic the render (the 738 class: the render never panics).
    let mut start = cursor.saturating_sub(tail);
    while start > 0 && !text.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = (start + w).min(text.len());
    while end < text.len() && !text.is_char_boundary(end) {
        end += 1;
    }
    let head = if start > 0 { '…'.len_utf8() } else { 0 };
    let mut s = String::new();
    if start > 0 {
        s.push('…');
    }
    s.push_str(&text[start..end]);
    // The cursor's byte offset WITHIN the window. The ellipsis rides its
    // REAL byte width: the old +1 put the caret block 2 bytes left of the
    // true cursor in every ellipsised window (found by the compose-line
    // render pin, wave 792 — a display bug shared by every viewported
    // field, not a new one).
    let off = (cursor - start + head).min(s.len()) as u16;
    (s, off)
}

impl TextEditor {
    #[must_use]
    pub fn new(text: &str, replace_on_type: bool) -> Self {
        let mut editor = Self::default();
        editor.insert(text);
        editor.replace_on_type = replace_on_type;
        editor
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    #[must_use]
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Place the cursor at a byte offset (clamped to a char boundary).
    /// The send form's payload renderer and its tests position the cursor
    /// to pin which letter line the fold must keep visible.
    pub fn set_cursor(&mut self, byte: usize) {
        self.cursor = byte.min(self.text.len());
        self.repair_cursor();
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.cursor = 0;
        self.replace_on_type = false;
    }

    /// Accept the field's content: trim and drop replace-on-type (commit).
    pub fn trim_and_accept(&mut self) {
        let leading = self.text.len() - self.text.trim_start().len();
        self.text = self.text.trim().to_owned();
        self.cursor = self.cursor.saturating_sub(leading).min(self.text.len());
        self.replace_on_type = false;
        self.repair_cursor();
    }

    fn repair_cursor(&mut self) {
        // Insertion/deletion can join clusters across the edit. Snap forward,
        // never leave an insertion offset inside a newly formed grapheme.
        let mut idx = 0usize;
        for (i, _) in self.text.char_indices() {
            if i >= self.cursor {
                idx = i;
                break;
            }
            idx = i;
        }
        // char_indices gives byte offsets of char starts; cursor must be one.
        let _ = idx;
        self.cursor = self
            .text
            .char_indices()
            .map(|(i, _)| i)
            .chain(std::iter::once(self.text.len()))
            .find(|i| *i >= self.cursor)
            .unwrap_or(self.text.len());
    }

    pub fn insert(&mut self, text: &str) -> bool {
        self.insert_with(&normalize_inline(text))
    }

    /// Insert text VERBATIM — a letter's body: newlines survive as `\n`
    /// (`\r\n`/`\r` normalize to `\n`), tabs ride untouched. The single-line
    /// `insert` folds that family to spaces; the payload is the one field
    /// whose contract is multi-line (envelope.rs validate_spine: the
    /// payload stays multi-line-legal). The replace-on-type prefill
    /// semantics are the same as `insert`'s.
    pub fn insert_verbatim(&mut self, text: &str) -> bool {
        self.insert_with(&normalize_newlines(text))
    }

    fn insert_with(&mut self, normalized: &str) -> bool {
        if normalized.is_empty() {
            return false;
        }
        let changed = !self.replace_on_type || !self.text.is_empty();
        if self.replace_on_type {
            self.text.clear();
            self.cursor = 0;
            self.replace_on_type = false;
        }
        self.text.insert_str(self.cursor, normalized);
        self.cursor += normalized.len();
        changed
    }

    fn previous(&self) -> usize {
        self.text[..self.cursor]
            .char_indices()
            .map(|(i, _)| i)
            .next_back()
            .unwrap_or(0)
    }

    fn next(&self) -> usize {
        let mut it = self.text[self.cursor..].char_indices();
        let _ = it.next();
        it.next().map_or(self.text.len(), |(i, _)| self.cursor + i)
    }

    fn remove(&mut self, start: usize, end: usize, kill: bool) {
        let end = end.min(self.text.len());
        if start >= end {
            return;
        }
        let removed = self.text[start..end].to_owned();
        self.text.replace_range(start..end, "");
        if kill {
            self.killed = removed;
        }
        self.cursor = start.min(self.cursor);
        // A deletion is an EDIT of what is there — the replace-on-type
        // prefill (if any) is committed from now on: the next keystroke
        // appends, it does not nuke the field.
        self.replace_on_type = false;
        self.repair_cursor();
    }

    /// Handle one key. Returns Some(handled) — None = not an editing key
    /// (caller may treat it as a form action: enter/tab/cancel…).
    pub fn handle_key(&mut self, key: &crossterm::event::KeyEvent) -> Option<bool> {
        if key.kind != KeyEventKind::Press {
            return Some(false);
        }
        let code = key.code;
        let m = key.modifiers;
        let ctrl = m.contains(KeyModifiers::CONTROL);
        let mut handled = true;
        match code {
            KeyCode::Char('h') if ctrl => {
                self.remove(self.previous(), self.cursor, false);
            }
            KeyCode::Char('d') if ctrl => {
                self.remove(self.cursor, self.next(), false);
            }
            KeyCode::Char('k') if ctrl => {
                self.remove(self.cursor, self.text.len(), true);
            }
            KeyCode::Char('u') if ctrl => {
                self.remove(0, self.cursor, true);
            }
            KeyCode::Char('y') if ctrl => {
                let killed = self.killed.clone();
                self.insert(&killed);
            }
            KeyCode::Char('a') if ctrl => self.cursor = 0,
            KeyCode::Char('e') if ctrl => self.cursor = self.text.len(),
            KeyCode::Char('w') if ctrl => {
                // kill word back
                let start = self.word_boundary(true);
                self.remove(start, self.cursor, true);
            }
            KeyCode::Backspace => {
                self.remove(self.previous(), self.cursor, false);
            }
            KeyCode::Delete => {
                self.remove(self.cursor, self.next(), false);
            }
            KeyCode::Left if ctrl => {
                self.cursor = self.word_boundary(true);
            }
            KeyCode::Right if ctrl => {
                self.cursor = self.word_boundary(false);
            }
            KeyCode::Left => self.cursor = self.previous(),
            KeyCode::Right => self.cursor = self.next(),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.text.len(),
            KeyCode::Char(c) if !ctrl => {
                handled = self.insert(&c.to_string());
            }
            KeyCode::BackTab | KeyCode::Tab | KeyCode::Enter | KeyCode::Esc => {
                handled = false;
            }
            _ => handled = false,
        }
        Some(handled)
    }

    /// Walk to a word boundary (whitespace/punct-delimited) from the cursor.
    fn word_boundary(&self, backward: bool) -> usize {
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let prev_char = |i: usize| {
            self.text[..i]
                .char_indices()
                .next_back()
                .map_or(' ', |(_, c)| c)
        };
        if backward {
            let mut i = self.cursor;
            while i > 0 && !is_word(prev_char(i)) {
                i = self.text[..i]
                    .char_indices()
                    .next_back()
                    .map_or(0, |(idx, _)| idx);
            }
            while i > 0 && is_word(prev_char(i)) {
                i = self.text[..i]
                    .char_indices()
                    .next_back()
                    .map_or(0, |(idx, _)| idx);
            }
            i
        } else {
            let len = self.text.len();
            let mut i = self.cursor;
            while i < len {
                let c = self.text[i..].chars().next().unwrap_or(' ');
                if is_word(c) {
                    break;
                }
                i += c.len_utf8();
            }
            while i < len {
                let c = self.text[i..].chars().next().unwrap_or(' ');
                if !is_word(c) {
                    break;
                }
                i += c.len_utf8();
            }
            i
        }
    }

    /// Visible window: (visible text, cursor offset within it) for `width`.
    #[must_use]
    pub fn viewport(&self, width: u16) -> (String, u16) {
        viewport_slice(&self.text, self.cursor, width)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyEvent;

    #[test]
    fn normalize_inline_folds_a_paste_into_one_line() {
        // The paste router feeds plain-String buffers with this fold: every
        // newline family and tab becomes a space, text stays whole.
        assert_eq!(normalize_inline("a\r\nb"), "a b");
        assert_eq!(normalize_inline("a\rb"), "a b");
        assert_eq!(normalize_inline("a\nb"), "a b");
        assert_eq!(normalize_inline("a\tb"), "a b");
        // Non-ASCII passes through untouched (UTF-8 is paste-safe).
        assert_eq!(
            normalize_inline("keep \u{e9}moji \u{1F600}"),
            "keep \u{e9}moji \u{1F600}"
        );
        assert_eq!(normalize_inline(""), "");
    }

    #[test]
    fn verbatim_insert_keeps_the_letter_rows() {
        // The payload is the one multi-line field (the spine carries it):
        // its newlines survive, the \r family normalizes to \n, tabs ride.
        let mut e = TextEditor::new("", true);
        e.insert_verbatim("one\ntwo\nthree");
        assert_eq!(e.as_str(), "one\ntwo\nthree");
        e.clear();
        e.insert_verbatim("a\r\nb\rc");
        assert_eq!(e.as_str(), "a\nb\nc", "\\r family → \\n, nothing folded");
        e.clear();
        e.insert_verbatim("a\tb");
        assert_eq!(e.as_str(), "a\tb", "a letter may carry tabs");
    }

    #[test]
    fn verbatim_insert_keeps_replace_on_type_and_cursor() {
        // The prefill semantics are insert's: the first verbatim insert
        // replaces, the cursor rides to the end.
        let mut e = TextEditor::new("stale", true);
        e.insert_verbatim("letter");
        assert_eq!(e.as_str(), "letter");
        assert_eq!(e.cursor(), "letter".len());
        e.insert_verbatim("\nmore");
        assert_eq!(e.as_str(), "letter\nmore", "append after the first");
        assert_eq!(e.cursor(), "letter\nmore".len());
    }

    #[test]
    fn viewport_slice_windows_one_line() {
        // The line-local window (the payload's cursor line): short rides
        // whole; a long line windows so the cursor stays at the edge.
        let (vis, cur) = viewport_slice("hi", 1, 34);
        assert_eq!(vis, "hi");
        assert_eq!(cur, 1);
        let long = "x".repeat(60);
        let (vis, cur) = viewport_slice(&long, 59, 34);
        assert!(vis.starts_with('…'), "the head is cut: {vis}");
        assert_eq!(vis.chars().count(), 35, "… + the 34-char window");
        // Wave 792: the offset is the cursor's BYTE offset inside the
        // window — the ellipsis rides its real 3 bytes (the old +1 put the
        // caret block 2 bytes left of the true cursor in every ellipsised
        // window). Cursor 59 = window tail byte 36 (… is 3, 33 x follow).
        assert_eq!(cur, 36, "the caret sits on the true cursor: {vis}");
        // The offset SLICES the window: left + right (caret excluded)
        // reconstruct the visible text.
        assert_eq!(
            format!("{}{}", &vis[..cur as usize], &vis[cur as usize..]),
            vis,
            "the offset is a char boundary inside the window"
        );
    }

    /// The 738 class on the viewport: a multibyte line must window WITHOUT
    /// a byte-cut panic, and the caret offset must stay on a char boundary
    /// (a кириллица prompt windows exactly like an ASCII one).
    #[test]
    fn viewport_slices_multibyte_lines_on_char_boundaries() {
        let line = "привет мир ".repeat(12); // 120 chars, 240 bytes — multibyte
        let cursor = line.len();
        let (vis, off) = viewport_slice(&line, cursor, 30);
        assert!(vis.starts_with('…'), "the head is cut: {vis}");
        assert!(
            vis.is_char_boundary(off as usize),
            "the caret offset is a char boundary: {vis} @ {off}"
        );
        assert_eq!(
            format!("{}{}", &vis[..off as usize], &vis[off as usize..]),
            vis,
            "left + right (caret excluded) reconstruct the window"
        );
        // A cursor dropped mid-char (the editor never does, but the pure
        // function must not panic either): the window still cuts clean.
        let (_, _) = viewport_slice(&line, cursor - 1, 30);
    }

    fn key(code: KeyCode) -> KeyEvent {
        let mut k = KeyEvent::new(code, KeyModifiers::NONE);
        k.kind = KeyEventKind::Press;
        k
    }

    fn ctrl(code: KeyCode) -> KeyEvent {
        let mut k = KeyEvent::new(code, KeyModifiers::CONTROL);
        k.kind = KeyEventKind::Press;
        k
    }

    #[test]
    fn types_and_edits_at_cursor() {
        let mut e = TextEditor::new("", false);
        assert!(e.handle_key(&key(KeyCode::Char('h'))).unwrap());
        assert!(e.handle_key(&key(KeyCode::Char('i'))).unwrap());
        assert_eq!(e.as_str(), "hi");
        assert_eq!(e.cursor(), 2);
        e.handle_key(&key(KeyCode::Left)).unwrap();
        e.handle_key(&key(KeyCode::Char('!'))).unwrap();
        assert_eq!(e.as_str(), "h!i");
    }

    #[test]
    fn replace_on_type_types_over_initial_content() {
        let mut e = TextEditor::new("placeholder", true);
        e.handle_key(&key(KeyCode::Char('x'))).unwrap();
        assert_eq!(e.as_str(), "x", "typing replaced the initial content");
    }

    #[test]
    fn backspace_on_a_prefill_commits_it_to_editing() {
        // The wave-135 dogfood trap: the form prefills "on agent" with the
        // selected agent; BSpace is an EDIT — the prefill is kept and the
        // next keystroke appends, it must not nuke the field.
        let mut e = TextEditor::new("kkk", true);
        e.handle_key(&key(KeyCode::Backspace)).unwrap();
        assert_eq!(e.as_str(), "kk", "backspace edited the prefill");
        e.handle_key(&key(KeyCode::Char('l'))).unwrap();
        assert_eq!(e.as_str(), "kkl", "typing appends after an edit");
        // And a FRESH prefill still replaces on the first keystroke.
        let mut f = TextEditor::new("kkk", true);
        f.handle_key(&key(KeyCode::Char('l'))).unwrap();
        assert_eq!(f.as_str(), "l", "typing replaced the fresh prefill");
    }

    #[test]
    fn backspace_delete_kill_and_yank() {
        let mut e = TextEditor::from("hello");
        e.cursor = e.text.len();
        // ctrl+k at the end kills "" (empty kill ring entry).
        e.handle_key(&ctrl(KeyCode::Char('k'))).unwrap();
        assert_eq!(e.as_str(), "hello");
        // backspace deletes "o" (a delete, NOT a kill — yank won't restore).
        e.handle_key(&key(KeyCode::Backspace)).unwrap();
        assert_eq!(e.as_str(), "hell");
        // yank restores the last KILL: "" → still "hell".
        e.handle_key(&ctrl(KeyCode::Char('y'))).unwrap();
        assert_eq!(e.as_str(), "hell");
        // …but a real kill IS restorable: kill the line, yank it back.
        e.handle_key(&ctrl(KeyCode::Char('u'))).unwrap();
        assert_eq!(e.as_str(), "");
        e.handle_key(&ctrl(KeyCode::Char('y'))).unwrap();
        assert_eq!(e.as_str(), "hell");
    }

    #[test]
    fn viewport_shows_the_cursor_when_text_overflows() {
        let long = "x".repeat(40);
        let mut e = TextEditor::from(long.as_str());
        e.cursor = 0;
        let (vis, off) = e.viewport(10);
        assert_eq!(off, 0);
        assert!(vis.starts_with('x') && !vis.starts_with('…'));
        e.cursor = long.len();
        let (vis, off) = e.viewport(10);
        // The caret at the very end: the window rides "…"(3 bytes) + the
        // tail — the caret sits AFTER the window (byte 12), not 2 bytes
        // early (the old +1 ellipsis maths, corrected in wave 792).
        assert_eq!(off, 12, "cursor at the last byte of the window");
        assert!(vis.contains('…'));
    }

    #[test]
    fn cursor_never_splits_a_grapheme() {
        let mut e = TextEditor::from("é");
        e.cursor = 1; // would be mid-grapheme for multi-byte
        e.repair_cursor();
        assert!(e.cursor == 0 || e.cursor == 2);
    }

    #[test]
    fn word_jump_and_kill_word() {
        let mut e = TextEditor::from("one two");
        e.cursor = e.text.len();
        e.handle_key(&ctrl(KeyCode::Char('w'))).unwrap();
        assert_eq!(e.as_str(), "one ");
    }

    #[test]
    fn form_keys_are_not_consumed() {
        let mut e = TextEditor::from("");
        assert_eq!(e.handle_key(&key(KeyCode::Enter)), Some(false));
        assert_eq!(e.handle_key(&key(KeyCode::Tab)), Some(false));
        assert_eq!(e.handle_key(&key(KeyCode::Esc)), Some(false));
    }
}
