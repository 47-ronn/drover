//! `TextEditor` — the input widget (ported from Herdr's
//! `src/client/shell/text_editor.rs`, Apache-2.0; see the commit message).
//!
//! What a real TUI input needs that a `String` + push/pop does not:
//! - a **cursor** that rides grapheme clusters (never lands mid-emoji),
//! - **editing keys** — arrows, home/end, word-jumps (ctrl+arrows and the
//!   readline twins ctrl+b/f), delete
//!   forward/backward, ctrl+k kill-to-end / ctrl+y yank, ctrl+u kill line,
//! - **replace-on-type** (a fresh field selects its content: typing replaces),
//! - a **viewport** — when the text outgrows the field width a stable
//!   window (`┌…mid…▏` style) paints the line: it STANDS while the caret
//!   moves inside it and scrolls its minimum only when the caret exits
//!   an edge (readline; the follow-the-caret port stays in the pure
//!   `viewport_slice` for the line-local consumers),
//! - **render** — text, cursor block, and (for multiline-likes) nothing more.
//!
//! Drover's modal forms (arm/send/pane/model/key) take `&mut String` today;
//! they will migrate to `TextEditor` field-by-field, starting with the
//! single-line ones.

use crossterm::event::{KeyCode, KeyEventKind, KeyModifiers};

#[derive(Clone, Debug, Default)]
pub struct TextEditor {
    text: String,
    cursor: usize,
    replace_on_type: bool,
    killed: String,
    /// The stable window's first painted column (cells) — the readline
    /// scroll offset (#38's owner option): the window stands while the
    /// caret moves inside it, scrolls its minimum when the caret exits
    /// an edge. A DISPLAY cache, not content: it settles at paint time
    /// (`viewport`), which is why it is a `Cell` — the render paths
    /// hold `&TextEditor`.
    window_col: std::cell::Cell<usize>,
}

impl PartialEq for TextEditor {
    /// Content equality: two editors carrying the same text, cursor,
    /// prefill mode and kill ring ARE the same editor no matter where
    /// their painted windows stand — the scroll offset is a paint
    /// artifact, never identity.
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
            && self.cursor == other.cursor
            && self.replace_on_type == other.replace_on_type
            && self.killed == other.killed
    }
}

impl Eq for TextEditor {}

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

/// The display width of a string in terminal cells: a cyrillic letter is
/// one cell, a CJK glyph two (the window's currency — wave 938). A char
/// without width (a control) carries zero: it never spends the budget.
fn str_cells(s: &str) -> usize {
    s.chars()
        .map(|c| unicode_width::UnicodeWidthChar::width(c).unwrap_or(0))
        .sum()
}

