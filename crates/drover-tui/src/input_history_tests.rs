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
