//! Copy mode (the herdr P1.1 lesson): read-only cursor + selection over the
//! pane's captured lines, so text can be yanked out of the terminal without
//! re-typing. This module is the PURE layer — no UI, no I/O; key routing and
//! rendering live in `ui.rs`, tests pin every motion and boundary here.
//!
//! Keys (screen view): ctrl+y / F2 enter · h/j/k/l or arrows move ·
//! w/b/e/0/$ word & line motions · PgUp/PgDn page · g/G top/bottom ·
//! v toggle selection · shift+arrows extend · y yank (OSC52) ·
//! o open the link under the cursor (its mouse twin: ctrl-motion
//! underlines the link, ctrl-click opens it) · esc exit.
//! Selection is character-wise, INCLUSIVE of the cursor cell; `selection_range`
//! returns `(start, end_inclusive)`, ordered.
//!
//! Columns are in CHARS (not bytes, not display cells): pane text is rendered
//! verbatim, wide glyphs are the terminal's problem; slicing stays UTF-8 safe.
//! The CURSOR, though, lives in the visible columns (wave 932, BACKLOG #41):
//! viewport motions (`h/l/0/$/w/b/e`, rows) clamp to the pane's paint width —
//! the herdr law `col ≤ width−1` translated into char space, because the pane's
//! line is unbounded while the viewport is not. On a wide-glyph row a char
//! counts 2 cells, so the ceiling is `row_window_end`, not the char length —
//! the old char-only ceiling let the cursor walk past the right edge where
//! `hslice_line` drops it: `h/l` looked dead at the tail while the cursor
//! still moved. Search is the one honest way past the window: its landing
//! stays truthful to the text and the PAINT parks the cell on the last
//! visible glyph instead of dropping it.

use crate::ui::{toast, Ui};
use anyhow::Result;
use crossterm::event::KeyEvent;
use crossterm::event::{KeyCode, KeyModifiers};

/// A position in the captured text. `col` is a char index into `lines[row]`,
/// clamped to the last char (`len - 1`, `0` on empty lines).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, PartialOrd, Ord)]
pub struct Pos {
    pub row: usize,
    pub col: usize,
}

/// Cursor + optional selection anchor. `anchor == None` → no selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CopyState {
    pub cursor: Pos,
    pub anchor: Option<Pos>,
    /// `V` — the selection covers WHOLE lines (vim linewise visual).
    pub linewise: bool,
}

/// The copy-mode footer's key list, sized to the line it paints on. Wave
/// 647 (live find): the full list is 139 columns + the `copy ▏` prefix,
/// while the STANDARD 150×44 input line is 125 — the tail clipped and
/// the exit contract (`esc exit`) was invisible (`…y yank · e`); wave 75
/// made the search STATE ride first but the keys still lost their tail.
/// Three honest tiers — every key stays, the verb glosses go first. The
/// full keys live in HELP (F1) whatever the tier; every tier ENDS with the
/// way out.
pub fn footer_keys(budget: usize) -> &'static str {
    const FULL: &str = " hjkl/arrows move · PgUp/PgDn · g/G · / ? search · n/N next/prev · v select · V lines · shift+arrows extend · y yank · o open link · esc exit";
    const COMPACT: &str =
        " hjkl/arrows · PgUp/PgDn · g/G · / ? · n/N · v select · shift+arrows · y yank · o open · esc exit";
    const MIN: &str = " hjkl · v select · y yank · esc exit";
    if budget >= FULL.chars().count() {
        FULL
    } else if budget >= COMPACT.chars().count() {
        COMPACT
    } else {
        MIN
    }
}

/// The footer body for the columns the keys actually have (the `copy ▏`
/// prefix and the hit indicator keep theirs first): a tier that fits
/// rides WHOLE — byte-stable at every standard width; a tier wider than
/// the line yields WHOLE SEGMENTS (`verbs_line`) with the way out kept.
/// Wave 950 (live find at 60×16, the 944 class): the MIN tier itself is
/// 36 columns while the input line there is 34 — the raw paint clipped
/// `esc exit` invisible (`…y yank ·`), and a surface whose exit word is
/// cut lies about the keys.
pub fn footer_line(budget: usize) -> String {
    let tier = footer_keys(budget);
    if tier.chars().count() <= budget {
        return tier.to_string();
    }
    crate::ui::verbs_line(budget, &tier.split(" · ").collect::<Vec<_>>(), 1)
}

/// The `/`-prompt's hint for the free columns (after the prefix, the
/// caret and the query's floor). With a query the count rides first and
/// `⏎ jump` is sold (the verb acts: it jumps, or speaks `no match`).
/// On an EMPTY prompt neither exists to sell (the 884/773 rule — a hint
/// that sells a hand that does not act lies, live find wave 1019: the
/// bare prompt painted `⌕ 0 · ⏎ jump` where Enter only dismissed): the
/// words name the expected hand and keep the way out. `esc cancel` never
/// yields, the live `⌕ n` count yields only after the middle verb (state
/// first, the way out above both). Wave 950 (live find): the static hint
/// clipped its tail to `esc ca` on the 34-column line — the footer's own
/// class one line below. The backward prompt (`?`) names itself — `⌕?`
/// on the count, `⏎ jump up` on the verb: a hint selling a downward jump
/// while Enter walks up lies about the hand (one meaning per glyph).
pub fn search_hint(width: usize, n: usize, has_query: bool, back: bool) -> String {
    if !has_query {
        return crate::ui::verbs_line(width, &["type to search", "esc cancel"], 1);
    }
    let (count, verb) = if back {
        (format!("⌕? {n}"), "⏎ jump up")
    } else {
        (format!("⌕ {n}"), "⏎ jump")
    };
    crate::ui::verbs_line(width, &[count.as_str(), verb, "esc cancel"], 1)
}

/// One cursor motion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    /// `g` — first line, first column.
    Top,
    /// `G` — last line, first column (vim `G` keeps col; drover pins col 0).
    Bottom,
    /// `w` — start of the next SMALL word (a run of one class: word chars
    /// or separators — punctuation hops token by token).
    WordNext,
    /// `b` — start of the current/previous SMALL word.
    WordPrev,
    /// `e` — end of the SMALL word forward of the cursor (at a word's end
    /// the next word's end — the cursor always moves).
    WordEnd,
    /// `W` — start of the next BIG word (a run of non-whitespace: paths,
    /// flags and urls ride whole).
    BigWordNext,
    /// `B` — start of the current/previous BIG word.
    BigWordPrev,
    /// `E` — end of the BIG word forward of the cursor.
    BigWordEnd,
    /// `{` — the first row of the paragraph above (the cursor's own
    /// paragraph when mid-paragraph, else the previous one).
    ParaPrev,
    /// `}` — the first row of the paragraph below (the current
    /// paragraph's rows and the blank gap skip whole).
    ParaNext,
    /// `ctrl+u` — half a page up.
    HalfPageUp,
    /// `ctrl+d` — half a page down.
    HalfPageDown,
    /// `0` — first column of the line.
    LineStart,
    /// `$` — the line's last VISIBLE column (the viewport ceiling; the
    /// pane's line can be wider than the pane — the cut says `x{w}+`).
    LineEnd,
}

/// What a key means inside copy mode (pure classification; `page` isn't
/// needed here, `apply_motion` takes it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyKey {
    Move(Motion),
    /// shift+arrows: extend the selection (set anchor if none, then move).
    Extend(Motion),
    /// `v` — toggle selection anchor.
    ToggleAnchor,
    /// `V` — toggle whole-line (linewise) selection.
    Linewise,
    /// `/` — open the search prompt (buffer lives in the Ui, not here).
    SearchStart,
    /// `?` — open the search prompt aimed UP: the commit jumps BACKWARD
    /// (toward older output — the cursor lives at the bottom of a live
    /// pane, the first mention of an error sits above it), and the jump's
    /// direction is remembered: `n` repeats the search's own way, `N`
    /// inverts (herdr #1230's contract).
    SearchStartBack,
    /// `n` — jump to the next match of the last query (wraps).
    SearchNext,
    /// `N` — jump to the previous match of the last query (wraps).
    SearchPrev,
    /// `y` — yank (copy) selection or current line, exit copy mode.
    Yank,
    /// `o` — open the URL under the cursor with the platform opener.
    Open,
    /// `esc` — exit copy mode.
    Exit,
    /// everything else (incl. ctrl+q, which quits globally) — ignored here.
    Ignore,
}

/// Classify a keypress inside copy mode. `shift` + arrow = extend.
pub fn classify_copy_key(code: KeyCode, mods: KeyModifiers) -> CopyKey {
    let shift = mods.contains(KeyModifiers::SHIFT);
    let ctrl = mods.contains(KeyModifiers::CONTROL);
    // ctrl+q / ctrl+c quit globally BEFORE this is consulted; the four
    // page chords below (herdr's copy-mode grammar: ctrl+b/f page,
    // ctrl+u/d half page) are the ONLY ctrl keys the mode owns — every
    // other ctrl chord stays ignored here.
    if ctrl {
        return match code {
            KeyCode::Char('b') => CopyKey::Move(Motion::PageUp),
            KeyCode::Char('f') => CopyKey::Move(Motion::PageDown),
            KeyCode::Char('u') => CopyKey::Move(Motion::HalfPageUp),
            KeyCode::Char('d') => CopyKey::Move(Motion::HalfPageDown),
            _ => CopyKey::Ignore,
        };
    }
    match code {
        KeyCode::Esc => CopyKey::Exit,
        // herdr's exit/copy twins: q leaves like esc, Enter yanks like y.
        KeyCode::Char('q') => CopyKey::Exit,
        KeyCode::Enter => CopyKey::Yank,
        // herdr's anchor twin: v or Space start the selection.
        KeyCode::Char(' ') => CopyKey::ToggleAnchor,
        KeyCode::Char('v') => CopyKey::ToggleAnchor,
        KeyCode::Char('V') => CopyKey::Linewise,
        KeyCode::Char('/') => CopyKey::SearchStart,
        KeyCode::Char('?') => CopyKey::SearchStartBack,
        KeyCode::Char('n') => CopyKey::SearchNext,
        KeyCode::Char('N') => CopyKey::SearchPrev,
        KeyCode::Char('y') => CopyKey::Yank,
        KeyCode::Char('o') => CopyKey::Open,
        KeyCode::Char('h') => CopyKey::Move(Motion::Left),
        KeyCode::Left if shift => CopyKey::Extend(Motion::Left),
        KeyCode::Left => CopyKey::Move(Motion::Left),
        KeyCode::Char('l') => CopyKey::Move(Motion::Right),
        KeyCode::Right if shift => CopyKey::Extend(Motion::Right),
        KeyCode::Right => CopyKey::Move(Motion::Right),
        KeyCode::Char('k') => CopyKey::Move(Motion::Up),
        KeyCode::Up if shift => CopyKey::Extend(Motion::Up),
        KeyCode::Up => CopyKey::Move(Motion::Up),
        KeyCode::Char('j') => CopyKey::Move(Motion::Down),
        KeyCode::Down if shift => CopyKey::Extend(Motion::Down),
        KeyCode::Down => CopyKey::Move(Motion::Down),
        KeyCode::PageUp => {
            if shift {
                CopyKey::Extend(Motion::PageUp)
            } else {
                CopyKey::Move(Motion::PageUp)
            }
        }
        KeyCode::PageDown => {
            if shift {
                CopyKey::Extend(Motion::PageDown)
            } else {
                CopyKey::Move(Motion::PageDown)
            }
        }
        KeyCode::Char('g') => CopyKey::Move(Motion::Top),
        KeyCode::Char('G') => CopyKey::Move(Motion::Bottom),
        // The word families: lowercase small (classes hop token by token),
        // uppercase big (non-whitespace rides whole) — tmux/vim/herdr's
        // shared law.
        KeyCode::Char('w') => CopyKey::Move(Motion::WordNext),
        KeyCode::Char('b') => CopyKey::Move(Motion::WordPrev),
        KeyCode::Char('e') => CopyKey::Move(Motion::WordEnd),
        KeyCode::Char('W') => CopyKey::Move(Motion::BigWordNext),
        KeyCode::Char('B') => CopyKey::Move(Motion::BigWordPrev),
        KeyCode::Char('E') => CopyKey::Move(Motion::BigWordEnd),
        KeyCode::Char('{') => CopyKey::Move(Motion::ParaPrev),
        KeyCode::Char('}') => CopyKey::Move(Motion::ParaNext),
        KeyCode::Char('0') => CopyKey::Move(Motion::LineStart),
        KeyCode::Char('$') => CopyKey::Move(Motion::LineEnd),
        _ => CopyKey::Ignore,
    }
}

/// Char count of a line.
fn line_len(lines: &[String], row: usize) -> usize {
    lines.get(row).map_or(0, |l| l.chars().count())
}

/// Char index of the last glyph that FULLY FITS inside `w` display columns
/// (0 on an empty line / no fitting glyph — the cursor's floor is the floor).
/// The viewport ceiling of the cursor's char space: glyphs are 1–2 cells, so
/// on a wide row this is well left of the char length — and walking past it
/// would paint the cursor into the crop that `hslice_line` drops.
pub fn row_window_end(line: &str, w: usize) -> usize {
    use unicode_width::UnicodeWidthChar;
    let mut taken = 0usize;
    let mut seen = 0usize;
    for ch in line.chars() {
        let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
        if taken + cw > w {
            break;
        }
        taken += cw;
        seen += 1;
    }
    seen.saturating_sub(1)
}

/// The char whose glyph the paint reverses — the cursor's VISIBLE cell. The
/// cursor's own glyph when it fits the window; past the right edge the cell
/// parks on the last paintable glyph, the honest "the cursor is off the
/// window, further right" (dropping the cell reads as dead keys; parking
/// keeps the edge glowing while the search walks the off-window text).
pub fn cursor_cell(line: &str, col: usize, w: usize) -> usize {
    let end = row_window_end(line, w);
    if col <= end {
        col
    } else {
        end
    }
}