/// The herdr viewport, one source of truth: the visible slice of ONE
/// line of text with the cursor kept IN the window — the reference's
/// two passes (the #38 port): the backward pass takes pre-caret
/// columns up to the budget minus one, and the forward pass fills the
/// rest with the line's remainder. The caret is NOT nailed to the
/// window's right edge: the tail stays visible whenever one exists
/// (the 846 repro — Left x3 on a long cyrillic line used to jump the
/// window left and hide everything right of the caret; a caret at the
/// head of the line rides the whole tail). `TextEditor::viewport`
/// rides this for the whole field; the send form's payload rows
/// ride it line-locally (the letter's cursor line windows, the rest
/// ride whole and let the wrap math carry them).
///
/// The window is measured in DISPLAY COLUMNS (cells — a cyrillic letter
/// is one cell, a CJK glyph one char but TWO cells). The old char-count
/// pass painted ~2x the budget on wide text and clipped the row's right
/// neighbours (the hints after the input line); herdr's invariant —
/// `visible.width() <= width`, their `viewport` walks glyphs with
/// unicode_width — is the port's contract now (wave 938). Glyphs never
/// split: a glyph that does not fit whole stays out (their rule). The
/// returned cursor offset stays a BYTE offset into the returned string —
/// every consumer (`filter_line_spans`, the `\[1]` input line) slices `vis[..off]`,
/// and the editor keeps the cursor on a char boundary, so the painted
/// caret lands between the right glyphs.
#[must_use]
pub fn viewport_slice(text: &str, cursor: usize, width: u16) -> (String, u16) {
    let w = width.max(3) as usize;
    // Defensive: the editor keeps the cursor on a boundary, but a raw
    // caller (set_cursor from a fixture, a future feed) must not panic the
    // render — snap back to one (the 738 rule: the render never panics).
    let mut caret = cursor.min(text.len());
    while caret > 0 && !text.is_char_boundary(caret) {
        caret -= 1;
    }
    let total_cells = str_cells(text);
    if total_cells <= w {
        return (text.to_owned(), caret as u16);
    }
    let caret_cells = str_cells(&text[..caret]);
    // The leading … rides INSIDE the painted budget (wave 114/813), so
    // a cut head costs one column: the passes run on w-1 then. A cut
    // head exists iff the pre-caret content cannot fit the budget
    // (herdr's backward pass just runs out there).
    let head_cut = caret_cells >= w;
    let budget = if head_cut { w - 1 } else { w };
    // The caret's columns in the text part: the backward pass leaves at
    // least one budget column for the forward pass.
    let back_cells = caret_cells.min(budget - 1);
    let fwd_budget = budget - back_cells;
    // herdr's backward pass: the maximal run of trailing glyphs whose
    // cells fit the budget — a wide glyph that straddles the cut stays
    // out WHOLE (their `next >= width` break).
    let mut start_byte = caret;
    let mut acc = 0usize;
    for (i, c) in text[..caret].char_indices().rev() {
        let cw = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
        if acc + cw > back_cells {
            break;
        }
        acc += cw;
        start_byte = i;
    }
    // herdr's forward pass: glyphs ride while they fit WHOLE (a glyph
    // fitting exactly is included, their `used > width` breaks after it).
    let mut end_byte = caret;
    let mut fwd = 0usize;
    for (i, c) in text[caret..].char_indices() {
        let cw = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
        if fwd + cw > fwd_budget {
            break;
        }
        fwd += cw;
        end_byte = caret + i + c.len_utf8();
    }
    let mut s = String::new();
    if start_byte > 0 {
        s.push('…');
    }
    s.push_str(&text[start_byte..end_byte]);
    let head = if start_byte > 0 { '…'.len_utf8() } else { 0 };
    // The cursor's byte offset WITHIN the window. The ellipsis rides its
    // REAL byte width: the old +1 put the caret block 2 bytes left of the
    // true cursor in every ellipsised window (found by the compose-line
    // render pin, wave 792 — a display bug shared by every viewported
    // field, not a new one).
    let off = (text[start_byte..caret].len() + head).min(s.len()) as u16;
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

    /// `new` for a VERBATIM field: a prefilled LETTER body — newlines
    /// survive as `\n` (the payload's contract, `insert_verbatim`), the
    /// replace-on-type prefill semantics stay `new`'s (the first
    /// keystroke replaces, the 136 family). This is the resend arm's
    /// constructor: the resend prefills the stored letter, rows and all.
    #[must_use]
    pub fn new_verbatim(text: &str, replace_on_type: bool) -> Self {
        let mut editor = Self::default();
        editor.insert_verbatim(text);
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
        // Insertion/deletion can join clusters across the edit: snap the
        // cursor forward to the next char boundary (never leave an
        // insertion offset inside a glyph). The old dead `idx` loop that
        // "prepared" a boundary here computed and discarded its result —
        // the find below was always the whole contract (the wave-1012
        // truth).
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

    /// Handle one key. TRUE = the key belongs to the editor's grammar —
    /// typing, kills, caret motion — and the caller may re-filter or
    /// re-clamp on it. FALSE = a foreign key: Enter/Tab/Esc (the caller's
    /// form actions, never editing) or a key the editor does not know
    /// (F-keys, paging). The old `Option<bool>` never carried None — the
    /// "None = not an editing key" promise was dead since birth and its
    /// `.is_some()` readers were vacuous (the wave-1012 truth).
    pub fn handle_key(&mut self, key: &crossterm::event::KeyEvent) -> bool {
        if key.kind != KeyEventKind::Press {
            return false;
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
            // The readline twins of the ctrl-arrows above (the same
            // word_boundary halves): ctrl+b/f are ADVERTISED word steps in
            // three places — the F1 help ("ctrl+b/f word step"), the README's
            // input-line row, and the screen router's arm ("the editor takes
            // it in both regimes") — and the editor refused them all (a
            // documented dead key, the wave-637 End class: the frame's words
            // name a key the code must own).
            KeyCode::Char('b') if ctrl => {
                self.cursor = self.word_boundary(true);
            }
            KeyCode::Char('f') if ctrl => {
                self.cursor = self.word_boundary(false);
            }
            KeyCode::Left => self.cursor = self.previous(),
            KeyCode::Right => self.cursor = self.next(),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.text.len(),
            KeyCode::Char(c) if !ctrl => {
                // A typed char is the editor's grammar EVEN when it only
                // replaced an EMPTY prefill: the old `changed` bool
                // (`!replace_on_type || !text.is_empty()`) answered false
                // there, and a caller reading it as "was this an edit key"
                // would miss the field's first keystroke (the wave-1012
                // grammar contract). The re-filter decision needs "was
                // this an edit key", not "did bytes move".
                self.insert(&c.to_string());
                handled = true;
            }
            KeyCode::BackTab | KeyCode::Tab | KeyCode::Enter | KeyCode::Esc => {
                handled = false;
            }
            _ => handled = false,
        }
        handled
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
    ///
    /// The readline-STABLE window (BACKLOG #38's owner option): the
    /// window's first column rides the editor (`window_col`) and a paint
    /// scrolls it only when the caret has EXITED the painted span — small
    /// caret steps move the block INSIDE a standing window (the 846 pain:
    /// every mid-line backstep used to repaint the whole window around
    /// the caret, hiding what the operator was reading). The scroll is
    /// the MINIMUM that restores visibility; the end of the line pulls
    /// the window back so the tail fills it. The column economics are
    /// the port's (114/813): a cut head pays the leading `…` from the
    /// budget, glyphs never split, widths are cells. The returned offset
    /// stays a BYTE offset into the returned string (the consumers slice
    /// `vis[..off]`). The stateless follow-the-caret port
    /// (`viewport_slice`) stays for the line-local consumers.
    #[must_use]
    pub fn viewport(&self, width: u16) -> (String, u16) {
        let w = width.max(3) as usize;
        // Defensive boundary snap first: every column below is measured
        // from a char boundary (the render never panics, the 738 rule).
        let mut caret = self.cursor.min(self.text.len());
        while caret > 0 && !self.text.is_char_boundary(caret) {
            caret -= 1;
        }
        let total = str_cells(&self.text);
        if total <= w {
            self.window_col.set(0);
            return (self.text.clone(), caret as u16);
        }
        // The stable column: carried from the last paint, clamped to the
        // tail, then to the caret's edges (scroll its MINIMUM).
        let caret_cells = str_cells(&self.text[..caret]);
        let mut s = self.window_col.get().min(total - (w - 1));
        if caret_cells < s {
            s = caret_cells;
        }
        let max_vis = if s == 0 { w } else { s + (w - 1) };
        if caret_cells > max_vis {
            s = caret_cells - (w - 1);
        }
        self.window_col.set(s);
        // The paint starts at the first glyph boundary at or after `s` —
        // a wide glyph straddling the cut stays out WHOLE (herdr's rule).
        // The clamp above (s ≤ total-(w-1) ≤ total-2) guarantees the walk
        // finds one; the fallback keeps the 738 promise anyway.
        let mut acc = 0usize;
        let mut start_byte = self.text.len();
        for (i, c) in self.text.char_indices() {
            if acc >= s {
                start_byte = i;
                break;
            }
            acc += unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
        }
        if start_byte == self.text.len() && !self.text.is_empty() {
            start_byte = self.text.char_indices().next_back().map_or(0, |(i, _)| i);
        }
        // The first glyph always rides (the budget is ≥ 2, a glyph ≤ 2);
        // the rest ride whole while they fit.
        let budget = if s > 0 { w - 1 } else { w };
        let mut end_byte = start_byte;
        let mut painted = 0usize;
        for (i, c) in self.text[start_byte..].char_indices() {
            let cw = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
            if painted > 0 && painted + cw > budget {
                break;
            }
            painted += cw;
            end_byte = start_byte + i + c.len_utf8();
        }
        let head = if s > 0 { '…'.len_utf8() } else { 0 };
        let mut vis = String::new();
        if s > 0 {
            vis.push('…');
        }
        vis.push_str(&self.text[start_byte..end_byte.max(start_byte)]);
        let off = (head + self.text[start_byte..caret].len()).min(vis.len()) as u16;
        (vis, off)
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
    fn new_verbatim_prefills_a_multiline_letter_with_replace_on_type() {
        // The resend arm's constructor: the stored letter's rows survive
        // the prefill (new() folds them), and the 136 semantics hold —
        // the first keystroke replaces the whole letter.
        let e = TextEditor::new_verbatim("line one\nline two", true);
        assert_eq!(e.as_str(), "line one\nline two", "the rows ride");
        assert_eq!(e.cursor(), "line one\nline two".len());
        let mut e = e;
        e.handle_key(&KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE));
        assert_eq!(e.as_str(), "x", "the first keystroke replaces");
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
        // Wave 813: the WHOLE window — leading `…` included — holds the
        // budget (34 columns): the ellipsis rides INSIDE it, not on top
        // (the old +1 overflowed every tight surface by one column).
        assert_eq!(vis.chars().count(), 34, "… + the 33-char window");
        // Wave 792: the offset is the cursor's BYTE offset inside the
        // window — the ellipsis rides its real 3 bytes (the old +1 put the
        // caret block 2 bytes left of the true cursor in every ellipsised
        // window). Cursor 59 = window byte 35 (… is 3, 32 x before the
        // caret, the tail's last x rides RIGHT of it — the #38 port).
        assert_eq!(cur, 35, "the caret sits on the true cursor: {vis}");
        // The #38 port (herdr's forward pass): the tail is not hidden —
        // the line's column 59 (the char after the caret's column 58...
        // the caret sits BEFORE it) rides in the window: exactly one
        // budget column of the remainder is visible.
        assert_eq!(&vis[cur as usize..], "x", "the tail stays visible: {vis}");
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

    /// The window is measured in COLUMNS, not bytes (cyrillic doubles the
    /// byte count, not the width): the old byte math painted ~half the
    /// budget on cyrillic and cut the visible tail ~2x early — every typed
    /// surface (filters, forms, the [1] input line) shared the defect.
    #[test]
    fn cyrillic_window_holds_columns_not_bytes() {
        let line = "ж".repeat(40); // 40 columns, 80 bytes
        let (vis, off) = viewport_slice(&line, line.len(), 20);
        // The #38 port: `…` + 18 pre-caret chars (the backward pass
        // keeps one budget column for the forward pass) — the caret
        // sits at the line's END, so there is no tail to fill it: the
        // painted window is honestly one short of 20 (herdr shows the
        // same painted width at a line-end caret). Old: 1+19 with the
        // caret nailed to the edge.
        assert_eq!(vis.chars().count(), 19, "window: {vis}");
        assert!(vis.starts_with('…'), "the head is hidden: {vis}");
        assert!(vis.chars().skip(1).all(|c| c == 'ж'), "window: {vis}");
        // The caret rides its true edge — the very end of the window
        // (nothing exists right of it).
        assert_eq!(off as usize, vis.len(), "caret at the edge: {vis}");
    }

    /// The #38 port of herdr's forward pass — the 846 live repro: the
    /// caret is NOT nailed to the window's right edge. A long cyrillic
    /// line with the caret three columns from the end (Left x3 from
    /// the tail) keeps tail columns visible right of the caret; a
    /// caret at the line's HEAD rides the whole remainder (no leading
    /// ellipsis at all).
    #[test]
    fn the_viewport_keeps_the_tail_visible_right_of_the_caret() {
        let line = "п".repeat(96); // the 846 shape: a long cyrillic prompt
        let caret = line.len() - 3; // Left x3 from the end: column 93
        let (vis, off) = viewport_slice(&line, caret, 34);
        assert!(vis.starts_with('…'), "the head is cut: {vis}");
        // … + 32 pre-caret + 1 tail column = the full 34-column budget:
        // the backward pass reserved the tail its column.
        assert_eq!(vis.chars().count(), 34, "window: {vis}");
        // The caret's byte offset in the window: … (3 bytes) + 32
        // cyrillic chars (2 bytes each) — the caret rides its TRUE
        // spot (column 32 of the text part), not the edge.
        assert_eq!(off as usize, 3 + 64, "the caret in the window: {vis}");
        assert_eq!(
            vis.chars().skip(1 + 32).count(),
            1,
            "one tail column rides right of the caret: {vis}"
        );
        // The caret at the HEAD: no ellipsis, the whole remainder.
        let (vis, off) = viewport_slice(&line, 0, 34);
        assert!(!vis.starts_with('…'), "nothing is hidden: {vis}");
        assert_eq!(off, 0, "the caret is the window's head");
        assert_eq!(vis.chars().count(), 34, "the whole budget is tail: {vis}");
    }

    /// A cyrillic query that FITS its budget rides whole: the old
    /// byte-vs-column fast path sent it down the scrolled path, painting a
    /// phantom leading `…` and dropping the tail of the operator's own
    /// query.
    #[test]
    fn fitting_cyrillic_rides_whole_without_phantom_ellipsis() {
        let q = "проверка-сборки-продакшена"; // 26 chars, 49 bytes — fits 34 cols
        let (vis, off) = viewport_slice(q, q.len(), 34);
        assert_eq!(vis, q, "the whole query rides: {vis}");
        assert_eq!(off as usize, q.len(), "caret at the end");
    }

    /// The painted caret splits the cyrillic window at the TRUE glyph:
    /// the window follows the caret, so an ellipsis'd caret sits at the
    /// right edge (nothing right of it), and a mid-window caret splits the
    /// no-ellipsis window into the exact left/right char runs (what
    /// `filter_line_spans` paints as `left ▕ right`).
    #[test]
    fn cyrillic_caret_splits_the_window_at_the_true_glyph() {
        let line = "ж".repeat(40);
        // Caret at the end: the window follows, the caret rides the edge.
        let (vis, off) = viewport_slice(&line, line.len(), 20);
        assert_eq!(
            off as usize,
            vis.len(),
            "ellipsis'd caret at the edge: {vis}"
        );
        // Mid-window caret (char 15, byte 30): no ellipsis, exact split.
        let (vis, off) = viewport_slice(&line, 30, 20);
        assert!(!vis.starts_with('…'), "mid window shows the head: {vis}");
        let left = &vis[..off as usize];
        let right = &vis[off as usize..];
        assert_eq!(left.chars().count(), 15, "left run: {vis}");
        assert_eq!(right.chars().count(), 5, "right run: {vis}");
        assert_eq!(format!("{left}{right}"), vis, "reconstructs the window");
    }

    /// The window speaks DISPLAY COLUMNS (the herdr invariant, wave 938):
    /// on a CJK line (one char = two cells) the old char-count window
    /// painted ~2x the budget and clipped the row's right neighbours.
    /// Pinned: the painted window never exceeds the budget, glyphs stay
    /// whole, and the caret rides its true spot.
    #[test]
    fn wide_line_window_holds_cells_not_chars() {
        let line = "日".repeat(100); // 100 chars = 200 cells
        let (vis, off) = viewport_slice(&line, line.len(), 34);
        let painted = unicode_width::UnicodeWidthStr::width(vis.as_str());
        assert!(painted <= 34, "the window fits its budget: {vis}");
        // The 33-cell budget (head cut): the backward pass takes 16
        // glyphs (32 cells), and the one leftover column cannot hold a
        // 2-cell glyph — the window is honestly one column short (the
        // cyrillic line-end pin's shape), every glyph whole.
        assert_eq!(painted, 33, "… + 16 whole glyphs: {vis}");
        assert!(vis.starts_with('…'), "the head is cut: {vis}");
        assert!(
            vis.chars().skip(1).all(|c| c == '日'),
            "glyphs are never split: {vis}"
        );
        assert_eq!(off as usize, vis.len(), "caret at the edge: {vis}");

        // A mid-line caret before an ASCII tail: the 1-cell tail char
        // rides RIGHT of the caret (the 846 contract in cells); the next
        // wide glyph would not fit and stays out WHOLE.
        let line = format!("{}SEND", "日".repeat(100));
        let caret = 100 * "日".len(); // before `SEND`
        let (vis, off) = viewport_slice(&line, caret, 34);
        let painted = unicode_width::UnicodeWidthStr::width(vis.as_str());
        assert_eq!(
            painted, 34,
            "… + 16 glyphs + the S = the full budget: {vis}"
        );
        assert_eq!(
            &vis[off as usize..],
            "S",
            "one tail column rides right of the caret: {vis}"
        );
    }

    /// herdr's own sweep (their `viewport_and_render_are_pure_and_
    /// grapheme_safe`): every width x every caret on a mixed narrow/wide
    /// line — the painted window fits the budget, the offset stays on a
    /// char boundary, left+right reconstruct the window.
    #[test]
    fn the_window_fits_its_budget_at_every_width_and_caret() {
        let line = format!("ab{}tail", "日".repeat(30)); // 2 + 60 + 4 cells
        let len = line.len();
        let mid = 2 + "日".len() * 15; // inside the wide run
        for w in [3u16, 8, 20, 34, 80] {
            for caret in [0usize, 2, mid, len - 4, len] {
                let (vis, off) = viewport_slice(&line, caret, w);
                assert!(
                    unicode_width::UnicodeWidthStr::width(vis.as_str()) <= usize::from(w),
                    "window {w} holds the paint: {vis}"
                );
                assert!(vis.is_char_boundary(off as usize), "{vis} @ {off}");
                assert_eq!(
                    format!("{}{}", &vis[..off as usize], &vis[off as usize..]),
                    vis,
                    "left + right reconstruct the window"
                );
            }
        }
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

    /// Wave 1047 (the 637 class): ctrl+b/f are ADVERTISED word steps — the
    /// F1 help ("ctrl+b/f word step"), the README's input-line row and the
    /// screen router's arm all speak them, and the editor refused them all
    /// (a documented dead key: the router fed the editor, the editor's
    /// `_ => handled = false` dropped it, the caret never moved). The fix
    /// makes the advertised grammar REAL — the same word_boundary halves as
    /// the ctrl-arrows, byte-for-byte the same landings.
    #[test]
    fn ctrl_b_and_f_step_words_like_their_arrow_twins() {
        // b lands on the word's FIRST char (vim `b`), f on the word's END
        // (vim `e`-like) — exactly the ctrl+←/→ landings on the same line.
        let mut e = TextEditor::from("one two three");
        e.cursor = e.text.len();
        assert!(
            e.handle_key(&ctrl(KeyCode::Char('b'))),
            "b is the editor's grammar"
        );
        assert_eq!(
            &e.as_str()[e.cursor()..],
            "three",
            "b lands on the word's head"
        );
        assert!(e.handle_key(&ctrl(KeyCode::Char('b'))));
        assert_eq!(&e.as_str()[e.cursor()..], "two three");
        // f walks back forward, to the same spot the ctrl-arrows take.
        assert!(e.handle_key(&ctrl(KeyCode::Char('f'))));
        assert_eq!(
            &e.as_str()[e.cursor()..],
            " three",
            "f lands at the word's end"
        );
        // The arrow twins ride the same boundaries — one grammar, two hands.
        let mut a = TextEditor::from("one two three");
        a.cursor = a.text.len();
        a.handle_key(&ctrl(KeyCode::Left));
        a.handle_key(&ctrl(KeyCode::Left));
        a.handle_key(&ctrl(KeyCode::Right));
        assert_eq!(a.cursor, e.cursor, "the arrows land where b/f land");
        assert_eq!(
            a.as_str(),
            "one two three",
            "stepping moves the caret, not the text"
        );
        // The ends clamp: b at the head stays, f at the tail stays — never
        // a panic, never a move past the line.
        let mut e = TextEditor::from("word");
        assert!(e.handle_key(&ctrl(KeyCode::Char('b'))));
        assert_eq!(e.cursor, 0, "b at the head clamps");
        assert!(e.handle_key(&ctrl(KeyCode::Char('b'))));
        assert_eq!(e.cursor, 0, "b stays clamped");
        e.cursor = e.text.len();
        assert!(e.handle_key(&ctrl(KeyCode::Char('f'))));
        assert_eq!(e.cursor, e.text.len(), "f at the tail clamps");
        // The cyrillic fixture (the 846 vocabulary) — the same word rule.
        // f from the LAST word's head runs past its end: the tail clamps.
        let mut e = TextEditor::from("раз два три");
        e.cursor = e.text.len();
        assert!(e.handle_key(&ctrl(KeyCode::Char('b'))));
        assert_eq!(&e.as_str()[e.cursor()..], "три");
        assert!(e.handle_key(&ctrl(KeyCode::Char('f'))));
        assert_eq!(
            e.cursor(),
            e.text.len(),
            "f over the last word lands at the tail"
        );
        // The mid-line landing (the arrow test's own): b, b, then f lands
        // before the following space.
        let mut e = TextEditor::from("раз два три");
        e.cursor = e.text.len();
        assert!(e.handle_key(&ctrl(KeyCode::Char('b'))));
        assert!(e.handle_key(&ctrl(KeyCode::Char('b'))));
        assert_eq!(&e.as_str()[e.cursor()..], "два три");
        assert!(e.handle_key(&ctrl(KeyCode::Char('f'))));
        assert_eq!(&e.as_str()[e.cursor()..], " три");
    }

    /// The word vocabulary on CYRILLIC text (found live on the compose
    /// line, wave 846: the word class had zero multibyte pins —
    /// `is_alphanumeric` covers cyrillic, but nothing pinned it, so the
    /// product's main keyboard had an unpinned editing word). Kill-word
    /// takes exactly the trailing word run; ctrl-arrows step whole runs;
    /// a hyphen is a boundary (the same word rule as ASCII).
    #[test]
    fn cyrillic_words_kill_and_step_like_ascii_words() {
        let mut e = TextEditor::new("проверка-строки ввода", false);
        e.set_cursor(e.len());
        // ctrl+w kills ONE trailing word run («ввода»), the space stays.
        assert!(e.handle_key(&ctrl(KeyCode::Char('w'))));
        assert_eq!(e.as_str(), "проверка-строки ");
        // The next kill crosses the space, takes the run «строки» and the
        // space, and stops at the hyphen — a boundary, it stays (the same
        // word rule as ASCII `foo-bar`).
        assert!(e.handle_key(&ctrl(KeyCode::Char('w'))));
        assert_eq!(e.as_str(), "проверка-");
        // ctrl+Left steps to a word's FIRST char (vim `b`: from inside
        // «три» the caret lands on «т», not past the space).
        let mut e = TextEditor::new("раз два три", false);
        e.set_cursor(e.len());
        assert!(e.handle_key(&ctrl(KeyCode::Left)));
        assert_eq!(
            e.as_str(),
            "раз два три",
            "stepping moves the caret, not the text"
        );
        assert_eq!(&e.as_str()[e.cursor()..], "три");
        assert!(e.handle_key(&ctrl(KeyCode::Left)));
        assert_eq!(&e.as_str()[e.cursor()..], "два три");
        // ctrl+Right steps to a word's END (vim `e`-like: it lands before
        // the following space).
        assert!(e.handle_key(&ctrl(KeyCode::Right)));
        assert_eq!(&e.as_str()[e.cursor()..], " три");
    }

    #[test]
    fn types_and_edits_at_cursor() {
        let mut e = TextEditor::new("", false);
        assert!(e.handle_key(&key(KeyCode::Char('h'))));
        assert!(e.handle_key(&key(KeyCode::Char('i'))));
        assert_eq!(e.as_str(), "hi");
        assert_eq!(e.cursor(), 2);
        e.handle_key(&key(KeyCode::Left));
        e.handle_key(&key(KeyCode::Char('!')));
        assert_eq!(e.as_str(), "h!i");
    }

    #[test]
    fn replace_on_type_types_over_initial_content() {
        let mut e = TextEditor::new("placeholder", true);
        e.handle_key(&key(KeyCode::Char('x')));
        assert_eq!(e.as_str(), "x", "typing replaced the initial content");
    }

    #[test]
    fn backspace_on_a_prefill_commits_it_to_editing() {
        // The wave-135 dogfood trap: the form prefills "on agent" with the
        // selected agent; BSpace is an EDIT — the prefill is kept and the
        // next keystroke appends, it must not nuke the field.
        let mut e = TextEditor::new("kkk", true);
        e.handle_key(&key(KeyCode::Backspace));
        assert_eq!(e.as_str(), "kk", "backspace edited the prefill");
        e.handle_key(&key(KeyCode::Char('l')));
        assert_eq!(e.as_str(), "kkl", "typing appends after an edit");
        // And a FRESH prefill still replaces on the first keystroke.
        let mut f = TextEditor::new("kkk", true);
        f.handle_key(&key(KeyCode::Char('l')));
        assert_eq!(f.as_str(), "l", "typing replaced the fresh prefill");
    }

    #[test]
    fn backspace_delete_kill_and_yank() {
        let mut e = TextEditor::from("hello");
        e.cursor = e.text.len();
        // ctrl+k at the end kills "" (empty kill ring entry).
        e.handle_key(&ctrl(KeyCode::Char('k')));
        assert_eq!(e.as_str(), "hello");
        // backspace deletes "o" (a delete, NOT a kill — yank won't restore).
        e.handle_key(&key(KeyCode::Backspace));
        assert_eq!(e.as_str(), "hell");
        // yank restores the last KILL: "" → still "hell".
        e.handle_key(&ctrl(KeyCode::Char('y')));
        assert_eq!(e.as_str(), "hell");
        // …but a real kill IS restorable: kill the line, yank it back.
        e.handle_key(&ctrl(KeyCode::Char('u')));
        assert_eq!(e.as_str(), "");
        e.handle_key(&ctrl(KeyCode::Char('y')));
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
        // The readline-stable window (#38): the caret EXITED the head
        // window [0,10), so the scroll is the MINIMUM that restores it —
        // 40 − (10−1) = 31. The painted window is `…` + 9 glyphs, and the
        // caret rides its TRUE spot at the window's RIGHT edge (byte 12 =
        // …(3) + 9 x). The old two-pass port kept one budget column for a
        // forward fill and painted the caret one short (11) — there was
        // no tail to fill it, so the edge was the honest spot all along.
        assert_eq!(off, 12, "caret at the standing window's right edge: {vis}");
        assert!(vis.contains('…'));
    }

    /// THE #38 contract: the window STANDS while the caret walks inside
    /// it — small backsteps move the block over the SAME painted text
    /// instead of repainting the whole window around the caret (the 846
    /// pain). The scroll wakes only when the caret exits an edge, and
    /// then by its MINIMUM.
    #[test]
    fn the_window_stands_while_the_caret_walks_inside_it() {
        let long: String = (0..40).map(|i| char::from(b'a' + (i % 26))).collect();
        let mut e = TextEditor::from(long.as_str());
        e.set_cursor(long.len());
        let (vis, off) = e.viewport(10);
        assert_eq!(vis, "…fghijklmn", "the tail window: {vis}");
        assert_eq!(off, 12, "caret at the right edge");
        // Five left steps land the caret at column 35 — INSIDE the
        // standing window: the same glyphs, the block walked back.
        for _ in 0..5 {
            e.handle_key(&key(KeyCode::Left));
        }
        let (vis, off) = e.viewport(10);
        assert_eq!(vis, "…fghijklmn", "the window stood still: {vis}");
        assert_eq!(off, 7, "the caret walked 5 columns back INSIDE the window");
        // Five more steps push the caret PAST the left edge (column 30):
        // the scroll wakes at its minimum — one column — and the caret
        // sits at the window's first painted glyph.
        for _ in 0..5 {
            e.handle_key(&key(KeyCode::Left));
        }
        let (vis, off) = e.viewport(10);
        assert_eq!(vis, "…efghijklm", "the window scrolled its minimum: {vis}");
        assert_eq!(off, 3, "the caret rides the window's head glyph");
    }

    /// Typing AT the window's right edge pushes the caret out one column
    /// per char: the scroll wakes at its minimum each time and the caret
    /// rides the edge again (readline's one-column creep).
    #[test]
    fn typing_at_the_right_edge_scrolls_one_column_per_char() {
        let long = "x".repeat(38);
        let mut e = TextEditor::from(long.as_str());
        e.set_cursor(long.len());
        let (_, off) = e.viewport(10);
        assert_eq!(off, 12, "caret at the right edge");
        e.handle_key(&key(KeyCode::Char('a')));
        let (vis, off) = e.viewport(10);
        assert_eq!(vis, "…xxxxxxxxa", "one column of scroll: {vis}");
        assert_eq!(off, 12, "the caret back at the right edge");
        e.handle_key(&key(KeyCode::Char('b')));
        let (vis, off) = e.viewport(10);
        assert_eq!(vis, "…xxxxxxxab", "another column: {vis}");
        assert_eq!(off, 12);
    }
    /// A shrinking line pulls the window back so the TAIL fills it —
    /// the window never hangs over blank columns past the line's end.
    #[test]
    fn a_shrinking_line_pulls_the_window_back_to_the_tail() {
        let long: String = (0..40).map(|i| char::from(b'a' + (i % 26))).collect();
        let mut e = TextEditor::from(long.as_str());
        e.set_cursor(long.len());
        let _ = e.viewport(10); // the tail window: "…fghijklmn"
        for _ in 0..5 {
            e.handle_key(&key(KeyCode::Backspace)); // delete backward ×5
        }
        assert_eq!(e.as_str().chars().count(), 35);
        let (vis, off) = e.viewport(10);
        assert_eq!(vis, "…abcdefghi", "the tail fills the window: {vis}");
        assert_eq!(off, 12, "the caret rides the line's end at the right edge");
    }

    /// Wide glyphs never split: the standing window paints WHOLE glyphs
    /// (a straddling cut skips it), the offset lands between glyphs.
    #[test]
    fn the_standing_window_never_splits_a_wide_glyph() {
        let long = "日".repeat(30); // 30 glyphs = 60 cells = 180 bytes
        let mut e = TextEditor::from(long.as_str());
        e.set_cursor(60); // glyph 20's boundary (each 日 is 3 bytes / 2 cells)
        let (vis, off) = e.viewport(10);
        // The minimum scroll to show cell 40 is 31 — inside glyph 15's
        // span, so the paint snaps forward to the first WHOLE glyph at
        // or after the cut (glyph 16) and paints the whole glyphs that
        // fit the 9-cell budget: four. The caret (glyph 20) sits right
        // after the 4th painted glyph — between whole glyphs.
        assert_eq!(vis, "…日日日日", "whole glyphs only: {vis}");
        assert_eq!(off, 3 + 12, "the caret between whole glyphs");
    }

    /// Content equality ignores the window cache: two editors with the
    /// same text and cursor are the same editor wherever their windows
    /// stand (the scroll offset is a paint artifact, never identity).
    #[test]
    fn equal_content_is_equal_regardless_of_the_painted_window() {
        let long = "x".repeat(40);
        let a = TextEditor::from(long.as_str());
        let b = a.clone();
        let _ = a.viewport(10); // a's window walked to the tail
        assert_eq!(a, b, "the window cache is display state, not content");
        assert_eq!(b, a);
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
        e.handle_key(&ctrl(KeyCode::Char('w')));
        assert_eq!(e.as_str(), "one ");
    }

    #[test]
    fn form_keys_are_not_consumed() {
        let mut e = TextEditor::from("");
        assert!(!e.handle_key(&key(KeyCode::Enter)));
        assert!(!e.handle_key(&key(KeyCode::Tab)));
        assert!(!e.handle_key(&key(KeyCode::Esc)));
    }

    /// The return CONTRACT (wave 1012): TRUE = the key is the editor's
    /// grammar (the caller may re-filter/re-clamp); FALSE = foreign — the
    /// form-action family (Enter/Tab/BackTab/Esc) and keys the editor does
    /// not know (F-chords, paging, a non-Press kind). The old `Option`
    /// never carried None; its `.is_some()` readers were vacuous — this
    /// pin holds the honest two-word answer instead.
    #[test]
    fn the_editor_answers_true_for_its_grammar_and_false_for_foreign_keys() {
        let mut e = TextEditor::from("word");
        e.set_cursor(e.len());
        // Grammar: typing, kills, caret, yank.
        assert!(e.handle_key(&key(KeyCode::Char('!'))));
        assert!(e.handle_key(&key(KeyCode::Backspace)));
        assert!(e.handle_key(&key(KeyCode::Delete)));
        assert!(e.handle_key(&key(KeyCode::Left)));
        assert!(e.handle_key(&key(KeyCode::Right)));
        assert!(e.handle_key(&key(KeyCode::Home)));
        assert!(e.handle_key(&key(KeyCode::End)));
        assert!(e.handle_key(&ctrl(KeyCode::Char('w'))));
        assert!(e.handle_key(&ctrl(KeyCode::Char('a'))));
        assert!(e.handle_key(&ctrl(KeyCode::Char('e'))));
        assert!(e.handle_key(&ctrl(KeyCode::Left)));
        // Foreign: the form actions and the keys the editor does not know.
        assert!(!e.handle_key(&key(KeyCode::Enter)));
        assert!(!e.handle_key(&key(KeyCode::Tab)));
        assert!(!e.handle_key(&key(KeyCode::BackTab)));
        assert!(!e.handle_key(&key(KeyCode::Esc)));
        assert!(!e.handle_key(&key(KeyCode::F(3))));
        assert!(!e.handle_key(&key(KeyCode::PageDown)));
        let mut release = KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE);
        release.kind = KeyEventKind::Release;
        assert!(!e.handle_key(&release), "a non-Press kind is not grammar");
    }

    /// The first keystroke into an EMPTY replace_on_type field is GRAMMAR:
    /// it replaced the (empty) prefill and committed the field — the old
    /// `changed` bool answered false there (`!replace_on_type ||
    /// !text.is_empty()`), lying to any caller that read the answer as
    /// "was this an edit key". Typing into a NON-empty prefill (a real
    /// replace) and into a plain field stays true.
    #[test]
    fn the_first_char_into_an_empty_replace_on_type_field_is_grammar() {
        let mut e = TextEditor::new("", true);
        assert!(e.handle_key(&key(KeyCode::Char('x'))));
        assert_eq!(e.as_str(), "x", "the keystroke landed");
        assert!(!e.replace_on_type, "the empty prefill is committed");
        // The non-empty replace and the plain field keep their true.
        let mut f = TextEditor::new("prefill", true);
        assert!(f.handle_key(&key(KeyCode::Char('y'))));
        assert_eq!(f.as_str(), "y");
        let mut g = TextEditor::from("plain");
        assert!(g.handle_key(&key(KeyCode::Char('z'))));
    }
}
