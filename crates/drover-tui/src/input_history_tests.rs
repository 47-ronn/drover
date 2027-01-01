//! Pins for the compose line's sent-line history (the pure layer in
//! `input_history.rs`): push semantics, the readline walk and its stash,
//! the cap, and the honest `None`s that leave the shown line untouched.
#![cfg(test)]

use crate::input_history::{InputHistory, HISTORY_CAP};

#[test]
fn a_sent_line_enters_the_ring_and_consecutive_sends_dedup() {
    let mut h = InputHistory::default();
    h.push("echo ONE");
    h.push("echo TWO");
    h.push("echo TWO"); // resent — no duplicate
    assert_eq!(h.ring_len_for_test(), 2, "consecutive duplicate not stored");
    h.push(""); // empty sends never enter
    assert_eq!(h.ring_len_for_test(), 2);
    h.push("echo ONE"); // non-consecutive repeat is kept (bash semantics)
    assert_eq!(h.ring_len_for_test(), 3);
}

#[test]
fn the_walk_recalls_older_then_returns_and_the_draft_comes_back() {
    let mut h = InputHistory::default();
    h.push("echo OLD");
    h.push("echo NEW");
    // First ↑ parks the draft and recalls the newest sent line.
    let first = h.older("echo DRAFT").expect("the newest entry is recalled");
    assert_eq!(first, "echo NEW");
    // Second ↑ goes to the oldest.
    let second = h.older(&first).expect("the older entry is recalled");
    assert_eq!(second, "echo OLD");
    // ↓ comes back to the newest…
    let back = h.newer().expect("the newer entry returns");
    assert_eq!(back, "echo NEW");
    // …and ↓ past the newest hands the draft back, ending the walk.
    let restored = h.newer().expect("the stash restores the draft");
    assert_eq!(restored, "echo DRAFT");
    // The walk is over: ↓ again is the 852 no-op (None).
    assert!(h.newer().is_none(), "the walk ended at the live line");
}

#[test]
fn the_up_arrow_stops_at_the_oldest_and_keeps_the_walk() {
    let mut h = InputHistory::default();
    h.push("echo ONLY");
    let first = h.older("draft").expect("the single entry is recalled");
    assert_eq!(first, "echo ONLY");
    assert!(h.older(&first).is_none(), "nothing older than the oldest");
    // The walk is still alive: ↓ hands the draft back.
    assert_eq!(h.newer().as_deref(), Some("draft"));
}

#[test]
fn an_empty_history_leaves_the_draft_alone() {
    let mut h = InputHistory::default();
    assert!(
        h.older("echo DRAFT").is_none(),
        "no sent lines — nothing to recall"
    );
    assert!(h.newer().is_none(), "no walk without history");
}

#[test]
fn a_send_ends_the_walk_and_drops_the_stash() {
    let mut h = InputHistory::default();
    h.push("echo ONE");
    h.older("echo DRAFT").expect("the walk starts");
    // The operator sends the recalled line (or any other): the walk is
    // over — the interrupted draft is not coming back.
    h.push("echo ONE");
    assert!(h.newer().is_none(), "the send ended the walk");
}

#[test]
fn the_ring_caps_at_the_cap_oldest_first_out() {
    let mut h = InputHistory::default();
    for i in 0..(HISTORY_CAP + 10) {
        h.push(&format!("line-{i}"));
    }
    assert_eq!(h.ring_len_for_test(), HISTORY_CAP);
    assert_eq!(
        h.ring_front_for_test(),
        Some("line-10".to_string()),
        "the oldest lines fell off the front"
    );
    // The walk reads the kept window: the newest is recallable.
    assert_eq!(h.older("draft").as_deref(), Some("line-109"));
}

// --- ctrl+r: the ring's reverse search (readline's other verb) -----------

#[test]
fn the_search_refuses_to_arm_on_an_empty_ring() {
    let mut h = InputHistory::default();
    assert!(
        !h.search_open(),
        "an empty ring arms nothing — the caller says words instead (the 841 law)"
    );
    assert!(!h.searching());
    // One line sent, the verb arms.
    h.push("echo ONE");
    assert!(h.search_open());
    assert!(h.searching());
}