/// The viewport-aware clamp of the motion layer: `clamp_to`'s text truth
/// (rows, char length) MINUS the paint width — viewport motions never leave
/// the visible columns.
fn clamp_visible(lines: &[String], pos: Pos, w: usize) -> Pos {
    let p = clamp_to(lines, pos);
    let end = lines.get(p.row).map_or(0, |l| row_window_end(l, w));
    Pos {
        row: p.row,
        col: p.col.min(end),
    }
}

/// Line `row`'s text ("" when missing — every caller clamps right after).
fn line_at(lines: &[String], row: usize) -> &str {
    lines.get(row).map(String::as_str).unwrap_or("")
}

/// Last valid col on a row (`len - 1`, `0` on empty/missing).
fn max_col(lines: &[String], row: usize) -> usize {
    line_len(lines, row).saturating_sub(1)
}

/// A word = a maximal run of non-whitespace chars (vim "WORD" semantics —
/// predictable for terminal output like paths/error codes, not the
/// blank/non-blank word distinction).
fn is_word(ch: char) -> bool {
    !ch.is_whitespace()
}

/// The copy-mode word classes (herdr's COPY_MODE_WORD_SEPARATORS law): a
/// SMALL word (`w/b/e`) is a run of ONE class — word chars (letters,
/// digits, underscore) or separators (ASCII punctuation; a punctuation
/// run counts as a word, so `w` hops token by token through `foo/bar` and
/// `https://x`). A BIG word (`W/B/E`) is a run of non-whitespace — paths,
/// flags and urls ride whole. tmux/vim/herdr ship both families; the walk
/// stays within its line (rows are clamped by clamp_to).
const WORD_SEPARATORS: &str = "!\"#$%&'()*+,-./:;<=>?@[\\]^`{|}~";

/// The char class behind the small-word grammar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WordClass {
    Whitespace,
    Separator,
    Word,
}

fn word_class(ch: char) -> WordClass {
    if ch.is_whitespace() {
        WordClass::Whitespace
    } else if ch.is_ascii() && WORD_SEPARATORS.contains(ch) {
        WordClass::Separator
    } else {
        WordClass::Word
    }
}

/// The motion's word family: SMALL stops at separators (`w/b/e`), BIG
/// rides over them (`W/B/E`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WordSize {
    Small,
    Big,
}

impl WordSize {
    fn class(self, ch: char) -> WordClass {
        match self {
            WordSize::Small => word_class(ch),
            WordSize::Big => {
                if ch.is_whitespace() {
                    WordClass::Whitespace
                } else {
                    WordClass::Word
                }
            }
        }
    }
}

/// `w/W`: the start of the next word on `row`, scanning from `col`. The
/// run under (or right of) the cursor skips whole, then the gap; the
/// line's last char when nothing follows (the clamp keeps it visible).
fn next_word_start(lines: &[String], row: usize, col: usize, size: WordSize) -> usize {
    let Some(line) = lines.get(row) else {
        return 0;
    };
    let chars: Vec<char> = line.chars().collect();
    if chars.is_empty() {
        return 0;
    }
    let len = chars.len();
    let mut i = col.min(len - 1);
    let cls = size.class(chars[i]);
    if cls != WordClass::Whitespace {
        while i < len && size.class(chars[i]) == cls {
            i += 1;
        }
    }
    while i < len && size.class(chars[i]) == WordClass::Whitespace {
        i += 1;
    }
    if i >= len {
        len - 1
    } else {
        i
    }
}

/// `b/B`: the start of the current word (or of the word before the cursor
/// when it already sits on a word start). Within-line.
fn prev_word_start(lines: &[String], row: usize, col: usize, size: WordSize) -> usize {
    let Some(line) = lines.get(row) else {
        return 0;
    };
    let chars: Vec<char> = line.chars().collect();
    if chars.is_empty() {
        return 0;
    }
    let len = chars.len();
    let mut i = col.min(len - 1);
    i = i.saturating_sub(1); // the char left of the cursor decides the word
    while i > 0 && size.class(chars[i]) == WordClass::Whitespace {
        i -= 1;
    }
    if size.class(chars[i]) == WordClass::Whitespace {
        return 0; // whitespace to the line's head
    }
    let cls = size.class(chars[i]);
    while i > 0 && size.class(chars[i - 1]) == cls {
        i -= 1;
    }
    i
}

/// `e/E`: the end of the word FORWARD of the cursor (the reference
/// grammar's law: at a word's end the next word's end — the cursor always
/// moves). Within-line; the line's last char when nothing follows.
fn next_word_end(lines: &[String], row: usize, col: usize, size: WordSize) -> usize {
    let Some(line) = lines.get(row) else {
        return 0;
    };
    let chars: Vec<char> = line.chars().collect();
    if chars.is_empty() {
        return 0;
    }
    let len = chars.len();
    let mut i = (col + 1).min(len - 1);
    while i < len && size.class(chars[i]) == WordClass::Whitespace {
        i += 1;
    }
    if i >= len {
        return len - 1;
    }
    let cls = size.class(chars[i]);
    while i + 1 < len && size.class(chars[i + 1]) == cls {
        i += 1;
    }
    i
}

/// The row is blank: whitespace only (a paragraph's gap).
fn blank_row(lines: &[String], row: usize) -> bool {
    lines.get(row).map_or(true, |l| l.trim().is_empty())
}

/// `{`: the first row of the paragraph ABOVE — the cursor's own
/// paragraph's top when it sits mid-paragraph (or on a blank row under
/// one), the previous paragraph's top when it already rides a start.
/// Col 0 — the paragraph ends' own convention.
fn paragraph_above(lines: &[String], row: usize) -> usize {
    let mut i = row;
    // Walk to the top of the paragraph the cursor is in (or sits under).
    while i > 0 && !blank_row(lines, i - 1) {
        i -= 1;
    }
    if i == row {
        // Already at a paragraph start (or on a blank row): one paragraph
        // further up — skip the gap, then that paragraph to its top.
        while i > 0 && blank_row(lines, i - 1) {
            i -= 1;
        }
        while i > 0 && !blank_row(lines, i - 1) {
            i -= 1;
        }
    }
    i
}

/// `}`: the first row of the paragraph BELOW — the current paragraph's
/// rows and the blank gap under it skip whole; a cursor on a blank row
/// lands on the next paragraph's first row directly.
fn paragraph_below(lines: &[String], row: usize, n_rows: usize) -> usize {
    let mut i = row.min(n_rows.saturating_sub(1));
    if blank_row(lines, i) {
        // On the gap: the next non-blank row IS the paragraph's start.
        while blank_row(lines, i) && i + 1 < n_rows {
            i += 1;
        }
        return i;
    }
    // The paragraph's bottom, then the gap, then a step onto the next
    // paragraph's first row (the gap walk stops on its last blank row).
    while i + 1 < n_rows && !blank_row(lines, i + 1) {
        i += 1;
    }
    while i + 1 < n_rows && blank_row(lines, i + 1) {
        i += 1;
    }
    if i + 1 < n_rows && blank_row(lines, i) {
        i += 1;
    }
    i
}

/// The word under the cell, as `(start_col, end_col)` — end INCLUSIVE, the
/// currency `yankable` slices with. The double-click's answer (herdr
/// word_selection, simplified honest: drover owns the buffer locally, no
/// round-trip). `None` on a whitespace cell / an empty line — a double-
/// click on the space between words selects nothing.
pub fn word_span(lines: &[String], row: usize, col: usize) -> Option<(usize, usize)> {
    let line = lines.get(row)?;
    let chars: Vec<char> = line.chars().collect();
    if chars.is_empty() {
        return None;
    }
    let col = col.min(chars.len() - 1);
    if !is_word(chars[col]) {
        return None;
    }
    let mut start = col;
    while start > 0 && is_word(chars[start - 1]) {
        start -= 1;
    }
    let mut end = col;
    while end + 1 < chars.len() && is_word(chars[end + 1]) {
        end += 1;
    }
    Some((start, end))
}

// === search (P1.1 dobor): / prompt, Enter jump, n/N repeat =================

/// All match START positions of `needle`, row-major. Literal match (no
/// regex), char-safe: needle and line are both walked as CHARS, so a match
/// position is always a valid `Pos`. Smart-case (herdr #1230): an
/// all-lowercase needle matches ANY case — agent output is mixed-case and
/// chasing an `ERROR` with `/error` must not need a re-typed query; one
/// uppercase char makes the needle literal. Folding is 1:1 on terminal
/// text (ASCII/Latin/CJK); the exotic widening folds are accepted, as
/// herdr's are.
pub fn all_matches(lines: &[String], needle: &str) -> Vec<Pos> {
    let mut out = Vec::new();
    if needle.is_empty() {
        return out;
    }
    let fold = smart_case(needle);
    let nch: Vec<char> = if fold {
        needle.to_lowercase().chars().collect()
    } else {
        needle.chars().collect()
    };
    for (row, line) in lines.iter().enumerate() {
        let chars: Vec<char> = if fold {
            line.to_lowercase().chars().collect()
        } else {
            line.chars().collect()
        };
        if chars.len() < nch.len() {
            continue;
        }
        for col in 0..=(chars.len() - nch.len()) {
            if chars[col..col + nch.len()] == nch[..] {
                out.push(Pos { row, col });
            }
        }
    }
    out
}

/// The smart-case verdict: `true` = `needle` carries NO uppercase and
/// matches any case; `false` = one uppercase char makes it literal.
pub fn smart_case(needle: &str) -> bool {
    !needle.chars().any(char::is_uppercase)
}

/// First match strictly AFTER `from` (row-major order), wrapping once back to
/// the first match; `None` when the needle matches nothing. Strictly-after is
/// what makes `n` advance instead of parking on the cursor's own match.
pub fn find_next(lines: &[String], from: Pos, needle: &str) -> Option<Pos> {
    let ms = all_matches(lines, needle);
    if ms.is_empty() {
        return None;
    }
    match ms.iter().copied().find(|p| *p > from) {
        Some(p) => Some(p),
        None => ms.first().copied(),
    }
}

/// Last match strictly BEFORE `from`, wrapping once back to the last match.
pub fn find_prev(lines: &[String], from: Pos, needle: &str) -> Option<Pos> {
    let ms = all_matches(lines, needle);
    if ms.is_empty() {
        return None;
    }
    match ms.iter().copied().rev().find(|p| *p < from) {
        Some(p) => Some(p),
        None => ms.last().copied(),
    }
}

/// Jump: move the cursor onto the match, KEEP the anchor — searching inside
/// an active selection stretches it (`v`, then `/err` ⏎, then `y` yanks from
/// the anchor to the error line). No match → the state is unchanged (the
/// caller says so in a toast). The landing is TEXT truth — it may sit past
/// the paint window (an off-window match); the paint parks the cell at the
/// edge (`cursor_cell`) and `y` reads the real position. The next viewport
/// motion re-enters the visible columns — an extension reached past the cut
/// covers what the operator can see, not what they cannot.
pub fn search_jump(state: &CopyState, lines: &[String], needle: &str, forward: bool) -> CopyState {
    let hit = if forward {
        find_next(lines, state.cursor, needle)
    } else {
        find_prev(lines, state.cursor, needle)
    };
    match hit {
        Some(p) => CopyState {
            cursor: clamp_to(lines, p),
            anchor: state.anchor,
            linewise: state.linewise,
        },
        None => *state,
    }
}

/// 0-based index of `pos` inside `matches` (by value; for the footer `⌕ i/n`).
pub fn match_index(matches: &[Pos], pos: Pos) -> Option<usize> {
    matches.iter().position(|p| *p == pos)
}

/// Clamp a position into the text (empty text → `(0,0)`).
pub fn clamp_to(lines: &[String], pos: Pos) -> Pos {
    let n_rows = lines.len();
    if n_rows == 0 {
        return Pos { row: 0, col: 0 };
    }
    let row = pos.row.min(n_rows - 1);
    Pos {
        row,
        col: pos.col.min(max_col(lines, row)),
    }
}

/// Apply one motion, clamped to the text AND the paint width (`page` = rows
/// per page, `w` = the pane's inner width in display columns — the ceiling
/// the cursor's visible columns end at; see the module head). Search jumps
/// bypass this layer — they land where the text is.
pub fn apply_motion(
    state: &CopyState,
    lines: &[String],
    motion: Motion,
    page: usize,
    w: usize,
) -> CopyState {
    let n_rows = lines.len().max(1);
    let page = page.max(1);
    let mut p = state.cursor;
    match motion {
        Motion::Left => p.col = p.col.saturating_sub(1),
        Motion::Right => p.col += 1, // the ceiling clamps in clamp_visible
        Motion::Up => p.row = p.row.saturating_sub(1),
        Motion::Down => p.row = (p.row + 1).min(n_rows - 1),
        Motion::PageUp => p.row = p.row.saturating_sub(page),
        Motion::PageDown => p.row = (p.row + page).min(n_rows - 1),
        Motion::Top => p = Pos { row: 0, col: 0 },
        Motion::Bottom => {
            p = Pos {
                row: n_rows - 1,
                col: 0,
            }
        }
        Motion::WordNext => p.col = next_word_start(lines, p.row, p.col, WordSize::Small),
        Motion::WordPrev => p.col = prev_word_start(lines, p.row, p.col, WordSize::Small),
        Motion::WordEnd => p.col = next_word_end(lines, p.row, p.col, WordSize::Small),
        Motion::BigWordNext => p.col = next_word_start(lines, p.row, p.col, WordSize::Big),
        Motion::BigWordPrev => p.col = prev_word_start(lines, p.row, p.col, WordSize::Big),
        Motion::BigWordEnd => p.col = next_word_end(lines, p.row, p.col, WordSize::Big),
        Motion::ParaPrev => {
            p.row = paragraph_above(lines, p.row);
            p.col = 0;
        }
        Motion::ParaNext => {
            p.row = paragraph_below(lines, p.row, n_rows);
            p.col = 0;
        }
        Motion::HalfPageUp => p.row = p.row.saturating_sub((page / 2).max(1)),
        Motion::HalfPageDown => p.row = (p.row + (page / 2).max(1)).min(n_rows - 1),
        Motion::LineStart => p.col = 0,
        Motion::LineEnd => p.col = row_window_end(line_at(lines, p.row), w),
    }
    CopyState {
        cursor: clamp_visible(lines, p, w),
        anchor: state.anchor,
        linewise: state.linewise,
    }
}

