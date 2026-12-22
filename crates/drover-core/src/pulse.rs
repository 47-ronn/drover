//! The break-ending pulse (wave 1347): which workflows just ended into a
//! break (`failed` / `exhausted` / `blocked` / `stalled`) — the second
//! detector of the pulse family (needs-you is the first,
//! [`crate::needs_you`]). One detector, two fronts: the console rings an
//! edge with the same OSC 9/BEL family it uses for needs-you, the app
//! raises a desktop notification; both ride this once-per-transition
//! policy (the 974 family law — the loop broke while the operator was
//! elsewhere, and the toast fades):
//!
//! - a transition into a break ending IS news; a re-ending into another
//!   break (`ended:cancelled` → `ended:failed`, the engine's
//!   newest-wins race) speaks again;
//! - `done` / `cancelled` / `no-op` never ring — forward progress, or a
//!   verdict a human already spoke ([`crate::workflow::Ending::is_break`]
//!   is the machine verdict, the 974 law);
//! - the first snapshot seeds silently (history is not news — the
//!   operator who armed it knows);
//! - a row that arrives ALREADY broken after the seed is the unseen arm
//!   (armed and died before the board saw it — the 1188 truth table):
//!   news, and the words say so.

use crate::needs_you::{SeenStates, WfSnapshot};

/// A workflow that just ended into a break.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Break {
    pub id: String,
    pub name: String,
    /// The ending word (`failed` / `exhausted` / `blocked` / `stalled`).
    pub ending: String,
    /// The row was never seen alive by this front: it arrived already
    /// broken (the unseen arm — the words say so).
    pub unseen: bool,
}

/// The break ending of a state string, if there is one. `None` for
/// every other state — forward progress, human verdicts and non-terminal
/// states are not pulse material.
#[must_use]
pub fn break_ending_of(state: &str) -> Option<&'static str> {
    match crate::workflow::WfState::parse(state) {
        Some(crate::workflow::WfState::Ended { ending }) if ending.is_break() => {
            Some(ending.as_str())
        }
        _ => None,
    }
}

/// Break-ending transitions between `prev` (`None` = first snapshot:
/// seed only, history is not news) and `cur`, in `cur` order. Once per
/// transition.
#[must_use]
pub fn break_transitions(prev: Option<&SeenStates>, cur: &[WfSnapshot]) -> Vec<Break> {
    let Some(prev) = prev else {
        return Vec::new();
    };
    cur.iter()
        .filter_map(|w| {
            let ending = break_ending_of(w.state)?;
            let unseen = !prev.contains_key(w.id);
            if !unseen && prev.get(w.id).map(String::as_str) == Some(w.state) {
                return None; // same state, no edge
            }
            Some(Break {
                id: w.id.to_string(),
                name: w.name.to_string(),
                ending: ending.to_string(),
                unseen,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap<'a>(id: &'a str, name: &'a str, state: &'a str) -> WfSnapshot<'a> {
        WfSnapshot { id, name, state }
    }

    fn seen(pairs: &[(&str, &str)]) -> SeenStates {
        pairs
            .iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect()
    }

    #[test]
    fn the_first_snapshot_seeds_silently() {
        // History is not news: a front that joins sees the room as it is.
        let cur = [snap("a", "wf", "ended:failed"), snap("b", "wf2", "fired")];
        assert!(break_transitions(None, &cur).is_empty());
    }

    #[test]
    fn a_transition_into_a_break_is_news() {
        let prev = seen(&[("a", "verifying")]);
        let cur = [snap("a", "wloop", "ended:exhausted")];
        let want = vec![Break {
            id: "a".into(),
            name: "wloop".into(),
            ending: "exhausted".into(),
            unseen: false,
        }];
        assert_eq!(break_transitions(Some(&prev), &cur), want);
    }

    #[test]
    fn the_unseen_arm_speaks_its_own_kind() {
        // Armed and died before the board saw it: a row new to this front
        // that arrives already broken is news (the 1188 truth table).
        let prev = seen(&[("b", "fired")]);
        let cur = [
            snap("b", "alive", "running"),
            snap("new", "wdied", "ended:failed"),
        ];
        let got = break_transitions(Some(&prev), &cur);
        assert_eq!(got.len(), 1, "the alive row and the done row stay silent");
        assert!(got[0].unseen, "the arrival is the unseen arm");
        assert_eq!(got[0].ending, "failed");
    }

    #[test]
    fn forward_and_human_never() {
        // done is forward progress, cancelled is a verdict a human spoke,
        // verifying/fired are the run alive — no pulse (the 974 law).
        let prev = seen(&[("a", "fired"), ("b", "fired"), ("c", "verifying")]);
        let cur = [
            snap("a", "wdone", "ended:done"),
            snap("b", "wcxl", "ended:cancelled"),
            snap("c", "wrun", "running"),
        ];
        assert!(break_transitions(Some(&prev), &cur).is_empty());
    }

    #[test]
    fn the_same_break_never_repeats_but_a_re_ending_speaks_again() {
        // Once per transition: the same state is silence beat after beat;
        // the newest-wins race into a different ending is news again.
        let prev = seen(&[("a", "ended:failed")]);
        let cur = [snap("a", "wf", "ended:failed")];
        assert!(break_transitions(Some(&prev), &cur).is_empty());
        let prev = seen(&[("a", "ended:cancelled")]);
        let cur = [snap("a", "wf", "ended:failed")];
        let got = break_transitions(Some(&prev), &cur);
        assert_eq!(got.len(), 1, "a re-ending speaks again");
        assert!(!got[0].unseen);
    }

    #[test]
    fn every_machine_break_is_the_detectors_verdict() {
        // The detector's vocabulary IS the machine's verdict table: each
        // break ending rides through, and the 1188 unseen arm fires for
        // whichever it is.
        for ending in ["failed", "exhausted", "blocked", "stalled"] {
            let state = format!("ended:{ending}");
            let cur = [snap("a", "wf", state.as_str())];
            let got = break_transitions(Some(&seen(&[])), &cur);
            assert_eq!(got.len(), 1, "{ending} rings");
            assert_eq!(got[0].ending, ending);
            assert!(got[0].unseen);
            assert!(break_ending_of(&state).is_some(), "{ending} is a break");
        }
        for calm in ["done", "cancelled", "no-op"] {
            let state = format!("ended:{calm}");
            let cur = [snap("a", "wf", state.as_str())];
            assert!(break_transitions(Some(&seen(&[])), &cur).is_empty());
            assert!(break_ending_of(&state).is_none(), "{calm} is not a break");
        }
    }

    #[test]
    fn the_no_op_reservation_never_rings() {
        // no-op is reserved (the README: no engine path ends with it
        // today) — and the detector keeps it out of the pulse regardless.
        let cur = [snap("a", "wf", "ended:no-op")];
        assert!(break_transitions(Some(&seen(&[])), &cur).is_empty());
    }
}