#[test]
fn the_search_opens_on_the_newest_line_and_narrows_live() {
    let mut h = InputHistory::default();
    h.push("echo HISTORY-ALPHA");
    h.push("echo HISTORY-BETA");
    h.push("cargo test --workspace");
    h.search_open();
    // An empty needle matches everything: the newest line is the candidate.
    let view = h.search_state().expect("the search is open");
    assert_eq!(view.candidate.as_deref(), Some("cargo test --workspace"));
    assert_eq!(view.counter, Some((1, 3)), "the newest match is 1 of 3");
    // The needle narrows live: the newest match of the narrowed set.
    h.search_type('b');
    h.search_type('e');
    h.search_type('t');
    h.search_type('a');
    let view = h.search_state().expect("the search is open");
    assert_eq!(view.candidate.as_deref(), Some("echo HISTORY-BETA"));
    assert_eq!(
        view.counter,
        Some((1, 1)),
        "beta matches only the BETA line"
    );
}

#[test]
fn ctrl_r_again_walks_to_older_matches() {
    let mut h = InputHistory::default();
    h.push("echo ALPHA one");
    h.push("echo BETA two");
    h.push("echo ALPHA three");
    h.search_open();
    h.search_type('a');
    h.search_type('l');
    h.search_type('p');
    // "alpha" matches the newest ALPHA and the oldest one.
    let view = h.search_state().expect("the search is open");
    assert_eq!(view.candidate.as_deref(), Some("echo ALPHA three"));
    assert_eq!(view.counter, Some((1, 2)));
    // Another ctrl+r walks UP the ring — the older match, the counter says so.
    h.search_older();
    let view = h.search_state().expect("the search is open");
    assert_eq!(view.candidate.as_deref(), Some("echo ALPHA one"));
    assert_eq!(view.counter, Some((2, 2)));
    // Past the oldest match: no wrap, no move — the shown match stands.
    h.search_older();
    let view = h.search_state().expect("the search is open");
    assert_eq!(view.candidate.as_deref(), Some("echo ALPHA one"));
    assert_eq!(view.counter, Some((2, 2)));
}

#[test]
fn a_needle_with_no_match_says_so_and_the_next_older_starts_fresh() {
    let mut h = InputHistory::default();
    h.push("echo ONE");
    h.push("echo TWO");
    h.search_open();
    h.search_type('z');
    let view = h.search_state().expect("the search is open");
    assert_eq!(view.candidate, None, "no match is the honest None");
    assert_eq!(view.counter, None);
    // ctrl+r over a no-match searches the whole ring again — the needle
    // still matches nothing, the state stays honest.
    h.search_older();
    let view = h.search_state().expect("the search is open");
    assert_eq!(view.candidate, None);
    // Backspace back to a matching needle: the newest match returns.
    h.search_backspace();
    let view = h.search_state().expect("the search is open");
    assert_eq!(view.candidate.as_deref(), Some("echo TWO"));
    assert_eq!(view.counter, Some((1, 2)));
}

#[test]
fn a_lowercase_needle_folds_until_an_uppercase_makes_it_literal() {
    let mut h = InputHistory::default();
    h.push("echo ERROR-UPPER");
    h.push("echo error-lower");
    h.search_open();
    h.search_type('e');
    h.search_type('r');
    h.search_type('r');
    // smart-case: the lowercase needle matches any case, newest first.
    let view = h.search_state().expect("the search is open");
    assert_eq!(view.candidate.as_deref(), Some("echo error-lower"));
    assert_eq!(view.counter, Some((1, 2)));
    // One uppercase char makes the needle literal: only ERROR-UPPER.
    for _ in 0..3 {
        h.search_backspace();
    }
    for c in "ERR".chars() {
        h.search_type(c);
    }
    let view = h.search_state().expect("the search is open");
    assert_eq!(view.candidate.as_deref(), Some("echo ERROR-UPPER"));
    assert_eq!(view.counter, Some((1, 1)), "the lowercase line is out");
}

