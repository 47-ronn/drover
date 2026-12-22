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

// === the room's word about OUR board: self-tags on the roster (1287) =====

/// The prefix that marks a roster tag as THIS console's live-board word:
/// a send-only peer announcing its own parked workflows to the room. Tags
/// ride `AgentInfo::tags` — the roster's free-form self-description — and
/// the relay re-broadcasts the whole info on every UpdateAgent, so another
/// console in the room learns "needs you lives THERE" with zero protocol
/// changes (the `drover:` prefix keeps this vocabulary apart from hosts'
/// capability tags, which never parse as ours).
pub const CONSOLE_TAG_PREFIX: &str = "drover:";

/// How many parked workflows ride the announce next to the count — the
/// rest speak through the count alone.
pub const PARKED_TAGS_CAP: usize = 3;

/// One parked workflow as the tags carry it: (id8, name).
pub type ParkedWf = (String, String);

/// The name as the tags carry it — one CLEAN line (the §5 ANSI law on the
/// room's carrier, wave 1290; generalized to [`crate::workflow::clean_line`]
/// in 1291 when the roster's identity joined the law): a store name
/// predating the 1290 spine could hold control bytes, and a tag renders as
/// a span on every peer console's board — bytes to the terminal, not text.
/// The id8 and the count are foreign words and never pass through here.
#[must_use]
pub fn clean_tag_name(name: &str) -> String {
    crate::workflow::clean_line(name)
}

/// The tags announcing this console's needs-you board: none when nothing
/// parks (absence IS the zero — an announce with `[]` only ever fires to
/// CLEAR a previous word), else the count tag plus up to
/// [`PARKED_TAGS_CAP`] parked rows `drover:parked=<id8> <name>` (the name
/// clipped to 40 chars — the task_label law: a long name must not bloat
/// every roster broadcast in the room).
#[must_use]
pub fn needs_you_tags(parked: &[ParkedWf]) -> Vec<String> {
    if parked.is_empty() {
        return Vec::new();
    }
    let mut tags = vec![format!("{CONSOLE_TAG_PREFIX}needs-you={}", parked.len())];
    tags.extend(parked.iter().take(PARKED_TAGS_CAP).map(|(id8, name)| {
        // The id8 passes the cleaner too (1292, the law total): ids are
        // engine-generated uuids today, so this costs nothing honest —
        // but the carrier speaks only clean words BY CONSTRUCTION, not
        // by the caller's good luck.
        let id8: String = crate::workflow::clean_line(id8);
        let name: String = clean_tag_name(name);
        let name: String = name.chars().take(40).collect();
        format!("{CONSOLE_TAG_PREFIX}parked={id8} {name}")
    }));
    tags
}

