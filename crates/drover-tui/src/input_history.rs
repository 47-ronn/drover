//! The compose line's sent-line history — readline semantics for the
//! agent's keyboard. Every line the operator actually sent (compose ⏎)
//! enters a small session ring; with text in the line, ↑/↓ walk it:
//! ↑ recalls the older entry, ↓ comes back, and ↓ past the newest entry
//! restores the draft that was interrupted — the readline stash, so a
//! draft is never silently lost (the 852 contract keeps its other half:
//! no fleet switch ever happens under a draft — the walk only edits the
//! line, the aimed agent stays).
//!
//! The EMPTY line keeps its fleet verbs (↑/↓ pick the agent — the
//! documented navigation); the walk only arms itself on a typed line,
//! which is also why the stash can never be empty. Beyond the walk the
//! ring speaks readline's other verb: **ctrl+r reverse-searches the ring**
//! (`search_*` family) — the needle narrows live, another ctrl+r walks
//! older matches, ⏎ recalls the match into the line, esc aborts with the
//! draft intact. This module is the PURE layer — no UI, no keys; routing
//! lives in `ui.rs` next to the other screen-view arms, tests pin every
//! walk boundary in `input_history_tests.rs`.

use std::collections::VecDeque;

/// Sent lines kept for recall. A session ring — the console is
/// long-lived, the store stays out of it (no schema churn for muscle
/// memory).
pub(crate) const HISTORY_CAP: usize = 100;

/// The newest line matching the needle (a reverse search starts at the
/// newest entry and walks up — readline's direction). An empty needle
/// matches everything, so the search opens showing the newest line.
fn newest_match(ring: &VecDeque<String>, needle: &str) -> Option<usize> {
    ring.iter()
        .enumerate()
        .rev()
        .find(|(_, line)| needle_matches(line, needle))
        .map(|(i, _)| i)
}

/// The next match strictly BELOW `below` (an older entry); the whole ring
/// when `below` covers it — a repeat ctrl+r with no match yet searches
/// like the first one.
fn older_match(ring: &VecDeque<String>, needle: &str, below: usize) -> Option<usize> {
    ring.iter()
        .enumerate()
        .take(below)
        .rev()
        .find(|(_, line)| needle_matches(line, needle))
        .map(|(i, _)| i)
}

/// The open search's row words: the needle as typed, the candidate line
/// ⏎ would recall (`None` = no match — the honest word, never a stale
/// one), and the match's place among the matches, newest-first (`1 of 3`
/// — the filter-counter grammar the other searches speak).
pub(crate) struct SearchView {
    pub needle: String,
    pub candidate: Option<String>,
    pub counter: Option<(usize, usize)>,
}

#[derive(Default)]
pub(crate) struct InputHistory {
    /// Sent lines, oldest first (newest = back).
    ring: VecDeque<String>,
    /// Position while walking: `Some(i)` = the line shown is `ring[i]`;
    /// `None` = the live line (no walk in progress).
    pos: Option<usize>,
    /// The interrupted draft, parked on the first ↑ and handed back by ↓
    /// past the newest entry (readline's "current line").
    stash: Option<String>,
    /// The open reverse-search (ctrl+r), if any: the needle and the ring
    /// index of the match it currently shows. Nothing here edits the live
    /// line — only ⏎ (the accept) does.
    search: Option<Search>,
}

/// The open search's own state (readline's `reverse-i-search`).
#[derive(Default)]
pub(crate) struct Search {
    needle: String,
    /// The ring index the search currently shows; `None` = no line
    /// matches the needle (the honest `no match` word, never a stale one).
    found: Option<usize>,
}

/// Whether a lowercase needle folds (smart-case — one uppercase char
/// makes the search literal, the copy-mode law). Needles are short; the
/// fold compares whole lowercase forms.
fn needle_matches(line: &str, needle: &str) -> bool {
    if crate::copy_mode::smart_case(needle) {
        line.to_lowercase().contains(&needle.to_lowercase())
    } else {
        line.contains(needle)
    }
}

impl InputHistory {
    /// A line was SENT: it enters the ring, any walk is over. An empty
    /// line never enters (nothing to recall); a line identical to the
    /// newest one doesn't duplicate (resending the recalled line twice).
    pub fn push(&mut self, line: &str) {
        self.end_walk();
        if line.is_empty() {
            return;
        }
        if self.ring.back().is_some_and(|last| last == line) {
            return;
        }
        if self.ring.len() >= HISTORY_CAP {
            self.ring.pop_front();
        }
        self.ring.push_back(line.to_string());
    }

    /// ↑ with text: the older entry, replacing the shown line. The first
    /// step parks the draft in the stash. `None` = nothing older (empty
    /// history or already at the oldest) — the shown line is untouched.
    pub fn older(&mut self, live: &str) -> Option<String> {
        if self.ring.is_empty() {
            return None;
        }
        let pos = match self.pos {
            None => {
                self.stash = Some(live.to_string());
                self.ring.len() - 1
            }
            Some(0) => return None,
            Some(p) => p - 1,
        };
        self.pos = Some(pos);
        self.ring.get(pos).cloned()
    }

    /// ↓ with text: the newer entry; past the newest the stash comes back
    /// and the walk ends. `None` = no walk in progress (the arrow keeps
    /// its 852 no-op) or nothing newer.
    pub fn newer(&mut self) -> Option<String> {
        let p = self.pos?;
        if p + 1 >= self.ring.len() {
            let stashed = self.stash.take();
            self.pos = None;
            return stashed;
        }
        self.pos = Some(p + 1);
        self.ring.get(p + 1).cloned()
    }