/// shift+motion: seed the anchor at the current cursor (if none), then move.
pub fn extend(
    state: &CopyState,
    lines: &[String],
    motion: Motion,
    page: usize,
    w: usize,
) -> CopyState {
    let anchor = state.anchor.or(Some(state.cursor));
    let moved = apply_motion(state, lines, motion, page, w);
    CopyState {
        cursor: moved.cursor,
        anchor,
        linewise: state.linewise,
    }
}

/// `v`: start selection at cursor, or drop it. Inside a linewise selection
/// it drops to char-wise and keeps the anchor (vim: `V` then `v`).
pub fn toggle_anchor(state: &CopyState) -> CopyState {
    if state.linewise {
        return CopyState {
            linewise: false,
            ..*state
        };
    }
    CopyState {
        cursor: state.cursor,
        anchor: if state.anchor.is_some() {
            None
        } else {
            Some(state.cursor)
        },
        linewise: false,
    }
}

/// `V`: toggle whole-line selection. Entering anchors at the cursor row's
/// FIRST column; leaving clears the anchor (back to plain copy mode).
pub fn toggle_linewise(state: &CopyState) -> CopyState {
    if state.linewise {
        return CopyState {
            linewise: false,
            anchor: None,
            ..*state
        };
    }
    CopyState {
        cursor: state.cursor,
        anchor: Some(Pos {
            row: state.cursor.row,
            col: 0,
        }),
        linewise: true,
    }
}

/// The selection as rendered and yanked: a linewise selection covers WHOLE
/// lines — from the first column to the last char of the end row (an empty
/// end row selects just its phantom cell).
pub fn visual_range(state: &CopyState, lines: &[String]) -> Option<(Pos, Pos)> {
    let (a, b) = selection_range(state)?;
    if !state.linewise {
        return Some((a, b));
    }
    let end_len = lines.get(b.row).map_or(0, |l| l.chars().count());
    Some((
        Pos { row: a.row, col: 0 },
        Pos {
            row: b.row,
            col: end_len.saturating_sub(1),
        },
    ))
}

/// Char ranges of the search hits on ONE row (for the on-screen highlight):
/// sorted, half-open, one per `all_matches` hit.
pub fn match_ranges_for_row(
    matches: &[Pos],
    needle_chars: usize,
    row: usize,
) -> Vec<(usize, usize)> {
    let n = needle_chars.max(1);
    matches
        .iter()
        .filter(|p| p.row == row)
        .map(|p| (p.col, p.col + n))
        .collect()
}

/// Ordered selection `(start, end_inclusive)`, or `None` when no anchor.
/// An anchor equal to the cursor is an empty (single-cell) selection — still
/// `Some`, and yanks that one cell.
pub fn selection_range(state: &CopyState) -> Option<(Pos, Pos)> {
    let a = state.anchor?;
    let b = state.cursor;
    Some(if a <= b { (a, b) } else { (b, a) })
}

/// Byte index of char `char_idx` in `s` (== `s.len()` past the end).
pub fn byte_at_char(s: &str, char_idx: usize) -> usize {
    s.char_indices().nth(char_idx).map_or(s.len(), |(b, _)| b)
}

/// `s[from_char..to_char]`, UTF-8 safe (bounds clamped).
pub fn slice_chars(s: &str, from_char: usize, to_char: usize) -> &str {
    let len = s.chars().count();
    let from = from_char.min(len);
    let to = to_char.min(len).max(from);
    &s[byte_at_char(s, from)..byte_at_char(s, to)]
}

/// What `y` copies: the selection (inclusive), or the current line.
/// Multi-line selections keep inner lines whole; trailing spaces kept as-is.
/// The text a `y` should put on the clipboard — or `None` when there is
/// nothing (an empty line / an empty screen). Emitting an empty OSC52 would
/// CLEAR the user's clipboard: found live by pressing `y` on a blank line
/// under a prompt. Copy mode then stays open instead of silently wiping.
pub fn yankable(state: &CopyState, lines: &[String]) -> Option<String> {
    let text = text_to_copy(state, lines);
    (!text.is_empty()).then_some(text)
}

pub fn text_to_copy(state: &CopyState, lines: &[String]) -> String {
    match visual_range(state, lines) {
        Some((start, end)) => {
            if lines.is_empty() {
                return String::new();
            }
            let mut out = String::new();
            let last_row = lines.len() - 1;
            let s_row = start.row.min(last_row);
            let e_row = end.row.min(last_row);
            for (i, line) in lines[s_row..=e_row].iter().enumerate() {
                let row = s_row + i;
                let from = if row == s_row { start.col } else { 0 };
                // inclusive end: +1; clamped to line len inside slice_chars.
                let to = if row == e_row {
                    end.col + 1
                } else {
                    usize::MAX
                };
                out.push_str(slice_chars(line, from, to));
                // Linewise yank keeps the trailing newline on the LAST line
                // too (vim `V` y): lines stay lines when pasted.
                if row != e_row || state.linewise {
                    out.push('\n');
                }
            }
            out
        }
        None => lines.get(state.cursor.row).cloned().unwrap_or_default(),
    }
}

/// The URL under the cursor, or `None`. Char indices match `Pos`.
///
/// The row is the truth. The wire (`capture-pane -p -J` — the remote
/// agent's `PaneRead`) already joins a wrap at the CAPTURE layer: tmux
/// knows which rows its wrap produced and hands the logical line WHOLE
/// (the wave-1214 live metering, herdr #1282's contract). So the
/// detector reads the cursor's own row and never glues neighbors:
/// joining by an observed width only fabricated links — a row the
/// SOURCE ended at the frame's longest length glued the next row's head
/// onto a url's tail and `o`/hover opened `…/linkdocs` (the wave-1388
/// live find, BACKLOG #77). A URL the pane wrapped arrives whole, so
/// "a pane-wrapped link opens WHOLE" still holds — by the capture's
/// join, not a guess. The scheme is explicit (`https://` / `http://`);
/// the span runs to the first whitespace; prose punctuation that
/// usually binds to the sentence (`. , ; : ! ? " ' »`) is trimmed off
/// the tail, and a trailing `)` survives only when the URL itself
/// opened a paren (Wikipedia-style titles). A bare scheme (nothing but
/// `https://`) is not a link.
pub fn link_at(lines: &[String], row: usize, col: usize) -> Option<String> {
    link_span_at(lines, row, col).map(|(_, _, url)| url)
}

/// The URL span under the cursor on its own row: `(start, end, url)` in
/// the row's char coordinates — the hover underline reads exactly that
/// ([`link_at`] keeps the url-only word with every law of it).
fn link_span_at(lines: &[String], row: usize, col: usize) -> Option<(usize, usize, String)> {
    let line = lines.get(row)?;
    let row_len = line.chars().count();
    if col >= row_len {
        return None; // nothing under the cursor on its own row
    }
    let chars: Vec<char> = line.chars().collect();
    const SCHEMES: [&str; 2] = ["https://", "http://"];
    let mut spans: Vec<(usize, usize, usize)> = Vec::new(); // (start, end, scheme len)
    for s in 0..chars.len() {
        for sch in SCHEMES {
            let sl = sch.chars().count();
            if s + sl <= chars.len() && chars[s..s + sl].iter().copied().eq(sch.chars()) {
                let mut e = s + sl;
                while e < chars.len() && !chars[e].is_whitespace() {
                    e += 1;
                }
                spans.push((s, e, sl));
            }
        }
    }
    // The span under the cursor — the LAST (innermost of nested schemes)
    // that holds it, not the row's rightmost scheme.
    let (start, mut end, sl) = spans
        .into_iter()
        .rev()
        .find(|(s, e, _)| col >= *s && col < *e)?;
    while end > start + sl {
        let last = chars[end - 1];
        if last == ')' {
            // A `)` stays when the URL itself opened a paren; a bare one is
            // the sentence's closing bracket, not the link's last char.
            if chars[start..end].contains(&'(') {
                break;
            }
            end -= 1;
            continue;
        }
        if !".,;:!?\"'»".contains(last) {
            break;
        }
        end -= 1;
    }
    if end <= start + sl {
        return None; // a bare scheme is not a link
    }
    if col >= end {
        return None; // the cursor sat on trimmed prose punctuation
    }
    Some((start, end, chars[start..end].iter().collect()))
}

/// A link under the pointer (herdr's link_hover, the mouse twin of `o`):
/// the buffer row, the URL's char span ON that row, and the whole url
/// the ctrl-click opens. The span is the row's own text — the capture
/// hands logical lines, so the underline never guesses past the row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LinkHover {
    pub(crate) row: usize,
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) url: String,
}

/// The link under a pointer cell in char coordinates. `Some` only when
/// the cell sits inside the span — hover shows what it opens, nothing
/// more (the trimmed prose tail is no hover).
pub(crate) fn link_hover_at(lines: &[String], row: usize, col: usize) -> Option<LinkHover> {
    let (start, end, url) = link_span_at(lines, row, col)?;
    Some(LinkHover {
        row,
        start,
        end,
        url,
    })
}

/// The link under a POINTER cell (display columns): the shared
/// `buffer_pos` map into the buffer — the same currency copy mode's cursor
/// speaks (the wave-933 machine) — then [`link_hover_at`].
pub(crate) fn hover_from_mouse(ui: &Ui, col: u16, row: u16) -> Option<LinkHover> {
    let rect = ui.hit.screen;
    if rect.width == 0 || !ui.hit.has(rect, col, row) {
        return None;
    }
    let lines: Vec<String> = ui.screen.lines().map(str::to_string).collect();
    let pos = crate::mouse_sel::buffer_pos(rect, col, row, ui.hit.screen_first_row, &lines);
    link_hover_at(&lines, pos.row, pos.col)
}

/// ctrl-click ON a link: open it whole, speak [`open_url`]'s word. `false`
/// = no link under the pointer: the caller falls through to the old path
/// (the pane's own ctrl bytes in direct mode, the selection anchor
/// otherwise) and nothing barks — the miss toast belongs to the deliberate
/// `o`, not to a click that merely was not on a link.
pub(crate) fn open_link_from_mouse(ui: &mut Ui, col: u16, row: u16) -> bool {
    match hover_from_mouse(ui, col, row) {
        Some(h) => {
            open_url(ui, &h.url);
            true
        }
        None => false,
    }
}

/// Adjust `scroll` (lines up from live bottom; see `ui::scroll`) so that
/// `cursor_row` stays visible in a `total`-line text inside `inner_h` rows.
/// `max_scroll = total - inner_h`, clamped `0..=max_scroll`.
pub fn scroll_to_show(scroll: u16, total: usize, inner_h: usize, cursor_row: usize) -> u16 {
    let inner_h = inner_h.max(1);
    let max_scroll = total.saturating_sub(inner_h) as u16;
    let mut scroll = scroll.min(max_scroll);
    // Visible window on absolute line indices: [start, end).
    let end = total.saturating_sub(scroll as usize);
    let start = end.saturating_sub(inner_h);
    if cursor_row >= end {
        // scrolled too far up: bring the cursor's line to the bottom.
        scroll = total.saturating_sub(cursor_row + 1) as u16;
    } else if cursor_row < start {
        // scrolled too far down: bring the cursor's line to the top.
        scroll = total.saturating_sub(cursor_row + inner_h) as u16;
    }
    scroll.min(max_scroll)
}

// === OSC52: copy without touching the host clipboard tooling ===============

