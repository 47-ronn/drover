//! P3 #10: the arm form's source picker — pure helpers for turning the dst
//! host's LIVE tasks (`task_list` over the wire) into `Workflow.sources`.
//!
//! The picker is a list of the destination host's autonomous tasks; ⏎ toggles
//! a task into `picked`, `g` merges the picks into the form (deduped by
//! agent:task), Esc returns to the form unchanged. The form is carried, so a
//! closed picker can never eat keys (same exception class as TranscriptView).

use drover_core::remote_agents_shared::TaskStatus;
use drover_core::SourceRef;

/// Append `add` to `current`, dropping duplicates by (agent, task) — the
/// first occurrence wins and order is preserved. The form's chip line is
/// built from the result, so re-picking an already-picked task must not
/// double it.
pub fn merge_sources(current: &[SourceRef], add: &[SourceRef]) -> Vec<SourceRef> {
    let mut out: Vec<SourceRef> = Vec::new();
    for s in current.iter().chain(add) {
        if !out.iter().any(|o| o.agent == s.agent && o.task == s.task) {
            out.push(s.clone());
        }
    }
    out
}

/// Toggle one source in/out of `picked` (⏎ in the picker).
pub fn toggle_source(picked: &[SourceRef], src: &SourceRef) -> Vec<SourceRef> {
    let mut out = picked.to_vec();
    if let Some(i) = out
        .iter()
        .position(|o| o.agent == src.agent && o.task == src.task)
    {
        out.remove(i);
    } else {
        out.push(src.clone());
    }
    out
}

/// The form's src row: `host:task · host:task`, or `none`.
pub fn format_sources(sources: &[SourceRef]) -> String {
    if sources.is_empty() {
        return "none".into();
    }
    sources
        .iter()
        .map(|s| format!("{}:{}", s.agent, s.task))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The mark shown next to a live task in the picker — same fleet palette as
/// pane states (● working / ◐ waiting / ✓ idle), here: ● running, ◐ queued,
/// ✓ done, ✗ failed.
pub fn task_mark(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Running => "●",
        TaskStatus::Queued => "◐",
        TaskStatus::Done => "✓",
        TaskStatus::Failed => "✗",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(agent: &str, task: &str) -> SourceRef {
        SourceRef {
            agent: agent.into(),
            task: task.into(),
        }
    }

    #[test]
    fn merge_appends_and_dedupes_by_agent_and_task() {
        let cur = vec![src("kkk", "t1"), src("kkk", "t2")];
        let add = vec![src("kkk", "t2"), src("web", "t9")];
        let merged = merge_sources(&cur, &add);
        assert_eq!(
            merged,
            vec![src("kkk", "t1"), src("kkk", "t2"), src("web", "t9")],
            "first occurrence wins; same (agent, task) is not doubled"
        );
    }

    #[test]
    fn merge_is_order_stable_and_keeps_empty() {
        assert!(merge_sources(&[], &[]).is_empty());
        assert_eq!(merge_sources(&[], &[src("a", "t1")]), vec![src("a", "t1")]);
        let cur = vec![src("a", "t1")];
        assert_eq!(
            merge_sources(&cur, &[src("a", "t2"), src("a", "t1")]),
            vec![src("a", "t1"), src("a", "t2")]
        );
    }

    #[test]
    fn toggle_adds_then_removes_the_same_source() {
        let s = src("kkk", "t1");
        let once = toggle_source(&[], &s);
        assert_eq!(once, vec![s.clone()]);
        assert!(toggle_source(&once, &s).is_empty());
        // Two different sources coexist; toggling one leaves the other.
        let both = toggle_source(&once, &src("web", "t9"));
        assert_eq!(both.len(), 2);
        assert_eq!(toggle_source(&both, &src("web", "t9")), once);
    }

    #[test]
    fn format_shows_chips_or_none() {
        assert_eq!(format_sources(&[]), "none");
        assert_eq!(
            format_sources(&[src("kkk", "t1"), src("web", "t9")]),
            "kkk:t1 · web:t9"
        );
    }

    #[test]
    fn task_mark_covers_every_status() {
        assert_eq!(task_mark(TaskStatus::Running), "●");
        assert_eq!(task_mark(TaskStatus::Queued), "◐");
        assert_eq!(task_mark(TaskStatus::Done), "✓");
        assert_eq!(task_mark(TaskStatus::Failed), "✗");
    }
}
