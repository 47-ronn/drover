//! Workflows-board live filter (P2 #6) — `/` starts it, type to intersect
//! the board, Esc clears + exits.
//!
//! The board answers "who holds the next step", but once there are many
//! runs, staring down a long board to find one name is the pain. The filter
//! is substring + case-insensitive across the workflow name, its destination
//! agent, and its note — so `fail` narrows to failed runs and `local` to the
//! local companion's. Empty query = the whole board (fast path). The filter
//! only narrows visibility; it never changes the sort `board_rows` produced.

use drover_core::workflow::Workflow;

/// Rows a single `PgUp`/`PgDn` jumps on the board — a page, not one row, so a
/// long (filtered) list can be swept without holding `j`/`k` (P2 #6-добор).
pub const WF_PAGE: usize = 10;

/// The active filter state on the workflows board.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WfFilter {
    /// The typed query — a REAL editor (wave 794, the 792/793 class):
    /// caret, mid-line kills, honest viewport. `""` = a closed/empty
    /// filter (show everything).
    pub edit: crate::text_editor::TextEditor,
    /// Whether the user is currently typing a filter (`/` pressed, not yet
    /// exited). While active, editing keys feed the editor instead of
    /// running board actions.
    pub typing: bool,
}

impl WfFilter {
    /// The query text as it filters (the editor owns text + caret).
    pub fn text(&self) -> &str {
        self.edit.as_str()
    }

    /// Put text into the filter (caret at the end) — tests and drivers.
    #[cfg(test)]
    pub fn set_text(&mut self, s: &str) {
        self.edit = crate::text_editor::TextEditor::new(s, false);
    }

    /// A closed, empty filter is the "off" state — the board shows all.
    pub fn is_off(&self) -> bool {
        self.edit.as_str().is_empty() && !self.typing
    }
}

/// Does a board row match the query (substring, case-insensitive) against
/// name / destination agent / note? Empty query matches everything.
pub fn row_matches(name: &str, dst_agent: &str, note: &str, query: &str) -> bool {
    let q = query.to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    name.to_ascii_lowercase().contains(&q)
        || dst_agent.to_ascii_lowercase().contains(&q)
        || note.to_ascii_lowercase().contains(&q)
}

/// Filter the board rows, preserving their order. Empty query is the fast
/// path (no allocation).
pub fn filter_rows(
    rows: &[(Workflow, &'static str)],
    query: &str,
) -> Vec<(Workflow, &'static str)> {
    let q = query.to_ascii_lowercase();
    if q.is_empty() {
        return rows.to_vec();
    }
    rows.iter()
        .filter(|(w, _)| row_matches(&w.name, &w.dst_agent, w.note.as_deref().unwrap_or(""), &q))
        .cloned()
        .collect()
}

/// Clamp a board cursor to the filtered result length (guards render and
/// selection after the visible set shrinks).
pub fn clamp_cursor(cursor: usize, n: usize) -> usize {
    if n == 0 {
        0
    } else {
        cursor.min(n - 1)
    }
}

/// Move a board cursor a whole page (`page` rows) toward `down` — `PgUp` is
/// `down=false`, `PgDn` `down=true` — clamped to the list. A page-0 caller
/// (a degenerate height) and an empty list both land on 0.
pub fn page_cursor(cursor: usize, n: usize, page: usize, down: bool) -> usize {
    if n == 0 || page == 0 {
        return 0;
    }
    if down {
        clamp_cursor(cursor.saturating_add(page), n)
    } else {
        cursor.saturating_sub(page)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use drover_core::workflow::Workflow;

    fn wf(name: &str, dst: &str, note: Option<&str>) -> (Workflow, &'static str) {
        (
            Workflow {
                id: name.into(),
                name: name.into(),
                sources: Vec::new(),
                join: drover_core::workflow::Join::All,
                dst_agent: dst.into(),
                prompt: String::new(),
                verify: None,
                max_iterations: 1,
                require_gate: false,
                state: "ended:ok".into(),
                iterations: 0,
                fired_task: None,
                note: note.map(String::from),
                created_at: 0,
                state_changed_at: 0,
                wake_at: None,
                fired_task_status: None,
            },
            "waiting",
        )
    }

    #[test]
    fn empty_query_matches_everything() {
        assert!(row_matches("audit", "local", "no", ""));
        assert!(row_matches("", "", "", "")); // empty query = show all
    }

    #[test]
    fn case_insensitive_substring_on_name() {
        assert!(row_matches("MyAudit", "local", "…", "AUDIT"));
        assert!(row_matches("MyAudit", "local", "…", "yau"));
        assert!(!row_matches("MyAudit", "local", "…", "zzz"));
    }

    #[test]
    fn matches_destination_agent() {
        assert!(row_matches("whatever", "remote-01", "…", "REMOTE"));
    }

    #[test]
    fn matches_note() {
        assert!(row_matches("w", "local", "DNSSEC failed", "dnssec"));
    }

    #[test]
    fn filter_rows_preserves_order_and_shrinks() {
        let rows = vec![
            wf("alpha", "local", None),
            wf("beta", "remote-01", Some("failed at gate")),
            wf("gamma", "my-local-box", None),
        ];
        let out = filter_rows(&rows, "local");
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].0.name, "alpha");
        assert_eq!(out[1].0.name, "gamma"); // matches via "my-local-box"
        assert_eq!(filter_rows(&rows, "remote-01 -box").len(), 0);
    }

    #[test]
    fn filter_rows_empty_query_is_fast_path_same_len() {
        let rows = vec![wf("a", "b", None), wf("c", "d", None)];
        assert_eq!(filter_rows(&rows, "").len(), 2);
        assert_eq!(filter_rows(&rows, ""), rows);
    }

    #[test]
    fn filter_rows_no_match_is_empty() {
        let rows = vec![wf("alpha", "local", None)];
        assert!(filter_rows(&rows, "zzzz not here").is_empty());
    }

    #[test]
    fn clamp_guards_cursor() {
        assert_eq!(clamp_cursor(99, 3), 2);
        assert_eq!(clamp_cursor(1, 0), 0);
        assert_eq!(clamp_cursor(0, 0), 0);
    }

    #[test]
    fn page_down_advances_a_page_and_clamps_to_the_end() {
        assert_eq!(page_cursor(0, 100, WF_PAGE, true), 10);
        assert_eq!(page_cursor(5, 100, WF_PAGE, true), 15);
        // past the end → last row
        assert_eq!(page_cursor(95, 100, WF_PAGE, true), 99);
        assert_eq!(page_cursor(99, 100, WF_PAGE, true), 99);
    }

    #[test]
    fn page_up_retreats_a_page_and_never_goes_below_zero() {
        assert_eq!(page_cursor(10, 100, WF_PAGE, false), 0);
        assert_eq!(page_cursor(25, 100, WF_PAGE, false), 15);
        assert_eq!(page_cursor(3, 100, WF_PAGE, false), 0);
        assert_eq!(page_cursor(0, 100, WF_PAGE, false), 0);
    }

    #[test]
    fn page_on_empty_or_zero_height_lands_on_zero() {
        assert_eq!(page_cursor(5, 0, WF_PAGE, true), 0);
        assert_eq!(page_cursor(5, 0, WF_PAGE, false), 0);
        assert_eq!(page_cursor(5, 10, 0, true), 0); // degenerate page
    }

    #[test]
    fn off_state_is_only_when_empty_and_not_typing() {
        let f = WfFilter::default();
        assert!(f.is_off());
        let t = WfFilter {
            typing: true,
            ..Default::default()
        };
        assert!(!t.is_off());
    }
}