/// Parse a peer's tags into its needs-you word: `Some((count, parked))`
/// when a `drover:needs-you=` tag rides, `None` when the peer is quiet
/// (no such tag — or a host's capability tags, which never parse as
/// ours). The parked rows follow (≤ [`PARKED_TAGS_CAP`], best effort: a
/// count tag alone still speaks). BOTH fields of a row pass the cleaner
/// (wave 1292, the law made total): the name since 1290, the id8 too —
/// a hostile peer may craft any bytes up to the first space, and the
/// id8 renders in the header shout and the foreign section's rows.
#[must_use]
pub fn foreign_needs_from_tags(tags: &[String]) -> Option<(usize, Vec<ParkedWf>)> {
    let count_prefix = format!("{CONSOLE_TAG_PREFIX}needs-you=");
    let count: usize = tags
        .iter()
        .find_map(|t| t.strip_prefix(count_prefix.as_str()))
        .and_then(|n| n.parse().ok())?;
    let parked_prefix = format!("{CONSOLE_TAG_PREFIX}parked=");
    let parked = tags
        .iter()
        .filter_map(|t| t.strip_prefix(parked_prefix.as_str()))
        .filter_map(|rest| rest.split_once(' '))
        .map(|(id8, name)| (crate::workflow::clean_line(id8), clean_tag_name(name)))
        .collect();
    Some((count, parked))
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

    // === the roster-tag codec (1287): one grammar, both sides =============

    /// An empty board announces NOTHING: absence is the zero — a tag that
    /// said "needs-you=0" would make every roster broadcast carry a lie
    /// about noise. The clear path is an empty tag list.
    #[test]
    fn a_quiet_board_announces_no_tags() {
        assert!(needs_you_tags(&[]).is_empty());
    }

    /// The announce grammar: the count leads, parked rows follow, the
    /// name is clipped at 40 chars (the task_label law — a 111-column
    /// name must not bloat the room's roster broadcasts).
    #[test]
    fn the_announce_speaks_count_then_parked_rows_clipped() {
        let long_name = "ш".repeat(111);
        let tags = needs_you_tags(&[
            ("a1b2c3d4".into(), long_name),
            ("e5f6a7b8".into(), "fix the auth flow".into()),
        ]);
        assert_eq!(tags.len(), 3, "count + two parked rows: {tags:?}");
        assert_eq!(tags[0], "drover:needs-you=2");
        assert_eq!(
            tags[1],
            format!("drover:parked=a1b2c3d4 {}", "ш".repeat(40))
        );
        assert_eq!(tags[2], "drover:parked=e5f6a7b8 fix the auth flow");
    }

    /// The full roundtrip through the real grammar: the announcer's tags
    /// parse back on the foreign side as the same count and parked list
    /// (capped rows ride; the count stays authoritative).
    #[test]
    fn the_foreign_side_parses_back_the_announced_word() {
        let parked: Vec<ParkedWf> = (0..5)
            .map(|i| (format!("id{i}"), format!("wf {i}")))
            .collect();
        let tags = needs_you_tags(&parked);
        let (count, parsed) = foreign_needs_from_tags(&tags).expect("the word parses");
        assert_eq!(count, 5, "the count speaks the whole board");
        assert_eq!(parsed.len(), PARKED_TAGS_CAP, "parked rows are capped");
        assert_eq!(parsed[0], ("id0".to_string(), "wf 0".to_string()));
    }

    /// A host's capability tags (orchestrator/backend/…) never parse as a
    /// board word: the `drover:` prefix is the border, and a count with a
    /// non-numeric tail is not a count.
    #[test]
    fn capability_tags_and_lies_are_not_board_words() {
        let host = ["orchestrator".to_string(), "backend".to_string()];
        assert!(foreign_needs_from_tags(&host).is_none());
        assert!(foreign_needs_from_tags(&["drover:needs-you=lots".to_string()]).is_none());
        assert!(foreign_needs_from_tags(&[]).is_none());
    }

    /// A count tag alone still speaks (a peer whose parked rows got cut
    /// by a middle version must not lose the count).
    #[test]
    fn a_count_without_parked_rows_still_parses() {
        let (count, parked) =
            foreign_needs_from_tags(&["drover:needs-you=3".to_string()]).expect("parses");
        assert_eq!(count, 3);
        assert!(parked.is_empty());
    }

    /// The id8 passes the cleaner too (1292, the law made total): a
    /// hostile peer crafts any bytes up to the first space, and the id8
    /// renders in the header shout and the foreign section's rows. The
    /// honest id8 is a uuid slice — untouched by the same law.
    #[test]
    fn the_parked_id8_is_clean_on_both_sides_of_the_codec() {
        // Parse side: a hostile id8 lands clean next to its clean name.
        let (_, parked) = foreign_needs_from_tags(&[
            "drover:needs-you=1".to_string(),
            "drover:parked=\u{1b}[31mred12 nasty wf".to_string(),
        ])
        .expect("parses");
        assert_eq!(
            parked[0].0, "red12",
            "no escape rides the id8: {:?}",
            parked[0].0
        );
        assert_eq!(parked[0].1, "nasty wf");
        // Announce side: the carrier emits clean ids by construction (an
        // ESC alone with its next byte is a two-char escape — it goes
        // whole, like every ANSI form).
        let tags = needs_you_tags(&[("ab\u{1b}12cd34".into(), "wf".into())]);
        assert_eq!(tags[1], "drover:parked=ab2cd34 wf", "{:?}", tags[1]);
    }

    /// The tag border carries one CLEAN line (1290, the §5 ANSI law): a
    /// name predating the 1290 spine could hold control bytes, and a tag
    /// renders as a span on every peer console's board — bytes to the
    /// terminal. ANSI sequences go WHOLE (no `[31m` remainder), whitespace
    /// controls fold to a space, the escape family drops; the count and
    /// the id8 are foreign words and never pass through the cleaner.
    #[test]
    fn the_tag_border_carries_a_clean_line_both_directions() {
        // Parse side (peer data): a hostile tag renders clean.
        let (count, parked) = foreign_needs_from_tags(&[
            "drover:needs-you=1".to_string(),
            format!("drover:parked=ab12cd34 {}", "\u{1b}[31mred\u{1b}[0m\twf"),
        ])
        .expect("parses");
        assert_eq!(count, 1);
        assert_eq!(parked[0].0, "ab12cd34", "the id8 never passes the cleaner");
        assert_eq!(
            parked[0].1, "red wf",
            "no escape, no remainder: {}",
            parked[0].1
        );
        // Announce side (old store): the tags are built clean too.
        let tags = needs_you_tags(&[("ab12cd34".into(), "ev\u{9b}il\u{7}name".into())]);
        assert_eq!(tags.len(), 2);
        assert_eq!(tags[1], "drover:parked=ab12cd34 evilname", "{:?}", tags[1]);
        // A clean name passes untouched — the law costs nothing honest.
        let tags = needs_you_tags(&[("ab12cd34".into(), "w1290 the gate".into())]);
        assert_eq!(tags[1], "drover:parked=ab12cd34 w1290 the gate");
    }
}
