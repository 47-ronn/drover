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
//! which is also why the stash can never be empty. This module is the
//! PURE layer — no UI, no keys; routing lives in `ui.rs` next to the
//! other screen-view arms, tests pin every walk boundary in
//! `input_history_tests.rs`.

use std::collections::VecDeque;

/// Sent lines kept for recall. A session ring — the console is
/// long-lived, the store stays out of it (no schema churn for muscle
/// memory).
pub(crate) const HISTORY_CAP: usize = 100;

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
}