const B64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// RFC 4648 base64 with padding. Pure; no dependency.
pub fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
        let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64_ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(B64_ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            B64_ALPHABET[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            B64_ALPHABET[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// OSC 52 "set clipboard" sequence (`c` = system clipboard, BEL-terminated).
/// Works through ssh/tmux when the outer terminal allows it; harmless if not.
pub fn osc52_sequence(text: &str) -> String {
    format!("\x1b]52;c;{}\x07", base64_encode(text.as_bytes()))
}

// === tests: pure layer =====================================================

// === The interactive layer: the modal's keys, applied to the Ui ========
// (the pure classification/state above; this section routes keys into it
// through the Ui's pub(crate) fields — the P5 slice, mirroring inbox.rs).

pub(crate) fn copy_key(ui: &mut Ui, key: &KeyEvent) -> Result<()> {
    let Some(cp) = ui.copy else { return Ok(()) };
    // The search prompt swallows keys FIRST (herdr's route_copy_search_prompt_key):
    // Esc cancels the PROMPT (copy mode stays), Enter commits the jump,
    // and EVERY other key feeds the query — a REAL editor (wave 796, the
    // 792/793/794/795 class): ←/→ move the caret, ctrl-chords kill
    // mid-line. The old push/pop line swallowed the arrows as silent
    // no-ops: fix one letter meant retype the query.
    if ui.copy_search.is_some() {
        match key.code {
            KeyCode::Esc => {
                ui.copy_search = None;
                ui.copy_search_back = false;
            }
            KeyCode::Enter => {
                let q = ui.copy_search.take().unwrap_or_default();
                if !q.as_str().is_empty() {
                    ui.copy_last = Some(q.as_str().to_string());
                    // The prompt's aim commits the jump THAT way, then the
                    // memory carries it: `n` repeats the search's own way,
                    // `N` inverts (vim). The prompt direction is consumed.
                    let back = ui.copy_search_back;
                    ui.copy_last_back = back;
                    ui.copy_search_back = false;
                    copy_search_jump(ui, &cp, !back);
                }
                ui.copy_search_back = false;
            }
            _ => {
                if let Some(q) = ui.copy_search.as_mut() {
                    q.handle_key(key);
                }
            }
        }
        return Ok(());
    }
    let lines: Vec<String> = ui.screen.lines().map(str::to_string).collect();
    let page = ui.screen_h.max(1) as usize;
    let w = ui.screen_w.max(1) as usize;
    match classify_copy_key(key.code, key.modifiers) {
        CopyKey::Ignore => {}
        CopyKey::Exit => exit_copy(ui),
        CopyKey::ToggleAnchor => ui.copy = Some(toggle_anchor(&cp)),
        CopyKey::Linewise => ui.copy = Some(toggle_linewise(&cp)),
        CopyKey::Move(m) => {
            ui.copy = Some(apply_motion(&cp, &lines, m, page, w));
            sync_copy_scroll(ui, lines.len());
        }
        CopyKey::Extend(m) => {
            ui.copy = Some(extend(&cp, &lines, m, page, w));
            sync_copy_scroll(ui, lines.len());
        }
        CopyKey::Yank => yank_copy(ui, &cp, &lines),
        CopyKey::Open => open_link(ui, &cp, &lines),
        CopyKey::SearchStart => {
            ui.copy_search = Some(crate::text_editor::TextEditor::default());
            ui.copy_search_back = false;
        }
        CopyKey::SearchStartBack => {
            ui.copy_search = Some(crate::text_editor::TextEditor::default());
            ui.copy_search_back = true;
        }
        // The repeat rides the last COMMITTED search's direction: `n` the
        // search's own way, `N` inverted. No search yet = the legacy
        // contract (`n` down, `N` up) — the memory's default is forward.
        CopyKey::SearchNext => copy_search_jump(ui, &cp, !ui.copy_last_back),
        CopyKey::SearchPrev => copy_search_jump(ui, &cp, ui.copy_last_back),
    }
    Ok(())
}

/// Leave copy mode for real: the prompt, the last query and the footer
/// indicator must not survive it. A stale `copy_search` would keep eating
/// keys on the screen view — the same class as a resurrected modal.
fn exit_copy(ui: &mut Ui) {
    ui.copy = None;
    ui.copy_search = None;
    ui.copy_search_back = false;
    ui.copy_last = None;
    ui.copy_last_back = false;
    ui.copy_hit = None;
}

/// The needle the screen highlights RIGHT NOW (`render_screen`): an open
/// `/` prompt is the truth — its CURRENT text (the operator is searching;
/// the previous query's stale hits must not keep glowing under a fresh
/// one). Without a prompt the last committed query keeps its hits visible
/// (the `n`/`N` context). An empty needle highlights nothing.
pub fn active_needle<'a>(prompt: Option<&'a str>, last: Option<&'a str>) -> Option<&'a str> {
    if let Some(q) = prompt {
        return (!q.is_empty()).then_some(q);
    }
    last.filter(|q| !q.is_empty())
}

/// Jump to the last query's match (`n`/`N`, or the commit of a fresh one).
/// The footer indicator `⌕ i/n` is recomputed AT the jump so it always
/// describes the landed cursor; no query / no match → say so in a toast.
fn copy_search_jump(ui: &mut Ui, cp: &CopyState, forward: bool) {
    let Some(q) = ui.copy_last.clone() else {
        toast(ui, "no search yet — / first".into(), true);
        return;
    };
    let lines: Vec<String> = ui.screen.lines().map(str::to_string).collect();
    let hit = if forward {
        find_next(&lines, cp.cursor, &q)
    } else {
        find_prev(&lines, cp.cursor, &q)
    };
    let Some(pos) = hit else {
        ui.copy_hit = None;
        toast(ui, format!("no match: {q}"), true);
        return;
    };
    let matches = all_matches(&lines, &q);
    let idx = match_index(&matches, pos).unwrap_or(0);
    ui.copy = Some(search_jump(cp, &lines, &q, forward));
    ui.copy_hit = Some((idx, matches.len()));
    sync_copy_scroll(ui, lines.len());
}

/// Keep the copy cursor inside the visible window by nudging `scroll`.
fn sync_copy_scroll(ui: &mut Ui, total: usize) {
    let inner_h = ui.screen_h.max(1) as usize;
    if let Some(c) = ui.copy {
        ui.scroll = scroll_to_show(ui.scroll, total, inner_h, c.cursor.row);
    }
}

/// The wheel inside copy mode: move the CURSOR by 3 rows (plain motion —
/// the anchor survives), then re-pin the viewport. A viewport-only nudge
/// would strand the cursor off screen — copy mode owns the screen, the
/// wheel must speak its language (wave 778). Outside copy mode the wheel
/// keeps its own verb (`Ui::scroll_by`, routing in mouse.rs).
pub(crate) fn wheel(ui: &mut Ui, up: bool) {
    let Some(cp) = ui.copy else { return };
    let lines: Vec<String> = ui.screen.lines().map(str::to_string).collect();
    let page = ui.screen_h.max(1) as usize;
    let w = ui.screen_w.max(1) as usize;
    let m = if up { Motion::Up } else { Motion::Down };
    let mut state = cp;
    for _ in 0..3 {
        state = apply_motion(&state, &lines, m, page, w);
    }
    ui.copy = Some(state);
    sync_copy_scroll(ui, lines.len());
}

/// `y`: OSC52 the selection (or current line), exit copy mode, say so.
fn yank_copy(ui: &mut Ui, cp: &CopyState, lines: &[String]) {
    // Nothing selected and the cursor sits on a blank line: emitting an empty
    // OSC52 would CLEAR the clipboard. Say so and stay in copy mode.
    let Some(text) = yankable(cp, lines) else {
        toast(ui, "nothing to copy on this line".into(), true);
        return;
    };
    crate::ui::yank_out(ui, &text);
    exit_copy(ui);
}

/// `o`: open the URL under the cursor. Copy mode STAYS — the operator may
/// open several links in a row, and the cursor is the reading place. A miss
/// says so in words (the toast layer renders over everything).
fn open_link(ui: &mut Ui, cp: &CopyState, lines: &[String]) {
    match link_at(lines, cp.cursor.row, cp.cursor.col) {
        Some(url) => open_url(ui, &url),
        None => toast(ui, "no link under the cursor".into(), true),
    }
}

/// The toast names the link BOUNDED: a pane-wrapped url runs past the
/// toast box's 60 columns, and the paint lets one long word overflow the
/// width — the tail row never paints (the wave-1154 live find: the box
/// showed `open` + the url's first 60 cols, the `…/seamtail1154b` tail
/// invisible). Head + … + tail reads WHICH link opened in one row; the
/// delivery (xdg-open's argv) carries the whole url.
const OPEN_URL_TOAST_MAX: usize = 48;

pub(crate) fn bounded_url(url: &str) -> String {
    let chars: Vec<char> = url.chars().collect();
    if chars.len() <= OPEN_URL_TOAST_MAX {
        return url.to_string();
    }
    format!(
        "{}…{}",
        chars[..36].iter().collect::<String>(),
        chars[chars.len() - 12..].iter().collect::<String>()
    )
}

/// Hand the URL to the platform opener and DO NOT WAIT on the UI thread: a
/// browser lingers for minutes and the console thread must never block on a
/// child (the wave-22/23 freeze class). The child is fire-and-forget — its
/// output is nothing the operator asked for; a failed hand-off says so.
///
/// The spawned child is NOT dropped on the floor: an unwaited exited child
/// sits a ZOMBIE in drover's process table for the console's whole life —
/// one per `o` (the 1427 live walk: five `open` toasts, five defunct
/// xdg-open under the console's pid). A short-lived waiter thread reaps it;
/// xdg-open exits in milliseconds (it hands off to the browser and
/// returns), so the thread is bounded and the UI thread never waits.
pub(crate) fn spawn_reaped(mut cmd: std::process::Command) -> std::io::Result<()> {
    let child = cmd.spawn()?;
    std::thread::Builder::new()
        .name("drover-open-reap".into())
        .spawn(move || {
            let mut child = child;
            let _ = child.wait();
        })
        .ok();
    Ok(())
}

pub(crate) fn open_url(ui: &mut Ui, url: &str) {
    use std::process::Stdio;
    let spawned = spawn_reaped({
        let mut cmd = std::process::Command::new("xdg-open");
        cmd.arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        cmd
    });
    match spawned {
        Ok(_) => toast(ui, format!("open {}", bounded_url(url)), false),
        Err(e) => toast(ui, format!("xdg-open failed: {e}"), true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // === wave 796: the open `/` prompt owns the screen's highlight ========

    #[test]
    fn the_open_prompt_owns_the_highlight_not_the_stale_last_query() {
        // While typing a fresh query the screen must not keep the PREVIOUS
        // query's hits glowing (the old render read copy_last even under an
        // open prompt — you type `/foo` and `/bar`'s old matches shine on).
        assert_eq!(active_needle(Some("new"), Some("old")), Some("new"));
        assert_eq!(
            active_needle(Some(""), Some("old")),
            None,
            "an empty prompt highlights nothing — no stale glow"
        );
        assert_eq!(
            active_needle(None, Some("old")),
            Some("old"),
            "after the commit the hits stay for n/N"
        );
        assert_eq!(active_needle(None, Some("")), None);
        assert_eq!(active_needle(None, None), None);
    }

    fn lines(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_string()).collect()
    }

    fn st(row: usize, col: usize) -> CopyState {
        CopyState {
            cursor: Pos { row, col },
            anchor: None,
            linewise: false,
        }
    }

    // --- yankable (live bug: `y` on a blank line cleared the clipboard) ---

    // --- footer_keys (wave 647: the keys tail clipped at the standard size,
    // --- hiding `esc exit`) -----------------------------------------------

    /// The STANDARD 150×44 input line is 125 wide minus the `copy ▏` prefix
    /// = 119 for keys: the FULL list (139) does not fit — the tier picker
    /// must give COMPACT, whose whole line (101) fits WITH the hit indicator
    /// riding first (wave 75).
    #[test]
    fn the_standard_input_gets_the_compact_keys_whole() {
        let keys = footer_keys(125 - 6);
        assert_eq!(keys, footer_keys(119));
        assert!(keys.contains("shift+arrows"), "every key stays: {keys}");
        assert!(keys.contains("o open"), "the opener rides too: {keys}");
        assert!(!keys.contains("V lines"), "the glosses go first: {keys}");
        // prefix + keys + the widest hit indicator must fit 125
        assert!(
            6 + 7 + keys.chars().count() <= 125,
            "fits at 150 cols: {keys}"
        );
        assert!(keys.ends_with("esc exit"), "the way out rides last: {keys}");
    }

    // --- footer_line / search_hint (wave 950: at 60×16 the input line is
    // --- 34 columns — MIN itself (36) clipped `esc exit` invisible, the
    // --- search hint clipped to `esc ca`) ---------------------------------

    /// The live 60×16 geometry: `copy ▏` (6) on a 34-column line = 28 for
    /// the keys — no tier fits, the keys YIELD WHOLE SEGMENTS and the way
    /// out stays. With a hit indicator (`  ⌕ 2/6` = 7) the budget starves
    /// further; the exit is the last to yield and never goes.
    #[test]
    fn the_narrow_stand_footer_yields_segments_but_never_the_exit() {
        let keys = footer_line(28);
        assert_eq!(
            keys, " hjkl · v select · esc exit",
            "`y yank` yielded whole: {keys}"
        );
        assert!(keys.ends_with("esc exit"), "the way out stays: {keys}");
        let keys = footer_line(21);
        assert_eq!(
            keys, " hjkl · esc exit",
            "verbs yield, the exit stays: {keys}"
        );
        assert_eq!(footer_line(8), "esc exit", "starving: only the exit rides");
    }

    /// A fitting tier rides byte-identical to the old footer_keys contract
    /// (the yielding exists only where the tier itself overflows).
    #[test]
    fn a_fitting_tier_rides_whole_byte_stable() {
        assert_eq!(footer_line(119), footer_keys(119), "the standard 150×44");
        assert_eq!(footer_line(200), footer_keys(200), "FULL at wide");
        assert_eq!(footer_line(40), footer_keys(40), "MIN fits its own width");
        assert_eq!(footer_line(36), " hjkl · v select · y yank · esc exit");
    }

    /// The `/`-prompt's hint with a query: `esc cancel` never yields, the
    /// live count yields only after the verb — the static hint clipped its
    /// tail to `esc ca` on the 34-column line (wave 950).
    #[test]
    fn the_search_hint_keeps_the_cancel_and_yields_verb_then_count() {
        // Wide (the standard 125-column line's budget): byte-identical.
        assert_eq!(
            search_hint(111, 6, true, false),
            "⌕ 6 · ⏎ jump · esc cancel"
        );
        // The live 60×16 budget (34 - prefix 8 - caret 1 - pad 2 - floor 3):
        assert_eq!(search_hint(20, 6, true, false), "⌕ 6 · esc cancel");
        // Starving: the count yields with the verb at 16, then only the
        // exit is the last truth on the line.
        assert_eq!(search_hint(16, 6, true, false), "⌕ 6 · esc cancel");
        assert_eq!(search_hint(15, 6, true, false), "esc cancel");
        assert_eq!(search_hint(1, 6, true, false), "esc cancel");
    }

    /// The backward prompt (`?`) names itself: `⌕?` on the count, the verb
    /// says UP — a hint selling a downward jump while Enter walks up would
    /// lie about the hand. The empty back prompt has no direction to sell
    /// yet (nothing committed): it reads exactly like the forward one.
    #[test]
    fn the_backward_prompt_sells_its_own_direction() {
        assert_eq!(
            search_hint(111, 6, true, true),
            "⌕? 6 · ⏎ jump up · esc cancel"
        );
        // Starving keeps the way out (the family contract).
        assert_eq!(search_hint(15, 6, true, true), "esc cancel");
        assert_eq!(
            search_hint(111, 0, false, true),
            search_hint(111, 0, false, false),
            "the empty prompt has no aim to name"
        );
    }

    /// The 884/773 rule at the prompt's first paint (wave 1019 live find):
    /// the BARE prompt painted `⌕ 0 · ⏎ jump · esc cancel` — but Enter on
    /// an empty query only dismisses, it does not jump, and nothing has
    /// been counted. The empty prompt sells the expected hand and the way
    /// out, nothing else; the typed prompt keeps its verbs.
    #[test]
    fn the_empty_prompt_sells_only_the_expected_hand_and_the_way_out() {
        let bare = search_hint(111, 0, false, false);
        assert!(
            bare.contains("type to search"),
            "the bare prompt names the expected hand: {bare}"
        );
        assert!(bare.contains("esc cancel"), "the way out is kept: {bare}");
        assert!(
            !bare.contains("jump"),
            "⏎ does not jump on an empty query — unsold: {bare}"
        );
        assert!(
            !bare.contains('⌕'),
            "nothing has been counted yet — no counter: {bare}"
        );
        // And the typed prompt differs: the verbs come back the moment a
        // character exists (the same width).
        assert_eq!(
            search_hint(111, 0, true, false),
            "⌕ 0 · ⏎ jump · esc cancel"
        );
    }

    /// A wide terminal earns the full glosses; a narrow one keeps the exit
    /// contract on ONE line whatever the budget (MIN always fits ≥ its own
    /// width, and even a starving budget returns MIN, never a panic).
    #[test]
    fn tiers_by_budget_min_always_fits_and_exit_rides_last() {
        // The boundary rides the const itself, not a stale number (the
        // backward `?` grew FULL by three columns).
        let full = footer_keys(200);
        assert_eq!(footer_keys(full.chars().count()), full, "FULL at wide");
        assert!(
            full.contains("/ ? search"),
            "the wide tier carries the backward search: {full}"
        );
        assert!(footer_keys(101).contains("/ ?"), "COMPACT names it too");
        let compact = footer_keys(101);
        assert!(
            compact.contains("y yank") && compact.contains("o open"),
            "COMPACT keeps the verbs: {compact}"
        );
        assert!(compact.ends_with("esc exit"));
        let min = footer_keys(40);
        assert!(min.ends_with("esc exit"), "MIN keeps the exit: {min}");
        assert_eq!(footer_keys(1), min, "a starving budget never panics");
        assert_eq!(min, " hjkl · v select · y yank · esc exit");
    }

    #[test]
    fn yankable_is_none_on_a_blank_line() {
        let ls = lines(&["prompt$ ", "", ""]);
        assert_eq!(
            yankable(&st(1, 0), &ls),
            None,
            "blank line = nothing to copy"
        );
        assert_eq!(yankable(&st(0, 0), &[]), None, "empty screen = nothing");
    }

    // --- link_at (o opens the URL under the cursor, never a re-type) -------

    #[test]
    fn link_at_hands_the_url_the_cursor_sits_on() {
        let ls = lines(&["see https://example.com/x for details"]);
        // "see " is 4 chars; the URL spans cols 4..24.
        assert_eq!(link_at(&ls, 0, 3), None, "before the URL — honest miss");
        assert_eq!(
            link_at(&ls, 0, 4),
            Some("https://example.com/x".into()),
            "on the scheme's first char"
        );
        assert_eq!(
            link_at(&ls, 0, 12),
            Some("https://example.com/x".into()),
            "mid-URL"
        );
        assert_eq!(
            link_at(&ls, 0, 24),
            Some("https://example.com/x".into()),
            "on the last URL char"
        );
        assert_eq!(link_at(&ls, 0, 25), None, "the space after is not the link");
    }

    #[test]
    fn link_at_trims_prose_punctuation_but_keeps_the_urls_own_paren() {
        // The sentence's dot binds to prose; the URL ends at `/a`.
        // "docs at " is 8 chars: the URL spans cols 8..28, the dot sits at 29.
        let ls = lines(&["docs at https://example.com/a. Next"]);
        assert_eq!(link_at(&ls, 0, 8), Some("https://example.com/a".into()));
        assert_eq!(
            link_at(&ls, 0, 28),
            Some("https://example.com/a".into()),
            "the char before the dot"
        );
        assert_eq!(link_at(&ls, 0, 29), None, "the trimmed dot is not the link");
        // A wrapping `)` the URL never opened is prose.
        let ls = lines(&["(see https://example.com/a)"]);
        assert_eq!(link_at(&ls, 0, 5), Some("https://example.com/a".into()));
        // A `)` the URL itself opened stays (Wikipedia-style titles).
        let ls = lines(&["wiki https://en.wikipedia.org/wiki/Rust_(lang) ok"]);
        assert_eq!(
            link_at(&ls, 0, 5),
            Some("https://en.wikipedia.org/wiki/Rust_(lang)".into())
        );
    }

    #[test]
    fn link_at_picks_the_span_under_the_cursor_among_many() {
        let ls = lines(&["a http://a.io b https://b.io c"]);
        assert_eq!(link_at(&ls, 0, 2), Some("http://a.io".into()));
        assert_eq!(link_at(&ls, 0, 16), Some("https://b.io".into()));
        assert_eq!(link_at(&ls, 0, 14), None, "between the two — no link");
    }

    #[test]
    fn link_at_is_char_wise_not_byte_wise() {
        // 8 wide chars before the scheme: a byte-indexed slice would split
        // the multibyte text (panic or garbage) — cols are chars (Pos law).
        let ls = lines(&["проверь https://example.com/я"]);
        assert_eq!(link_at(&ls, 0, 4), None, "inside the cyrillic word");
        assert_eq!(
            link_at(&ls, 0, 8),
            Some("https://example.com/я".into()),
            "the scheme starts after the wide prefix"
        );
        assert_eq!(
            link_at(&ls, 0, 28),
            Some("https://example.com/я".into()),
            "on the trailing wide char"
        );
    }

    #[test]
    fn link_at_refuses_bare_schemes_and_beyond_the_frame() {
        assert_eq!(
            link_at(&lines(&["link https:// stop"]), 0, 7),
            None,
            "a bare scheme is not a link"
        );
        assert_eq!(
            link_at(&lines(&["x https://. y"]), 0, 2),
            None,
            "scheme + punctuation only = still nothing"
        );
        assert_eq!(link_at(&lines(&[""]), 0, 0), None, "empty row");
        assert_eq!(link_at(&lines(&["no url here"]), 0, 0), None, "plain text");
        assert_eq!(link_at(&lines(&["a"]), 9, 0), None, "past the last row");
        assert_eq!(
            link_at(&lines(&["see https://e.io"]), 0, 900),
            None,
            "a cursor far past the URL is an honest miss, not a panic"
        );
        // The capture hands logical lines (herdr #1282's contract, the
        // wave-1214 metering): a wrap never reaches the wire split, so a
        // scheme-less fragment row cannot exist — and the detector must
        // never fabricate one by gluing neighbors. The row is the truth.
        let ls = lines(&["https://example.com/long", "url-continues"]);
        assert_eq!(
            link_at(&ls, 0, 0),
            Some("https://example.com/long".into()),
            "the row's own link opens"
        );
        assert_eq!(
            link_at(&ls, 1, 5),
            None,
            "a scheme-less fragment is an honest miss — no fabricated join"
        );
    }

    #[test]
    fn a_source_ended_row_at_the_frames_width_never_glues_the_next_line() {
        // The wave-1388 live find (BACKLOG #77): the echo line filled the
        // pane — its length is the frame's longest — but the SOURCE ended
        // it, and tmux's capture keeps the next row its own line. The old
        // observed-width seam walk glued them and `o`/hover fabricated
        // `…/linkdocs` (the url's tail + the next row's head).
        let echo = "kkk@kkk:~/dev/drover$ echo docs: https://example.com/very/long/link";
        let ls = lines(&[echo, "docs: https://example.com/very/long/link"]);
        assert_eq!(
            ls[0].chars().count(),
            67,
            "the echo row is the frame's longest — the old walk's wrap evidence"
        );
        assert!(ls[1].chars().count() < ls[0].chars().count());
        assert_eq!(
            link_at(&ls, 1, 0),
            None,
            "the next row's head is an honest miss, not a re-joined lie"
        );
        assert_eq!(
            link_at(&ls, 1, 6),
            Some("https://example.com/very/long/link".into()),
            "the row's own url opens — alone, no glued head"
        );
        assert_eq!(
            link_at(&ls, 0, 33),
            Some("https://example.com/very/long/link".into()),
            "the full row's own url opens — no tail glued either"
        );
    }

    #[test]
    fn consecutive_full_rows_of_a_painted_screen_stay_separate() {
        // Agent TUIs paint row by row: consecutive rows at the pane's full
        // width are NOT wraps (the capture keeps them apart), so a url
        // ending a row must not absorb the next row's head.
        let ls = lines(&[
            "https://example.com/one/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "https://example.com/two/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            "plain row",
        ]);
        assert_eq!(ls[0].chars().count(), 64, "row 0 fills the frame's width");
        assert_eq!(ls[1].chars().count(), 64, "row 1 fills it too");
        assert_eq!(
            link_at(&ls, 0, 10),
            Some("https://example.com/one/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into()),
            "row 0's own url — the next row's scheme never joins the span"
        );
        assert_eq!(
            link_at(&ls, 1, 30),
            Some("https://example.com/two/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into()),
            "row 1's own url"
        );
    }

    #[test]
    fn the_wrapped_link_opens_whole_because_the_capture_joined_it() {
        // herdr #1282's contract lives at the CAPTURE layer: tmux's
        // `capture-pane -J` hands the wrap's logical line WHOLE, so the
        // detector reads one long row and any fragment opens the whole
        // url — no walk, no glue.
        let joined = "https://example.com/very/long/path/that/wrapsacross/the/seam.".to_string();
        let ls = lines(&[joined.as_str()]);
        assert_eq!(
            link_at(&ls, 0, 59),
            Some("https://example.com/very/long/path/that/wrapsacross/the/seam".into()),
            "a fragment deep in the line — even the url's last char — opens it whole"
        );
        assert_eq!(
            link_at(&ls, 0, 60),
            None,
            "the cursor on the trimmed sentence-dot is a miss, as ever"
        );
    }

    #[test]
    fn a_cursor_far_past_its_own_row_is_still_an_honest_miss() {
        // The cursor lives on its row or finds nothing.
        let ls = lines(&["short", "https://example.com/aaaaaaaaaaaaaaaaaaaaaaaaaaaa"]);
        assert_eq!(link_at(&ls, 0, 3), None, "no link on this row");
        assert_eq!(link_at(&ls, 0, 900), None, "not a panic either");
    }

    // --- the o-door's toast names the link bounded (wave 1154) ------------

    /// The zombie law (the 1427 live walk's find): an unwaited exited child
    /// sits a defunct in drover's process table for the console's whole
    /// life — one per `o`. The reaper thread must let the child RUN to
    /// completion (the marker file appears) and consume its exit — the
    /// UI thread never waits (the 22/23 freeze class), the table stays
    /// clean (live: pgrep defunct = 0 after opens on the new binary).
    #[test]
    fn the_reaped_child_runs_to_completion_and_is_waited() {
        let dir = std::env::temp_dir().join(format!("drover-reap-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let marker = dir.join("done");
        let mut cmd = std::process::Command::new("sh");
        cmd.arg("-c")
            .arg(format!("sleep 0.15; touch {}", marker.display()))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        spawn_reaped(cmd).expect("the reaped spawn");
        // The reaper's wait must not kill or abandon the child: it runs to
        // its own end and leaves the marker.
        let mut seen = false;
        for _ in 0..40 {
            if marker.exists() {
                seen = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(seen, "the child ran to completion under the reaper");
        // The exit is CONSUMED: give the waiter its turn, then a zombie
        // would only be observable via waitpid — the thread's `wait()` is
        // the consumption. The contract's live half (pgrep defunct = 0)
        // rides the wave's E2E.
        std::thread::sleep(std::time::Duration::from_millis(150));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_open_toast_shortens_a_long_url_head_dots_tail() {
        let long = format!(
            "https://example.com/t/{}{}",
            "v".repeat(55),
            "/seamtail1154b"
        );
        let shown = bounded_url(&long);
        assert!(
            shown.starts_with("https://example.com/t/"),
            "the head is the url's own head: {shown}"
        );
        assert!(
            shown.ends_with("eamtail1154b"),
            "the tail is the url's own tail: {shown}"
        );
        assert_eq!(shown.chars().count(), 49, "36 head + … + 12 tail");
        assert!(
            format!("open {shown}").chars().count() <= 60,
            "the toast paints ONE row in the 60-col box"
        );
    }

    #[test]
    fn a_short_url_rides_the_toast_whole() {
        assert_eq!(bounded_url("https://short.io/x"), "https://short.io/x");
        let at_limit = format!("https://{}", "a".repeat(35)); // 44 chars ≤ 48
        assert_eq!(bounded_url(&at_limit), at_limit, "no bounds under the cap");
    }

    #[test]
    fn word_span_is_the_inclusive_span_under_the_cell() {
        let ls = lines(&["alpha beta", "", "  pad"]);
        // The word under 'b' of "beta": cols 6..9 inclusive — the currency
        // yankable slices with (the end col needs no +1 at the call site).
        assert_eq!(word_span(&ls, 0, 6), Some((6, 9)));
        assert_eq!(
            word_span(&ls, 0, 9),
            Some((6, 9)),
            "the end col finds the same word"
        );
        assert_eq!(word_span(&ls, 0, 0), Some((0, 4)));
        // Whitespace and empty rows: honest None — no selection.
        assert_eq!(word_span(&ls, 0, 5), None, "the space between words");
        assert_eq!(word_span(&ls, 1, 0), None, "an empty line");
        assert_eq!(word_span(&ls, 2, 0), None, "leading spaces are not a word");
        assert_eq!(word_span(&ls, 2, 2), Some((2, 4)));
        // Past the line end clamps onto the last char's word.
        assert_eq!(word_span(&ls, 0, 99), Some((6, 9)));
        assert_eq!(word_span(&ls, 99, 0), None, "no such row");
    }

    #[test]
    fn yankable_returns_the_line_or_selection() {
        let ls = lines(&["COPYMARK alpha", "", "tail"]);
        // No selection: the current line, as text_to_copy does.
        assert_eq!(yankable(&st(0, 0), &ls).as_deref(), Some("COPYMARK alpha"));
        // A selection: exactly the selected cells.
        let sel = CopyState {
            cursor: Pos { row: 0, col: 7 },
            anchor: Some(Pos { row: 0, col: 0 }),
            linewise: false,
        };
        assert_eq!(yankable(&sel, &ls).as_deref(), Some("COPYMARK"));
    }

    // --- classify ---

    #[test]
    fn classify_keys_hjkl_arrows_vim_y_esc() {
        let n = KeyModifiers::NONE;
        assert_eq!(
            classify_copy_key(KeyCode::Char('h'), n),
            CopyKey::Move(Motion::Left)
        );
        assert_eq!(
            classify_copy_key(KeyCode::Left, n),
            CopyKey::Move(Motion::Left)
        );
        assert_eq!(
            classify_copy_key(KeyCode::Char('j'), n),
            CopyKey::Move(Motion::Down)
        );
        assert_eq!(
            classify_copy_key(KeyCode::Down, n),
            CopyKey::Move(Motion::Down)
        );
        assert_eq!(
            classify_copy_key(KeyCode::Char('k'), n),
            CopyKey::Move(Motion::Up)
        );
        assert_eq!(classify_copy_key(KeyCode::Up, n), CopyKey::Move(Motion::Up));
        assert_eq!(
            classify_copy_key(KeyCode::Char('l'), n),
            CopyKey::Move(Motion::Right)
        );
        assert_eq!(
            classify_copy_key(KeyCode::Right, n),
            CopyKey::Move(Motion::Right)
        );
        assert_eq!(
            classify_copy_key(KeyCode::PageUp, n),
            CopyKey::Move(Motion::PageUp)
        );
        assert_eq!(
            classify_copy_key(KeyCode::PageDown, n),
            CopyKey::Move(Motion::PageDown)
        );
        assert_eq!(
            classify_copy_key(KeyCode::Char('g'), n),
            CopyKey::Move(Motion::Top)
        );
        assert_eq!(
            classify_copy_key(KeyCode::Char('G'), n),
            CopyKey::Move(Motion::Bottom)
        );
        assert_eq!(
            classify_copy_key(KeyCode::Char('v'), n),
            CopyKey::ToggleAnchor
        );
        assert_eq!(classify_copy_key(KeyCode::Char('y'), n), CopyKey::Yank);
        assert_eq!(classify_copy_key(KeyCode::Char('o'), n), CopyKey::Open);
        assert_eq!(classify_copy_key(KeyCode::Esc, n), CopyKey::Exit);
        assert_eq!(classify_copy_key(KeyCode::Char('x'), n), CopyKey::Ignore);
        // herdr's twins: Enter yanks like y, q leaves like esc, Space
        // anchors like v.
        assert_eq!(classify_copy_key(KeyCode::Enter, n), CopyKey::Yank);
        assert_eq!(classify_copy_key(KeyCode::Char('q'), n), CopyKey::Exit);
        assert_eq!(
            classify_copy_key(KeyCode::Char(' '), n),
            CopyKey::ToggleAnchor
        );
        // The four page chords are the mode's own ctrl grammar.
        assert_eq!(
            classify_copy_key(KeyCode::Char('b'), KeyModifiers::CONTROL),
            CopyKey::Move(Motion::PageUp)
        );
        assert_eq!(
            classify_copy_key(KeyCode::Char('f'), KeyModifiers::CONTROL),
            CopyKey::Move(Motion::PageDown)
        );
        assert_eq!(
            classify_copy_key(KeyCode::Char('u'), KeyModifiers::CONTROL),
            CopyKey::Move(Motion::HalfPageUp)
        );
        assert_eq!(
            classify_copy_key(KeyCode::Char('d'), KeyModifiers::CONTROL),
            CopyKey::Move(Motion::HalfPageDown)
        );
        // Any other ctrl chord stays the mode's nobody.
        assert_eq!(
            classify_copy_key(KeyCode::Char('x'), KeyModifiers::CONTROL),
            CopyKey::Ignore
        );
        // The big-word and paragraph keys ride their motions.
        assert_eq!(
            classify_copy_key(KeyCode::Char('W'), n),
            CopyKey::Move(Motion::BigWordNext)
        );
        assert_eq!(
            classify_copy_key(KeyCode::Char('B'), n),
            CopyKey::Move(Motion::BigWordPrev)
        );
        assert_eq!(
            classify_copy_key(KeyCode::Char('E'), n),
            CopyKey::Move(Motion::BigWordEnd)
        );
        assert_eq!(
            classify_copy_key(KeyCode::Char('{'), n),
            CopyKey::Move(Motion::ParaPrev)
        );
        assert_eq!(
            classify_copy_key(KeyCode::Char('}'), n),
            CopyKey::Move(Motion::ParaNext)
        );
    }

    #[test]
    fn shift_arrows_extend_selection_not_move() {
        let s = KeyModifiers::SHIFT;
        assert_eq!(
            classify_copy_key(KeyCode::Left, s),
            CopyKey::Extend(Motion::Left)
        );
        assert_eq!(
            classify_copy_key(KeyCode::Right, s),
            CopyKey::Extend(Motion::Right)
        );
        assert_eq!(
            classify_copy_key(KeyCode::Up, s),
            CopyKey::Extend(Motion::Up)
        );
        assert_eq!(
            classify_copy_key(KeyCode::Down, s),
            CopyKey::Extend(Motion::Down)
        );
        // shift+h (plain char) is still just a char, not an arrow.
        assert_eq!(
            classify_copy_key(KeyCode::Char('h'), s),
            CopyKey::Move(Motion::Left)
        );
    }

    #[test]
    fn ctrl_keys_are_ignored_here() {
        // ctrl+q quits globally before copy mode sees the key.
        assert_eq!(
            classify_copy_key(KeyCode::Char('q'), KeyModifiers::CONTROL),
            CopyKey::Ignore
        );
    }

    // --- motions & bounds ---

    #[test]
    fn movement_clamps_at_all_boundaries() {
        let l = lines(&["abc", "", "xy"]);
        // left at col 0 stays; right at line end stays on last char.
        assert_eq!(
            apply_motion(&st(0, 0), &l, Motion::Left, 4, 150).cursor,
            Pos { row: 0, col: 0 }
        );
        assert_eq!(
            apply_motion(&st(0, 2), &l, Motion::Right, 4, 150).cursor,
            Pos { row: 0, col: 2 }
        );
        assert_eq!(
            apply_motion(&st(0, 1), &l, Motion::Right, 4, 150).cursor,
            Pos { row: 0, col: 2 }
        );
        // up at row 0 stays; down at last row stays.
        assert_eq!(
            apply_motion(&st(0, 1), &l, Motion::Up, 4, 150).cursor,
            Pos { row: 0, col: 1 }
        );
        assert_eq!(
            apply_motion(&st(2, 1), &l, Motion::Down, 4, 150).cursor,
            Pos { row: 2, col: 1 }
        );
        // moving onto a shorter/empty line re-clamps col.
        assert_eq!(
            apply_motion(&st(0, 2), &l, Motion::Down, 4, 150).cursor,
            Pos { row: 1, col: 0 }
        );
        assert_eq!(
            apply_motion(&st(1, 0), &l, Motion::Down, 4, 150).cursor,
            Pos { row: 2, col: 0 }
        );
        // page moves clamp; page size 0 treated as 1.
        assert_eq!(
            apply_motion(&st(1, 0), &l, Motion::PageUp, 10, 150)
                .cursor
                .row,
            0
        );
        assert_eq!(
            apply_motion(&st(1, 0), &l, Motion::PageDown, 10, 150)
                .cursor
                .row,
            2
        );
        assert_eq!(
            apply_motion(&st(1, 0), &l, Motion::PageDown, 0, 150)
                .cursor
                .row,
            2
        );
        // g / G.
        assert_eq!(
            apply_motion(&st(2, 1), &l, Motion::Top, 4, 150).cursor,
            Pos { row: 0, col: 0 }
        );
        assert_eq!(
            apply_motion(&st(0, 1), &l, Motion::Bottom, 4, 150).cursor,
            Pos { row: 2, col: 0 }
        );
    }

    #[test]
    fn empty_text_is_safe() {
        let l: Vec<String> = vec![];
        let s = apply_motion(&st(3, 3), &l, Motion::Down, 4, 150);
        assert_eq!(s.cursor, Pos { row: 0, col: 0 });
        assert_eq!(
            apply_motion(&st(0, 0), &l, Motion::Bottom, 4, 150)
                .cursor
                .row,
            0
        );
        assert_eq!(clamp_to(&l, Pos { row: 9, col: 9 }), Pos { row: 0, col: 0 });
        assert_eq!(text_to_copy(&s, &l), "");
    }

    // --- the cursor lives in the visible columns (wave 932, BACKLOG #41) ---

    /// The ceiling of a row's cursor space is its DISPLAY width, not its char
    /// count: 100 CJK glyphs hold 200 columns, so inside a 148-column pane
    /// (the standard 150×44 console minus borders) the visible columns end at
    /// char 73. The old char-only ceiling let `l`/`$` walk to char 99 —
    /// column 198, where `hslice_line` drops the cell: the cursor moved but
    /// the screen said nothing.
    #[test]
    fn the_wide_row_ceiling_is_visible_columns_not_char_count() {
        let wide = "日".repeat(100);
        assert_eq!(row_window_end(&wide, 148), 73, "74 glyphs = 148 columns");
        assert_eq!(
            row_window_end(&wide, 150),
            74,
            "columns 148–149 earn glyph 75"
        );
        // A row that fits keeps its char end — ASCII behavior unchanged.
        assert_eq!(row_window_end("abc", 148), 2);
        assert_eq!(row_window_end("", 148), 0, "the empty row's floor");
        // A glyph straddling the right edge is not paintable — it is past
        // the ceiling (the hslice_line drop, now unreachable by motion).
        assert_eq!(row_window_end(&wide, 147), 72, "147 columns hold 73 glyphs");
    }

    #[test]
    fn viewport_motions_never_leave_the_visible_columns() {
        let wide = "日".repeat(100);
        let l = lines(&[wide.as_str(), "abc"]);
        let w = 148;
        // `l` walks to the visible end and STOPS — no invisible tail.
        let end = apply_motion(&st(0, 72), &l, Motion::Right, 4, w).cursor;
        assert_eq!(end, Pos { row: 0, col: 73 });
        assert_eq!(
            apply_motion(&st(0, 73), &l, Motion::Right, 4, w).cursor,
            Pos { row: 0, col: 73 },
            "the ceiling holds — the cell stays paintable"
        );
        // `$` is the line's last VISIBLE column (the cut says `x148+`).
        assert_eq!(
            apply_motion(&st(0, 0), &l, Motion::LineEnd, 4, w).cursor,
            Pos { row: 0, col: 73 }
        );
        // `0` is still the true line start.
        assert_eq!(
            apply_motion(&st(0, 73), &l, Motion::LineStart, 4, w).cursor,
            Pos { row: 0, col: 0 }
        );
        // Row motions re-clamp onto the new row's visible columns: walking
        // down from char 90 on a short ASCII row must not strand the cursor
        // past the wide row's window.
        assert_eq!(
            apply_motion(&st(1, 90), &l, Motion::Up, 4, w).cursor,
            Pos { row: 0, col: 73 }
        );
    }

    /// Search is the one honest way past the window: the landing is TEXT
    /// truth (yank reads from the real position), while the paint parks the
    /// cell on the last paintable glyph. The first viewport keypress then
    /// re-enters the visible columns — the paint never moves (it was parked
    /// on the edge glyph all along), so the operator never sees a jump.
    #[test]
    fn a_search_landing_stays_truthful_and_the_paint_parks_at_the_edge() {
        let wide = "日".repeat(100);
        let l = lines(&[format!("{wide} err").as_str()]);
        let w = 148;
        let j = search_jump(&st(0, 0), &l, "err", true);
        assert_eq!(
            j.cursor,
            Pos { row: 0, col: 101 },
            "100 glyphs + the space before `err` — the text, not the window"
        );
        // The paint parks: the visible cell is the last paintable glyph.
        assert_eq!(cursor_cell(l[0].as_str(), 101, w), 73);
        // The first keypress re-enters the visible columns (from either
        // side — the parked edge glyph was the visible cell all along).
        assert_eq!(
            apply_motion(&j, &l, Motion::Left, 4, w).cursor,
            Pos { row: 0, col: 73 }
        );
        assert_eq!(
            apply_motion(&j, &l, Motion::Right, 4, w).cursor,
            Pos { row: 0, col: 73 }
        );
        // From there the walk is honest again.
        assert_eq!(
            apply_motion(&j, &l, Motion::Left, 4, w)
                .cursor
                .col
                .saturating_sub(1),
            72,
            "the next press walks the visible columns"
        );
        // A mid-window cursor paints its own glyph.
        assert_eq!(cursor_cell(l[0].as_str(), 5, w), 5);
    }

    #[test]
    fn motions_preserve_anchor() {
        let l = lines(&["abc", "def"]);
        let s = CopyState {
            cursor: Pos { row: 0, col: 0 },
            anchor: Some(Pos { row: 0, col: 1 }),
            linewise: false,
        };
        assert_eq!(apply_motion(&s, &l, Motion::Down, 4, 150).anchor, s.anchor);
    }

    // --- word & line motions (P1.1 dobor) ---

    #[test]
    fn word_motions_w_be_and_line_ends() {
        // "alpha beta gamma" → 0-4 alpha, 6-9 beta, 11-15 gamma; max_col 15.
        let l = lines(&["alpha beta gamma", "delta"]);
        // w: from a word start → start of the next word; mid-word → next word start.
        assert_eq!(
            apply_motion(&st(0, 0), &l, Motion::WordNext, 4, 150).cursor,
            Pos { row: 0, col: 6 }
        );
        assert_eq!(
            apply_motion(&st(0, 2), &l, Motion::WordNext, 4, 150).cursor,
            Pos { row: 0, col: 6 }
        );
        assert_eq!(
            apply_motion(&st(0, 6), &l, Motion::WordNext, 4, 150).cursor,
            Pos { row: 0, col: 11 }
        );
        // w on the last word: nothing after → line end.
        assert_eq!(
            apply_motion(&st(0, 11), &l, Motion::WordNext, 4, 150).cursor,
            Pos { row: 0, col: 15 }
        );
        // b: mid-word → current word start; on a word start → previous; first → 0.
        assert_eq!(
            apply_motion(&st(0, 2), &l, Motion::WordPrev, 4, 150).cursor,
            Pos { row: 0, col: 0 }
        );
        assert_eq!(
            apply_motion(&st(0, 7), &l, Motion::WordPrev, 4, 150).cursor,
            Pos { row: 0, col: 6 }
        );
        assert_eq!(
            apply_motion(&st(0, 0), &l, Motion::WordPrev, 4, 150).cursor,
            Pos { row: 0, col: 0 }
        );
        // e: end of current word; from whitespace → end of next word; last → end.
        assert_eq!(
            apply_motion(&st(0, 2), &l, Motion::WordEnd, 4, 150).cursor,
            Pos { row: 0, col: 4 }
        );
        assert_eq!(
            apply_motion(&st(0, 5), &l, Motion::WordEnd, 4, 150).cursor,
            Pos { row: 0, col: 9 }
        );
        assert_eq!(
            apply_motion(&st(0, 15), &l, Motion::WordEnd, 4, 150).cursor,
            Pos { row: 0, col: 15 }
        );
        // 0 / $: line start / line end.
        assert_eq!(
            apply_motion(&st(0, 9), &l, Motion::LineStart, 4, 150).cursor,
            Pos { row: 0, col: 0 }
        );
        assert_eq!(
            apply_motion(&st(0, 0), &l, Motion::LineEnd, 4, 150).cursor,
            Pos { row: 0, col: 15 }
        );
        // "delta" line: max_col 4.
        assert_eq!(
            apply_motion(&st(1, 0), &l, Motion::LineEnd, 4, 150).cursor,
            Pos { row: 1, col: 4 }
        );
        assert_eq!(
            apply_motion(&st(1, 0), &l, Motion::LineStart, 4, 150).cursor,
            Pos { row: 1, col: 0 }
        );
    }

    #[test]
    fn small_words_hop_tokens_big_words_ride_paths_whole() {
        // "foo/bar  baz.toml  x--y": SMALL words are class runs —
        // "foo", "/", "bar", "baz", ".", "toml", "x", "--", "y" — so w
        // hops token by token; BIG words are non-whitespace runs — the
        // paths and the dashed token ride WHOLE (the old w/b/e law).
        let l = lines(&["foo/bar  baz.toml  x--y"]);
        // w (small): 0 "foo" → 3 "/" → 4 "bar" → 9 "baz" → 12 "." …
        assert_eq!(
            apply_motion(&st(0, 0), &l, Motion::WordNext, 4, 150).cursor,
            Pos { row: 0, col: 3 }
        );
        assert_eq!(
            apply_motion(&st(0, 3), &l, Motion::WordNext, 4, 150).cursor,
            Pos { row: 0, col: 4 }
        );
        assert_eq!(
            apply_motion(&st(0, 4), &l, Motion::WordNext, 4, 150).cursor,
            Pos { row: 0, col: 9 }
        );
        // from the second of the two spaces → the next word start.
        assert_eq!(
            apply_motion(&st(0, 8), &l, Motion::WordNext, 4, 150).cursor,
            Pos { row: 0, col: 9 }
        );
        // W (big): the whole path is one step — the old w truth.
        assert_eq!(
            apply_motion(&st(0, 0), &l, Motion::BigWordNext, 4, 150).cursor,
            Pos { row: 0, col: 9 }
        );
        assert_eq!(
            apply_motion(&st(0, 9), &l, Motion::BigWordNext, 4, 150).cursor,
            Pos { row: 0, col: 19 }
        );
        // e (small): the '.' token's end; E (big): "baz.toml"'s end.
        assert_eq!(
            apply_motion(&st(0, 10), &l, Motion::WordEnd, 4, 150).cursor,
            Pos { row: 0, col: 11 }
        );
        assert_eq!(
            apply_motion(&st(0, 10), &l, Motion::BigWordEnd, 4, 150).cursor,
            Pos { row: 0, col: 16 }
        );
        // e always moves forward: on "x--y" the token ends hop x→--→y
        // (the '--' separator run spans cols 20..21 — its end is 21).
        assert_eq!(
            apply_motion(&st(0, 19), &l, Motion::WordEnd, 4, 150).cursor,
            Pos { row: 0, col: 21 }
        );
        assert_eq!(
            apply_motion(&st(0, 21), &l, Motion::WordEnd, 4, 150).cursor,
            Pos { row: 0, col: 22 }
        );
        // E rides the dashed token whole.
        assert_eq!(
            apply_motion(&st(0, 19), &l, Motion::BigWordEnd, 4, 150).cursor,
            Pos { row: 0, col: 22 }
        );
        // 0 / $ unchanged; b (small) hops back token by token, B rides.
        assert_eq!(
            apply_motion(&st(0, 19), &l, Motion::LineEnd, 4, 150).cursor,
            Pos { row: 0, col: 22 }
        );
        assert_eq!(
            apply_motion(&st(0, 22), &l, Motion::WordPrev, 4, 150).cursor,
            Pos { row: 0, col: 20 },
            "b: the start of the token left of the cursor ('--' starts at 20)"
        );
        assert_eq!(
            apply_motion(&st(0, 22), &l, Motion::BigWordPrev, 4, 150).cursor,
            Pos { row: 0, col: 19 }
        );
        assert_eq!(
            apply_motion(&st(0, 19), &l, Motion::BigWordPrev, 4, 150).cursor,
            Pos { row: 0, col: 9 }
        );
    }

    #[test]
    fn word_motions_stay_on_empty_lines() {
        let l = lines(&["", "", "abc"]);
        assert_eq!(
            apply_motion(&st(0, 0), &l, Motion::WordNext, 4, 150).cursor,
            Pos { row: 0, col: 0 }
        );
        assert_eq!(
            apply_motion(&st(0, 0), &l, Motion::WordEnd, 4, 150).cursor,
            Pos { row: 0, col: 0 }
        );
        assert_eq!(
            apply_motion(&st(0, 0), &l, Motion::LineEnd, 4, 150).cursor,
            Pos { row: 0, col: 0 }
        );
    }

    /// `{` walks to paragraph tops: mid-paragraph → its own top; at the
    /// top → the previous paragraph's top; a blank-row cursor rides to
    /// the nearest top. `}` lands on the next paragraph's first row.
    #[test]
    fn paragraph_motions_land_on_paragraph_starts() {
        // rows: 0 "one", 1 "two", 2 "", 3 "", 4 "three", 5 "", 6 "four"
        let l = lines(&["one", "two", "", "", "three", "", "four"]);
        // Mid-paragraph: `{` rides to its own top.
        assert_eq!(
            apply_motion(&st(1, 1), &l, Motion::ParaPrev, 4, 150).cursor,
            Pos { row: 0, col: 0 }
        );
        // At a paragraph's top: the PREVIOUS paragraph's top.
        assert_eq!(
            apply_motion(&st(0, 0), &l, Motion::ParaPrev, 4, 150).cursor,
            Pos { row: 0, col: 0 },
            "nothing above — the top holds"
        );
        assert_eq!(
            apply_motion(&st(4, 2), &l, Motion::ParaPrev, 4, 150).cursor,
            Pos { row: 0, col: 0 },
            "row 4 is its paragraph's TOP (a blank rides above) — one more up"
        );
        // On a blank row: the nearest top above.
        assert_eq!(
            apply_motion(&st(3, 0), &l, Motion::ParaPrev, 4, 150).cursor,
            Pos { row: 0, col: 0 }
        );
        // `}`: mid-paragraph skips its rows and the gap → the next start.
        assert_eq!(
            apply_motion(&st(0, 1), &l, Motion::ParaNext, 4, 150).cursor,
            Pos { row: 4, col: 0 }
        );
        assert_eq!(
            apply_motion(&st(4, 1), &l, Motion::ParaNext, 4, 150).cursor,
            Pos { row: 6, col: 0 }
        );
        // On a blank row: the next paragraph's first row directly.
        assert_eq!(
            apply_motion(&st(2, 0), &l, Motion::ParaNext, 4, 150).cursor,
            Pos { row: 4, col: 0 }
        );
        // The last paragraph holds (the clamp is the floor's own peace).
        assert_eq!(
            apply_motion(&st(6, 0), &l, Motion::ParaNext, 4, 150).cursor,
            Pos { row: 6, col: 0 }
        );
    }

    /// ctrl+u / ctrl+d ride HALF a page (the compose's ctrl+u/d twins'
    /// copy-mode cousins); a page of 6 means three rows per half.
    #[test]
    fn half_page_chords_move_half_the_page() {
        let l = lines(&["", "", "", "", "", "", "", "", ""]);
        assert_eq!(
            apply_motion(&st(8, 0), &l, Motion::HalfPageUp, 6, 150).cursor,
            Pos { row: 5, col: 0 }
        );
        assert_eq!(
            apply_motion(&st(0, 0), &l, Motion::HalfPageDown, 6, 150).cursor,
            Pos { row: 3, col: 0 }
        );
        // The page floor and the row ceiling hold.
        assert_eq!(
            apply_motion(&st(1, 0), &l, Motion::HalfPageUp, 6, 150).cursor,
            Pos { row: 0, col: 0 }
        );
        assert_eq!(
            apply_motion(&st(8, 0), &l, Motion::HalfPageDown, 6, 150).cursor,
            Pos { row: 8, col: 0 }
        );
    }

    #[test]
    fn classify_word_and_line_keys() {
        let n = KeyModifiers::NONE;
        assert_eq!(
            classify_copy_key(KeyCode::Char('w'), n),
            CopyKey::Move(Motion::WordNext)
        );
        assert_eq!(
            classify_copy_key(KeyCode::Char('b'), n),
            CopyKey::Move(Motion::WordPrev)
        );
        assert_eq!(
            classify_copy_key(KeyCode::Char('e'), n),
            CopyKey::Move(Motion::WordEnd)
        );
        assert_eq!(
            classify_copy_key(KeyCode::Char('0'), n),
            CopyKey::Move(Motion::LineStart)
        );
        assert_eq!(
            classify_copy_key(KeyCode::Char('$'), n),
            CopyKey::Move(Motion::LineEnd)
        );
        // non-word keys stay Ignore.
        assert_eq!(classify_copy_key(KeyCode::Char('p'), n), CopyKey::Ignore);
    }

    // --- search (P1.1 dobor) ---

    #[test]
    fn all_matches_finds_row_major_char_safe() {
        let l = lines(&["err one", "x", "two err err", "err"]);
        let ms = all_matches(&l, "err");
        assert_eq!(
            ms,
            vec![
                Pos { row: 0, col: 0 },
                Pos { row: 2, col: 4 },
                Pos { row: 2, col: 8 },
                Pos { row: 3, col: 0 },
            ]
        );
        // Overlapping starts are each reported ("aaa" has two "aa").
        assert_eq!(all_matches(&lines(&["aaa"]), "aa").len(), 2);
        // Empty needle / no match → nothing.
        assert!(all_matches(&l, "").is_empty());
        assert!(all_matches(&l, "zzz").is_empty());
        // Char-safe: the multibyte needle matches at a char (not byte) index.
        let m = all_matches(&lines(&["héllo→世界 err"]), "err");
        assert_eq!(m, vec![Pos { row: 0, col: 9 }]);
    }

    #[test]
    fn find_next_is_strictly_after_and_wraps() {
        let l = lines(&["err one", "plain", "err again"]);
        let m = |r: usize| {
            all_matches(&l, "err")
                .into_iter()
                .find(|p| p.row == r)
                .unwrap()
        };
        // On the first match: `n` goes to the NEXT one, not parks in place.
        assert_eq!(find_next(&l, m(0), "err"), Some(Pos { row: 2, col: 0 }));
        // On the last match: wraps to the first.
        assert_eq!(find_next(&l, m(2), "err"), Some(Pos { row: 0, col: 0 }));
        // From between the matches: the next one.
        assert_eq!(
            find_next(&l, Pos { row: 0, col: 3 }, "err"),
            Some(Pos { row: 2, col: 0 })
        );
        // Past everything on an empty screen or a dead needle → None.
        assert_eq!(find_next(&l, Pos { row: 0, col: 0 }, "zzz"), None);
        assert_eq!(find_next(&[], Pos { row: 0, col: 0 }, "err"), None);
    }

    #[test]
    fn find_prev_is_strictly_before_and_wraps() {
        let l = lines(&["err one", "plain", "err again"]);
        let first = Pos { row: 0, col: 0 };
        // Before the first match → wraps to the LAST one.
        assert_eq!(find_prev(&l, first, "err"), Some(Pos { row: 2, col: 0 }));
        // On the last match → the first one (strictly before; here wrapped).
        assert_eq!(find_prev(&l, Pos { row: 2, col: 0 }, "err"), Some(first));
        // No match → None.
        assert_eq!(find_prev(&l, first, "zzz"), None);
    }

    #[test]
    fn search_jump_moves_and_keeps_the_anchor() {
        let l = lines(&["alpha err", "beta", "err again"]);
        // Selection active: search stretches it to the match instead of
        // dropping the anchor.
        let s = CopyState {
            cursor: Pos { row: 0, col: 0 },
            anchor: Some(Pos { row: 0, col: 2 }),
            linewise: false,
        };
        let j = search_jump(&s, &l, "err", true);
        assert_eq!(j.cursor, Pos { row: 0, col: 6 });
        assert_eq!(j.anchor, Some(Pos { row: 0, col: 2 }));
        assert_eq!(
            selection_range(&j),
            Some((Pos { row: 0, col: 2 }, Pos { row: 0, col: 6 }))
        );
        // No match: untouched (the caller toasts instead).
        let j = search_jump(&s, &l, "zzz", true);
        assert_eq!(j, s);
        // Backward jump lands on the last match.
        let j = search_jump(&st(0, 0), &l, "err", false);
        assert_eq!(j.cursor, Pos { row: 2, col: 0 });
    }

    #[test]
    fn match_index_finds_the_landed_hit() {
        let l = lines(&["err one", "plain", "err again"]);
        let ms = all_matches(&l, "err");
        assert_eq!(match_index(&ms, Pos { row: 2, col: 0 }), Some(1));
        assert_eq!(match_index(&ms, Pos { row: 9, col: 9 }), None);
    }

    #[test]
    fn classify_search_keys() {
        let n = KeyModifiers::NONE;
        assert_eq!(
            classify_copy_key(KeyCode::Char('/'), n),
            CopyKey::SearchStart
        );
        assert_eq!(
            classify_copy_key(KeyCode::Char('?'), n),
            CopyKey::SearchStartBack,
            "the backward prompt has its own key — not an Ignore anymore"
        );
        assert_eq!(
            classify_copy_key(KeyCode::Char('n'), n),
            CopyKey::SearchNext
        );
        assert_eq!(
            classify_copy_key(KeyCode::Char('N'), n),
            CopyKey::SearchPrev
        );
    }

    // --- smart-case + the backward search (herdr #1230's contract) ---

    #[test]
    fn smart_case_matches_any_case_until_an_uppercase_makes_it_literal() {
        let l = lines(&["ERROR boom", "error quiet", "Error mid"]);
        // The verdict itself: lowercase (and caseless) needles ride
        // smart-case; any uppercase char makes the needle literal.
        assert!(smart_case("err"));
        assert!(smart_case("err 42!"));
        assert!(!smart_case("Err"));
        assert!(!smart_case("ERROR"));
        // A lowercase needle matches all three rows.
        assert_eq!(all_matches(&l, "err").len(), 3);
        // A longer lowercase needle keeps riding smart-case: "erro" is a
        // prefix of the word on every row.
        assert_eq!(all_matches(&l, "erro").len(), 3);
        // The literal needle lands only where the case is exact.
        assert_eq!(all_matches(&l, "Err"), vec![Pos { row: 2, col: 0 }]);
        assert_eq!(all_matches(&l, "ERROR"), vec![Pos { row: 0, col: 0 }]);
        // Caseless needles stay smart: a digit matches upper and lower.
        assert_eq!(all_matches(&lines(&["a1 A1"]), "1").len(), 2);
        // The empty needle matches nothing (unchanged), and positions stay
        // char-true on non-ASCII rows.
        assert!(all_matches(&l, "").is_empty());
        assert_eq!(
            all_matches(&lines(&["héllo→世界 err"]), "err"),
            vec![Pos { row: 0, col: 9 }]
        );
    }

    #[test]
    fn n_and_n_walk_mixed_case_with_a_lowercase_needle() {
        let l = lines(&["ERROR boom", "error quiet", "Error mid"]);
        let first = Pos { row: 0, col: 0 };
        // Smart `n`: from the upper-case row, strictly-after lands on the
        // lowercase row; wrap covers the whole mixed-case set.
        assert_eq!(find_next(&l, first, "err"), Some(Pos { row: 1, col: 0 }));
        assert_eq!(
            find_next(&l, Pos { row: 1, col: 0 }, "err"),
            Some(Pos { row: 2, col: 0 })
        );
        assert_eq!(find_next(&l, Pos { row: 2, col: 0 }, "err"), Some(first));
        // Smart `N` walks up through the same set.
        assert_eq!(find_prev(&l, Pos { row: 1, col: 0 }, "err"), Some(first));
        // The literal needle never leaves its exact-case row.
        assert_eq!(find_next(&l, first, "Err"), Some(Pos { row: 2, col: 0 }));
        // A single-match set wraps to itself (the family's own contract).
        assert_eq!(
            find_prev(&l, Pos { row: 2, col: 0 }, "Err"),
            Some(Pos { row: 2, col: 0 })
        );
    }

    // --- linewise `V` + all-match highlight ranges (wave 30) ---

    #[test]
    fn classify_capital_v_is_linewise() {
        assert_eq!(
            classify_copy_key(KeyCode::Char('V'), KeyModifiers::SHIFT),
            CopyKey::Linewise
        );
    }

    #[test]
    fn linewise_selection_covers_whole_lines_and_yanks_lines() {
        let l = lines(&["hello", "second line", "thi"]);
        // V anchors at the row's first column…
        let s0 = toggle_linewise(&st(0, 3));
        assert!(s0.linewise);
        assert_eq!(s0.anchor, Some(Pos { row: 0, col: 0 }));
        // …two rows down, the range spans whole lines…
        let s2 = apply_motion(&s0, &l, Motion::Down, 4, 150);
        let s3 = apply_motion(&s2, &l, Motion::Down, 4, 150);
        let (a, b) = visual_range(&s3, &l).expect("selection");
        assert_eq!((a.row, a.col), (0, 0));
        assert_eq!((b.row, b.col), (2, 2), "end row's last char");
        // …and `y` keeps lines as lines: trailing newline on the last row too.
        assert_eq!(text_to_copy(&s3, &l), "hello\nsecond line\nthi\n");
        assert_eq!(
            yankable(&s3, &l).as_deref(),
            Some("hello\nsecond line\nthi\n")
        );
        // `v` inside linewise drops to char-wise, keeps the anchor…
        let ch = toggle_anchor(&s3);
        assert!(!ch.linewise);
        assert_eq!(ch.anchor, s3.anchor);
        // …and `V` again leaves selection entirely.
        let off = toggle_linewise(&s3);
        assert!(!off.linewise);
        assert_eq!(off.anchor, None);
    }

    #[test]
    fn match_ranges_for_row_clamps_and_scopes_to_its_row() {
        let l = lines(&["err one", "ok", "err two"]);
        let ms = all_matches(&l, "err");
        assert_eq!(
            match_ranges_for_row(&ms, 3, 0),
            vec![(0, 3)],
            "row 0 hit at cols 0..3"
        );
        assert!(match_ranges_for_row(&ms, 3, 1).is_empty(), "no hit row");
        assert_eq!(match_ranges_for_row(&ms, 3, 2), vec![(0, 3)]);
        // Empty needle → no ranges (never highlight the whole screen).
        assert!(match_ranges_for_row(&all_matches(&l, ""), 0, 0).is_empty());
    }

    // --- selection ---

    #[test]
    fn v_toggles_anchor_and_selection_is_ordered_inclusive() {
        let l = lines(&["hello", "world"]);
        let s0 = st(0, 1);
        let s1 = toggle_anchor(&s0);
        assert_eq!(s1.anchor, Some(Pos { row: 0, col: 1 }));
        assert_eq!(
            selection_range(&s1),
            Some((Pos { row: 0, col: 1 }, Pos { row: 0, col: 1 }))
        );
        // move cursor BEFORE the anchor: still ordered (start, end).
        let s2 = apply_motion(&s1, &l, Motion::Left, 4, 150);
        assert_eq!(
            selection_range(&s2),
            Some((Pos { row: 0, col: 0 }, Pos { row: 0, col: 1 }))
        );
        // anchor-only (cursor == anchor) yanks that one cell.
        assert_eq!(text_to_copy(&s1, &l), "e");
        // drop selection.
        assert_eq!(toggle_anchor(&s1).anchor, None);
        assert_eq!(selection_range(&toggle_anchor(&s1)), None);
    }

    #[test]
    fn extend_seeds_anchor_then_grows() {
        let l = lines(&["abcd", "efgh"]);
        let s0 = st(0, 1);
        let s1 = extend(&s0, &l, Motion::Right, 4, 150);
        assert_eq!(s1.anchor, Some(Pos { row: 0, col: 1 }));
        assert_eq!(s1.cursor, Pos { row: 0, col: 2 });
        let s2 = extend(&s1, &l, Motion::Down, 4, 150);
        assert_eq!(s2.anchor, Some(Pos { row: 0, col: 1 })); // anchor kept
        assert_eq!(
            selection_range(&s2),
            Some((Pos { row: 0, col: 1 }, Pos { row: 1, col: 2 }))
        );
    }

    // --- text extraction ---

    #[test]
    fn text_to_copy_selection_multiline_and_partial() {
        let l = lines(&["hello world", "second line", "third"]);
        // no selection → whole current line.
        assert_eq!(text_to_copy(&st(1, 3), &l), "second line");
        // single-line partial, inclusive end.
        let s = CopyState {
            cursor: Pos { row: 0, col: 4 },
            anchor: Some(Pos { row: 0, col: 0 }),
            linewise: false,
        };
        assert_eq!(text_to_copy(&s, &l), "hello");
        // backwards selection ordered.
        let s = CopyState {
            cursor: Pos { row: 0, col: 0 },
            anchor: Some(Pos { row: 0, col: 4 }),
            linewise: false,
        };
        assert_eq!(text_to_copy(&s, &l), "hello");
        // multi-line: partial first/last rows, inner rows whole.
        let s = CopyState {
            cursor: Pos { row: 2, col: 2 },
            anchor: Some(Pos { row: 0, col: 6 }),
            linewise: false,
        };
        assert_eq!(text_to_copy(&s, &l), "world\nsecond line\nthi");
    }

    #[test]
    fn slicing_is_utf8_safe_and_clamped() {
        let s = "héllo→世界";
        assert_eq!(slice_chars(s, 0, 5), "héllo");
        assert_eq!(slice_chars(s, 5, 6), "→");
        assert_eq!(slice_chars(s, 6, 99), "世界");
        assert_eq!(slice_chars(s, 99, 100), "");
        assert_eq!(slice_chars(s, 3, 1), ""); // from > to → empty
        let l = lines(&["héllo→世界"]);
        assert_eq!(text_to_copy(&st(0, 8), &l), "héllo→世界");
    }

    // --- scrolling ---

    #[test]
    fn scroll_to_show_keeps_cursor_visible() {
        // 100 lines, 10 visible.
        // cursor inside window → unchanged.
        assert_eq!(scroll_to_show(5, 100, 10, 90), 5); // end=95,start=85; 90 inside
                                                       // cursor below window (scrolled up too far) → scroll down so it's at bottom.
        assert_eq!(scroll_to_show(50, 100, 10, 99), 0); // want end=100
                                                        // cursor above window → scroll up so it's at top.
        assert_eq!(scroll_to_show(0, 100, 10, 3), 87); // start=90 → want start=3
                                                       // clamped to max_scroll.
        assert_eq!(scroll_to_show(200, 100, 10, 5), 90);
        // short text → max_scroll 0.
        assert_eq!(scroll_to_show(3, 5, 10, 4), 0);
        // inner_h 0 treated as 1.
        assert_eq!(scroll_to_show(0, 10, 0, 9), 0);
    }

    // --- OSC52 / base64 ---

    #[test]
    fn base64_known_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
        assert_eq!(base64_encode(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64_encode("héllo".as_bytes()), "aMOpbGxv");
        assert_eq!(base64_encode(&[0, 255, 128]), "AP+A");
    }

    #[test]
    fn osc52_sequence_shape() {
        assert_eq!(osc52_sequence("hi"), "\x1b]52;c;aGk=\x07");
        assert_eq!(osc52_sequence(""), "\x1b]52;c;\x07");
    }

    // --- the reading grammar rides the REAL handler -----------------------

    /// herdr's twins through the actual key route: W rides the path whole,
    /// ctrl+d pages half, `}` lands on the next paragraph, Space anchors,
    /// Enter yanks the selection, q leaves WITHOUT copying.
    #[test]
    fn the_reading_grammar_rides_the_real_handler() {
        use crossterm::event::{KeyCode as K, KeyEvent as KE, KeyEventKind as KKind};
        let press = |ui: &mut crate::ui::Ui, board: &drover_core::Board, code, mods| {
            let mut k = KE::new(code, mods);
            k.kind = KKind::Press;
            crate::ui::handle_key(ui, board, k).unwrap();
        };
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.view = crate::ui::View::Screen;
        ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
            target: "ra:1.0".into(),
            pane_id: "%1".into(),
            session: "ra".into(),
            window: "1".into(),
            command: "bash".into(),
            dead: false,
        }];
        let board = ui.board.blocking_read().clone();
        // rows: 0 "one token", 1 "", 2 "path/x --flag", 3 "", 4 "last"
        // (before F2: the entry refuses an empty screen; the entry's read
        // keeps this frame — the fake has no answer for ra:1.0)
        ui.screen = "one token\n\npath/x --flag\n\nlast".into();
        ui.screen_h = 3;
        press(&mut ui, &board, K::F(2), KeyModifiers::NONE);
        assert!(ui.copy.is_some(), "F2 enters copy mode");
        // Copy mode opens on the LIVE BOTTOM row: g lifts the cursor to
        // the top first.
        press(&mut ui, &board, K::Char('g'), KeyModifiers::NONE);
        // W: the big word forward — "token" (the small W twin walks the
        // classes; the handler check rides the big family).
        press(&mut ui, &board, K::Char('W'), KeyModifiers::NONE);
        let mut cp = ui.copy.expect("copy mode alive");
        assert_eq!(cp.cursor, Pos { row: 0, col: 4 });
        // ctrl+d: half of the 3-row page = one row down.
        press(&mut ui, &board, K::Char('d'), KeyModifiers::CONTROL);
        cp = ui.copy.expect("copy mode alive");
        assert_eq!(cp.cursor.row, 1, "half a page, not a page");
        // }: the blank row's next paragraph = "path/x --flag".
        press(&mut ui, &board, K::Char('}'), KeyModifiers::NONE);
        cp = ui.copy.expect("copy mode alive");
        assert_eq!(cp.cursor, Pos { row: 2, col: 0 });
        // Space anchors; E rides the path to its end; Enter yanks it.
        press(&mut ui, &board, K::Char(' '), KeyModifiers::NONE);
        press(&mut ui, &board, K::Char('E'), KeyModifiers::NONE);
        cp = ui.copy.expect("copy mode alive");
        assert_eq!(cp.cursor, Pos { row: 2, col: 5 }, "the path rode whole");
        press(&mut ui, &board, K::Enter, KeyModifiers::NONE);
        assert!(ui.copy.is_none(), "Enter yanks and exits like y");
        assert_eq!(
            ui.clip, "path/x",
            "the anchored span copied whole (the cursor's cell rides)"
        );
        // q leaves WITHOUT copying: the clip keeps the old span.
        press(&mut ui, &board, K::F(2), KeyModifiers::NONE);
        press(&mut ui, &board, K::Char('q'), KeyModifiers::NONE);
        assert!(ui.copy.is_none(), "q leaves like esc");
        assert_eq!(ui.clip, "path/x", "a q exit yanks nothing");
    }
}
