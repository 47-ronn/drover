//! Orchestrator event journal (P2 #9) — `F3` opens the tail of what the
//! engine/peer observed: connection lifecycle, hosts joining/leaving, task
//! transitions, auto-scans. Type to filter by host or text, `j/k`/arrows
//! move, `PgUp/PgDn` page, `g/G` jump, `esc` close.
//!
//! The board collected these lines for a long time with nobody reading them;
//! the console is what finally looks at the pipe. The filter is substring +
//! case-insensitive across the host and the line, so `kkk` narrows to one
//! host and `fail` to failed transitions. Empty query = everything.

use drover_core::board::JournalLine;

/// Default page size for `PgUp/PgDn` inside the journal.
pub const JOURNAL_PAGE: usize = 10;

/// Does an event match the query (substring, case-insensitive) against the
/// host and the line? Empty query matches everything.
pub fn matches(line: &JournalLine, query: &str) -> bool {
    let q = query.to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    line.agent
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase()
        .contains(&q)
        || line.line.to_ascii_lowercase().contains(&q)
}

/// The events the console shows for a query — order preserved (newest first,
/// as the peer reports them); empty query is the fast path.
pub fn visible<'a>(entries: &'a [JournalLine], query: &str) -> Vec<&'a JournalLine> {
    if query.is_empty() {
        return entries.iter().collect();
    }
    entries.iter().filter(|e| matches(e, query)).collect()
}

/// Clamp a cursor to a list length (guards render and selection after the
/// visible set shrinks).
pub fn clamp_cursor(cursor: usize, n: usize) -> usize {
    if n == 0 {
        0
    } else {
        cursor.min(n - 1)
    }
}

/// Move a cursor by `delta` rows (negative up), clamped to `[0, n-1]`.
pub fn move_cursor(cursor: usize, n: usize, delta: i64) -> usize {
    clamp_cursor((cursor as i64 + delta).max(0) as usize, n)
}

/// The first row of a `h`-row window that keeps the cursor visible (with one
/// row of context between it and the bottom of the window).
pub fn window_start(cursor: usize, h: usize) -> usize {
    if h == 0 {
        return 0;
    }
    cursor.saturating_sub(h - 1)
}

/// Relative age of an event ("42s", "5m 3s", "2h 4m", "1d 2h") for the row.
/// Seconds matter here: the journal is read minutes after the fact, so a
/// minute-granular age ("0m") would hide exactly what changed.
pub fn age(ms: u64) -> String {
    let total_s = ms / 1000;
    let (m, s) = (total_s / 60, total_s % 60);
    let (h, m) = (m / 60, m % 60);
    let (d, h) = (h / 24, h % 24);
    if d > 0 {
        format!("{d}d {h}h")
    } else if h > 0 {
        format!("{h}h {m}m")
    } else if m > 0 {
        format!("{m}m {s}s")
    } else {
        format!("{s}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(agent: Option<&str>, line: &str) -> JournalLine {
        JournalLine {
            t: 0,
            agent: agent.map(String::from),
            line: line.into(),
        }
    }

    #[test]
    fn empty_query_matches_everything() {
        assert!(matches(&ev(Some("kkk"), "host joined"), ""));
        let e = ev(None, "connected");
        assert!(matches(&e, ""));
    }

    #[test]
    fn case_insensitive_substring_on_host_and_line() {
        assert!(matches(&ev(Some("kkk"), "host joined"), "KKK"));
        assert!(matches(&ev(Some("kkk"), "task t-1 → Failed"), "FAILED"));
        assert!(matches(&ev(None, "connected · session ab1"), "session"));
        assert!(!matches(&ev(Some("kkk"), "host joined"), "zzz"));
        assert!(!matches(&ev(None, "connected"), "kkk")); // relay has no host
    }

    #[test]
    fn visible_preserves_order_and_shrinks() {
        let entries = vec![
            ev(Some("beta"), "host joined"),
            ev(None, "connected"),
            ev(Some("alpha"), "task t-9 → Failed"),
            ev(Some("beta"), "scanned · 3 clis"),
        ];
        let out = visible(&entries, "beta");
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].line, "host joined");
        assert_eq!(out[1].line, "scanned · 3 clis"); // order kept, newest first
        assert!(visible(&entries, "zzz").is_empty());
    }

    #[test]
    fn visible_empty_query_is_fast_path_same_len() {
        let entries = vec![ev(Some("a"), "1"), ev(None, "2")];
        assert_eq!(visible(&entries, "").len(), 2);
    }

    #[test]
    fn clamp_and_move_stay_in_bounds() {
        assert_eq!(clamp_cursor(99, 3), 2);
        assert_eq!(clamp_cursor(1, 0), 0);
        assert_eq!(move_cursor(0, 5, 1), 1);
        assert_eq!(move_cursor(4, 5, 1), 4);
        assert_eq!(move_cursor(0, 5, -3), 0);
        assert_eq!(move_cursor(0, 0, 3), 0);
        assert_eq!(move_cursor(3, 5, -5), 0);
        assert_eq!(move_cursor(3, 5, 2), 5 - 1);
    }

    #[test]
    fn window_start_keeps_cursor_visible() {
        assert_eq!(window_start(0, 10), 0);
        assert_eq!(window_start(5, 10), 0);
        assert_eq!(window_start(10, 10), 1); // one row of context below
        assert_eq!(window_start(25, 10), 16);
        assert_eq!(window_start(9, 10), 0);
        assert_eq!(window_start(5, 0), 0);
    }

    #[test]
    fn age_has_second_granularity_then_rolls_up() {
        assert_eq!(age(0), "0s");
        assert_eq!(age(5_000), "5s");
        assert_eq!(age(65_000), "1m 5s");
        assert_eq!(age(3_600_000 + 120_000), "1h 2m");
        assert_eq!(age(86_400_000 + 7_200_000), "1d 2h");
    }
}