#[test]
fn the_accept_lands_the_line_and_the_walk_continues_from_it() {
    let mut h = InputHistory::default();
    h.push("echo OLDEST");
    h.push("echo MIDDLE");
    h.push("echo NEWEST");
    h.search_open();
    h.search_type('m');
    h.search_type('i');
    let line = h.search_take().expect("the needle matches MIDDLE");
    assert_eq!(line, "echo MIDDLE");
    assert!(!h.searching(), "the accept closed the search");
    // The walk re-anchored on the accepted line: ↑ continues older from
    // there, ↓ comes back, and the stash is gone (the accept replaced the
    // draft — a deliberate press, never a silent loss).
    let up = h.older(&line).expect("the walk continues from the accept");
    assert_eq!(up, "echo OLDEST");
    assert!(
        h.stash_is_none_for_test(),
        "the draft was replaced by the accept"
    );
    let down = h.newer().expect("↓ comes back to the accepted line");
    assert_eq!(down, "echo MIDDLE");
    let down2 = h.newer().expect("the walk continues to the newest");
    assert_eq!(down2, "echo NEWEST");
    assert!(
        h.newer().is_none(),
        "↓ past the newest with no stash ends the walk"
    );
}

#[test]
fn an_accept_with_no_match_leaves_the_search_open() {
    let mut h = InputHistory::default();
    h.push("echo ONE");
    h.search_open();
    h.search_type('z');
    assert!(h.search_take().is_none(), "nothing to accept");
    assert!(h.searching(), "readline keeps searching on a failed accept");
    // And the abort still ends it cleanly.
    h.search_abort();
    assert!(!h.searching());
}

#[test]
fn the_abort_leaves_the_walk_and_the_draft_exactly_as_they_were() {
    let mut h = InputHistory::default();
    h.push("echo ONE");
    h.push("echo TWO");
    // A walk in progress: the draft is stashed, the shown line is TWO.
    let shown = h.older("echo DRAFT").expect("the walk starts");
    assert_eq!(shown, "echo TWO");
    // ctrl+r arms the search; esc aborts it.
    h.search_open();
    h.search_type('t');
    h.search_abort();
    assert!(!h.searching());
    // The walk state is untouched: ↓ hands the stashed draft back, ↓ past
    // the newest ends the walk.
    let draft = h.newer().expect("the stash survived the search");
    assert_eq!(draft, "echo DRAFT");
    assert!(h.newer().is_none(), "the walk ended with the draft");
}

#[test]
fn a_cyrillic_needle_types_and_matches_multibyte_lines() {
    let mut h = InputHistory::default();
    h.push("echo ПРИВЕТ");
    h.push("echo сборка");
    h.search_open();
    // Letters push and pop WHOLE chars — a byte-boundary pop would panic
    // or match garbage on a Cyrillic needle.
    for c in "сбо".chars() {
        h.search_type(c);
    }
    let view = h.search_state().expect("the search is open");
    assert_eq!(view.candidate.as_deref(), Some("echo сборка"));
    for _ in 0.."сборк".chars().count() {
        h.search_backspace();
    }
    for c in "прив".chars() {
        h.search_type(c);
    }
    let view = h.search_state().expect("the search is open");
    assert_eq!(view.candidate.as_deref(), Some("echo ПРИВЕТ"));
    assert_eq!(view.counter, Some((1, 1)));
}

#[test]
fn a_paste_into_the_needle_narrows_like_typing() {
    let mut h = InputHistory::default();
    h.push("echo HISTORY-ALPHA");
    h.push("echo HISTORY-BETA");
    h.search_open();
    h.search_insert("alpha");
    let view = h.search_state().expect("the search is open");
    assert_eq!(view.candidate.as_deref(), Some("echo HISTORY-ALPHA"));
    assert_eq!(view.counter, Some((1, 1)));
}