    /// The walk is over (a send, an esc-clear): the stash dies with it —
    /// the draft was abandoned the moment a different line went out.
    pub fn end_walk(&mut self) {
        self.pos = None;
        self.stash = None;
    }

    /// ctrl+r: arm the reverse search over the ring. `false` = the ring is
    /// empty — nothing to read, and the caller refuses in words (the 841
    /// law: a verb that cannot act never eats the press silently).
    pub fn search_open(&mut self) -> bool {
        if self.ring.is_empty() {
            return false;
        }
        self.search = Some(Search {
            needle: String::new(),
            found: newest_match(&self.ring, ""),
        });
        true
    }

    /// A letter joined the needle — the search re-runs live (readline's
    /// narrowing).
    pub fn search_type(&mut self, c: char) {
        if let Some(s) = self.search.as_mut() {
            s.needle.push(c);
            s.found = newest_match(&self.ring, &s.needle);
        }
    }

    /// Backspace over the needle — the last char leaves (a `String::pop`
    /// pops a whole char, so a Cyrillic needle stays a line of letters,
    /// never bytes) and the search re-runs. Empty needle: an honest
    /// no-op, the shown match stands.
    pub fn search_backspace(&mut self) {
        if let Some(s) = self.search.as_mut() {
            s.needle.pop();
            s.found = newest_match(&self.ring, &s.needle);
        }
    }

    /// A pasted chunk joined the needle (one line — the caller folds it,
    /// the same fold a compose paste takes).
    pub fn search_insert(&mut self, text: &str) {
        if let Some(s) = self.search.as_mut() {
            s.needle.push_str(text);
            s.found = newest_match(&self.ring, &s.needle);
        }
    }

    /// ctrl+r again: the next OLDER match of the same needle. No match is
    /// shown yet — it searches like the first one (the newest match). Past
    /// the oldest match nothing moves: readline beeps and stays, the shown
    /// match stands (a flicker to `no match` would be a lie about the
    /// needle — it still matches what is shown).
    pub fn search_older(&mut self) {
        let (needle, below) = match self.search.as_ref() {
            Some(s) => (s.needle.clone(), s.found.unwrap_or(self.ring.len())),
            None => return,
        };
        let found = match older_match(&self.ring, &needle, below) {
            Some(i) => Some(i),
            None => self.search.as_ref().and_then(|s| s.found),
        };
        if let Some(s) = self.search.as_mut() {
            s.found = found;
        }
    }

    /// ⏎ over the open search: the shown match lands in the line and the
    /// walk re-anchors on it (↑ continues older from there). The draft is
    /// replaced — readline's accept, a deliberate press over the match the
    /// row was showing (never a silent loss). `None` = no match under the
    /// needle: the caller says words and the search stays open (readline
    /// keeps searching on a failed accept).
    pub fn search_take(&mut self) -> Option<String> {
        let idx = self.search.as_ref()?.found?;
        let line = self.ring.get(idx)?.clone();
        self.pos = Some(idx);
        self.stash = None;
        self.search = None;
        Some(line)
    }

    /// The search is over without an accept (esc, or a chord that leaves
    /// it): the search state dies, the walk and the live line stand
    /// exactly as they were at the moment of arming.
    pub fn search_abort(&mut self) {
        self.search = None;
    }

    /// Whether the reverse search is open (the row paints its words, the
    /// keys route to the needle).
    pub fn searching(&self) -> bool {
        self.search.is_some()
    }

    /// The open search's row words, or `None` when it is closed.
    pub fn search_state(&self) -> Option<SearchView> {
        let s = self.search.as_ref()?;
        let candidate = s.found.and_then(|i| self.ring.get(i).cloned());
        let counter = s.found.map(|idx| {
            let mut ordinal = 0;
            let mut total = 0;
            for (i, line) in self.ring.iter().enumerate().rev() {
                if needle_matches(line, &s.needle) {
                    total += 1;
                    if i == idx {
                        ordinal = total;
                    }
                }
            }
            (ordinal, total)
        });
        Some(SearchView {
            needle: s.needle.clone(),
            candidate,
            counter,
        })
    }

    /// Whether anything is recallable — the footer advertises `↑↓ history`
    /// only when it is (the 838 class: never advertise a verb that
    /// swallows).
    pub fn is_empty(&self) -> bool {
        self.ring.is_empty()
    }

    /// Restore a saved ring (the place file, wave 1153): the lines come
    /// oldest first, and only the last [`HISTORY_CAP`] survive — the cap
    /// is the contract, the newest entries are the muscle memory.
    pub fn extend<I: IntoIterator<Item = String>>(&mut self, lines: I) {
        let mut v: Vec<String> = lines.into_iter().collect();
        if v.len() > HISTORY_CAP {
            v.drain(..v.len() - HISTORY_CAP);
        }
        self.ring.extend(v);
    }

    /// The ring's snapshot (oldest first) — the place file's `lines`.
    pub fn lines(&self) -> Vec<String> {
        self.ring.iter().cloned().collect()
    }
}

#[cfg(test)]
impl InputHistory {
    /// The pins read the ring's size and front directly — one honest
    /// accessor pair instead of five `older` gymnastics.
    pub(crate) fn ring_len_for_test(&self) -> usize {
        self.ring.len()
    }

    pub(crate) fn ring_front_for_test(&self) -> Option<String> {
        self.ring.front().cloned()
    }

    pub(crate) fn stash_is_none_for_test(&self) -> bool {
        self.stash.is_none()
    }
}
