//! The NEEDS YOU decision (0.5): which workflows just parked on a
//! human — one detector, two fronts. The console turns an edge into an
//! OSC 9/BEL byte pulse, the app turns one into a desktop
//! notification; both ride these words and this once-per-transition
//! policy (herdr `notification_policy` + backlog P1.3):
//!
//! - `needs_human` → `needs_human` is NOT an edge (a reason change
//!   while parked never re-notifies);
//! - leaving and re-entering IS (re-park is news — the deadline's
//!   loophole is for JOINs, the human hears about it again);
//! - the first snapshot seeds silently (history is not news — the
//!   operator who armed it knows).

use std::collections::HashMap;

/// id → last seen state string.
pub type SeenStates = HashMap<String, String>;

/// A workflow snapshot for transition diffing.
#[derive(Debug, Clone, Copy)]
pub struct WfSnapshot<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub state: &'a str,
}

/// A workflow that just entered `needs_human`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NeedsYou {
    pub id: String,
    pub name: String,
}

/// The words every needs-you mouth speaks — one sentence, one spelling
/// (the 925 lesson): the console toast, the console's byte pulse and the
/// app's desktop notification are three mouths of ONE announcement. The
/// sentence carries the hand — "\[2\] then n·y", the 975 law: the bell
/// says come back, the words say what to press, and the desktop words
/// outlive the 5-s toast (the notification center is where the hand is
/// worth most). The pulse used to re-spell a shorter sentence and lost
/// the pointer; now every mouth rides this builder.
pub fn needs_you_words(name: &str) -> String {
    format!("!! {name} needs you — [2] then n·y")
}

/// `state` is a parked-on-human `needs_human[...]` state.
pub fn is_needs_human_state(state: &str) -> bool {
    matches!(
        crate::workflow::WfState::parse(state),
        Some(crate::workflow::WfState::NeedsHuman { .. })
    )
}

/// NEEDS YOU **edge**: `cur` is `needs_human` and `prev` was not
/// (`None` = never seen). `needs_human` → `needs_human` is NOT an edge;
/// leaving and re-entering IS.
pub fn needs_you_edge(prev: Option<&str>, cur: &str) -> bool {
    is_needs_human_state(cur) && !prev.is_some_and(is_needs_human_state)
}

/// Needs-you transitions between `prev` (`None` = first snapshot: seed only,
/// history is not news) and `cur`, in `cur` order. Once per transition.
pub fn needs_you_transitions(prev: Option<&SeenStates>, cur: &[WfSnapshot]) -> Vec<NeedsYou> {
    let Some(prev) = prev else {
        return Vec::new();
    };
    cur.iter()
        .filter(|w| needs_you_edge(prev.get(w.id).map(String::as_str), w.state))
        .map(|w| NeedsYou {
            id: w.id.to_string(),
            name: w.name.to_string(),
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
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect()
    }

    #[test]
    fn needs_you_words_carry_the_hand_not_just_the_fact() {
        // The 975 family law: the bell says COME BACK, the words say WHAT
        // TO PRESS. The needs-you sentence is the family's pattern-bearer —
        // the toast has spoken "[2] then n·y" since P1.3; the pulse used to
        // re-spell a shorter sentence and lost the hand (wave 978: one
        // builder, every mouth). The exact spelling is the contract — a
        // "better" paraphrase would break the one-spelling rule.
        let words = needs_you_words("w978a");
        assert_eq!(words, "!! w978a needs you — [2] then n·y");
        assert!(words.contains("[2] then n·y"), "the hand rides: {words}");
        assert!(words.contains("w978a"), "the name rides: {words}");
    }

    #[test]
    fn is_needs_human_state_variants() {
        assert!(is_needs_human_state("needs_human"));
        assert!(is_needs_human_state("needs_human:gate"));
        assert!(!is_needs_human_state("armed"));
        assert!(!is_needs_human_state("approved"));
        assert!(!is_needs_human_state("fired"));
        assert!(!is_needs_human_state("ended:done"));
        assert!(!is_needs_human_state("nonsense"));
    }

    #[test]
    fn edge_fires_on_transition_into_needs_human() {
        assert!(needs_you_edge(Some("armed"), "needs_human"));
        assert!(needs_you_edge(Some("approved"), "needs_human:gate"));
        assert!(needs_you_edge(Some("fired"), "needs_human"));
        assert!(needs_you_edge(None, "needs_human")); // new to us, parked
    }

    #[test]
    fn no_edge_when_already_parked_or_leaving() {
        // once per transition: reason change while parked is NOT re-notify
        assert!(!needs_you_edge(Some("needs_human"), "needs_human"));
        assert!(!needs_you_edge(Some("needs_human:a"), "needs_human:b"));
        assert!(!needs_you_edge(Some("needs_human"), "approved"));
        assert!(!needs_you_edge(Some("needs_human"), "fired"));
        assert!(!needs_you_edge(Some("armed"), "fired"));
        assert!(!needs_you_edge(None, "armed"));
    }

    #[test]
    fn re_entering_needs_human_is_a_new_transition() {
        let prev = seen(&[("w1", "needs_human")]);
        let mid = seen(&[("w1", "approved")]);
        let cur = [snap("w1", "w", "needs_human")];
        // prev parked → not an edge
        assert!(needs_you_transitions(Some(&prev), &cur).is_empty());
        // prev approved → edge
        assert_eq!(needs_you_transitions(Some(&mid), &cur).len(), 1);
    }

    #[test]
    fn first_snapshot_seeds_no_notifications() {
        let cur = [snap("w1", "w", "needs_human")];
        assert!(needs_you_transitions(None, &cur).is_empty());
    }

    #[test]
    fn transitions_diff_prev_snapshot() {
        let prev = seen(&[
            ("a", "armed"),
            ("b", "needs_human"),
            ("c", "fired"),
            ("d", "needs_human:gate"),
        ]);
        let cur = [
            snap("a", "alpha", "needs_human"), // edge: armed → needs_human
            snap("b", "beta", "needs_human"),  // already parked
            snap("c", "gamma", "needs_human"), // edge: fired → needs_human
            snap("d", "delta", "needs_human:timeout"), // parked, reason change
            snap("e", "eps", "needs_human"),   // edge: new + parked
        ];
        let edges = needs_you_transitions(Some(&prev), &cur);
        let names: Vec<&str> = edges.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, vec!["alpha", "gamma", "eps"]);
    }

    #[test]
    fn vanished_workflows_are_not_edges() {
        let prev = seen(&[("a", "needs_human")]);
        assert!(needs_you_transitions(Some(&prev), &[]).is_empty());
    }
}
