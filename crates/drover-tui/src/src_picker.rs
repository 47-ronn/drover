//! P3 #10: the arm form's source picker — pure helpers for turning the dst
//! host's LIVE tasks (`task_list` over the wire) into `Workflow.sources`.
//!
//! The picker is a list of the destination host's autonomous tasks; ⏎ toggles
//! a task into `picked`, `g` merges the picks into the form (deduped by
//! agent:task), Esc returns to the form unchanged. The form is carried, so a
//! closed picker can never eat keys (same exception class as `TranscriptView`).

use crate::text_editor::TextEditor;
use crate::ui::{spawn_wire_job, toast, ArmFormData, JobDone, Modal, SrcPickerState, Ui, PAL};
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent};
use drover_core::remote_agents_shared::Command;
use drover_core::remote_agents_shared::TaskStatus;
use drover_core::SourceRef;
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};

/// Parse a free-typed `--src` string (the arm form's src row) into sources:
/// whitespace-separated `agent:task` tokens, deduped by (agent, task) — the
/// first occurrence wins and order is preserved. Tokens without a `:` are
/// skipped (the row hint says `type agent:task`); empty → none.
///
/// P3 #10-dobor: the src row used to be display-only (a `Vec<SourceRef>`);
/// it is now a `TextEditor` buffer, and this is the one place the buffer
/// becomes `Workflow.sources` (so the CLI's `--src a:t` form works in the UI).
pub fn parse_sources_text(text: &str) -> Vec<SourceRef> {
    let mut out: Vec<SourceRef> = Vec::new();
    for tok in text.split_whitespace() {
        let Some((agent, task)) = tok.split_once(':') else {
            continue;
        };
        let s = SourceRef {
            agent: agent.trim().to_string(),
            task: task.trim().to_string(),
        };
        if !out.iter().any(|o| o.agent == s.agent && o.task == s.task) {
            out.push(s);
        }
    }
    out
}

/// The whitespace tokens in a free-typed `--src` string that
/// `parse_sources_text` will silently skip — those without a `:`. The arm form
/// calls this on submit so a malformed source is REPORTED instead of vanishing
/// without a trace: otherwise typing `web-1:a1 foo g3` would arm with just
/// `web-1:a1` and the user would never learn `foo`/`g3` weren't honored
/// (P3 #10-dobor: no more silent drops).
pub fn skipped_tokens(text: &str) -> Vec<String> {
    text.split_whitespace()
        .filter(|tok| tok.split_once(':').is_none())
        .map(std::string::ToString::to_string)
        .collect()
}

/// Append picked sources to a free-typed `--src` text, each as `agent:task`
/// on a space, skipping any already present (dedupe by agent:task). Used by
/// the picker's `g` so picked tasks coexist with typed ones and re-picking
/// does not double them. An empty pick set returns the text unchanged.
pub fn append_sources_to_text(text: &str, add: &[SourceRef]) -> String {
    let existing = parse_sources_text(text);
    let mut out = String::from(text.trim());
    for s in add {
        if existing
            .iter()
            .any(|o| o.agent == s.agent && o.task == s.task)
        {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&format!("{}:{}", s.agent, s.task));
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

/// The picker header's `picked: …` chips — `agent:task · agent:task`, or
/// `none`. (The arm form's src ROW is free text; this formatter serves the
/// picker's running picked-list.)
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

/// The hosts worth picking sources from: command-capable roster entries by
/// name, sorted, deduped. Send-only peers (the console itself) can't answer
/// `task_list` — they're not sources.
pub fn src_hosts(agents: &[drover_core::AgentInfo]) -> Vec<String> {
    let mut names: Vec<String> = agents
        .iter()
        .filter(|a| a.accepts_commands)
        .map(|a| a.name.clone())
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Tab in the picker: the NEXT host, wrapping around. `None` = fewer than
/// two hosts (nothing to cycle) or the current host left the list.
pub fn next_host(hosts: &[String], current: &str) -> Option<String> {
    if hosts.len() < 2 {
        return None;
    }
    let i = hosts.iter().position(|h| h == current)?;
    Some(hosts[(i + 1) % hosts.len()].clone())
}

/// The src picker's keys — the interactive layer: Esc returns to the arm
/// form (VISIBLE — the picker can never eat keys), j/k move, PgUp/PgDn
/// page a long task list, Enter/space toggles a task, `g` merges the
/// picks into the arm form's src text, Tab cycles to the next
/// command-capable host (the wire `TaskList`).
pub(crate) fn picker_key(ui: &mut Ui, mut p: SrcPickerState, key: &KeyEvent) -> Result<()> {
    let n = p.tasks.len();
    // Return path: Some(form) = back to the arm form (which is VISIBLE
    // again — the picker is gone, so it can never eat keys); None =
    // stay in the picker. `g` merges the picks, Esc returns unchanged.
    let mut back: Option<ArmFormData> = None;
    match key.code {
        KeyCode::Esc => back = Some(p.form.clone()),
        KeyCode::Down | KeyCode::Char('j') => {
            p.cursor = (p.cursor + 1).min(n.saturating_sub(1));
        }
        KeyCode::Up | KeyCode::Char('k') => p.cursor = p.cursor.saturating_sub(1),
        // A host can run dozens of tasks — page the list (the wave-10
        // board pattern); `g` is taken by merge, so the ends stay on
        // PgUp/PgDn only.
        KeyCode::PageDown | KeyCode::PageUp => {
            p.cursor = crate::wf_filter::page_cursor(
                p.cursor,
                n,
                TASKS_VISIBLE,
                key.code == KeyCode::PageDown,
            );
        }
        KeyCode::Enter | KeyCode::Char(' ') => {
            if let Some(t) = p.tasks.get(p.cursor) {
                let src = drover_core::SourceRef {
                    agent: p.agent.clone(),
                    task: t.id.clone(),
                };
                p.picked = crate::src_picker::toggle_source(&p.picked, &src);
            }
        }
        KeyCode::Char('g') => {
            let mut f = p.form.clone();
            let merged = crate::src_picker::append_sources_to_text(&f.src.to_string(), &p.picked);
            f.src = TextEditor::new(merged.as_str(), true);
            back = Some(f);
        }
        // P3 #10-добор: cycle to the next command-capable host and
        // list ITS live tasks. Detached (wave 747): the picker stays with
        // its current tasks; the answer refills it in the drain — same
        // host only (a cycled-away picker is not resurrected).
        KeyCode::Tab => {
            if let Some(next) = crate::src_picker::next_host(&p.hosts, &p.agent) {
                // The picker advances AT ONCE — the header names the host
                // whose tasks are on the way; the answer refills it in the
                // drain (same host only: a cycled-away picker is not fed).
                if let Some(i) = p.hosts.iter().position(|h| *h == next) {
                    p.host_idx = i;
                }
                p.agent = next.clone();
                if let Err(e) = ui.send_only_check(&next) {
                    toast(ui, format!("{next}: {e}"), true);
                } else {
                    let host = next.clone();
                    spawn_wire_job(ui, next.as_str(), Command::TaskList, move |outcome| {
                        JobDone::HostTasks {
                            agent: host,
                            form: None,
                            outcome,
                        }
                    });
                }
            }
        }
        _ => {}
    }
    match back {
        Some(f) => ui.modal = Some(Modal::ArmForm(f)),
        None => ui.modal = Some(Modal::SrcPicker(p)),
    }
    Ok(())
}

/// One task row's label: the prompt clipped to 40 CHARS on one line. Two
/// honesty rules live here:
/// 1. Drover's own dispatch header — `[workflow <uuid> | <name> |
///    iteration i/max]`, built by workflow.rs's `follow_up_prompt` — is
///    machinery, not meaning: clipped raw it reads as a bare UUID prefix
///    and the operator cannot tell tasks apart (wave 738's live capture:
///    every row of the picker showed `[workflow 73c21f5f-1ee0-…`). The
///    row speaks the workflow NAME and the real body (source results,
///    the prompt) instead; prompts without the header (tasks started by
///    someone else) ride whole.
/// 2. One line: a raw `\n` inside one Line is not a row break (716's
///    class) — whitespace runs collapse, like the inbox previews.
///
/// The clip is char-counted: the byte slice this replaces (`&prompt[..40]`)
/// panicked mid-character on multi-byte prompts — the silent-death class
/// BACKLOG #22 hunts. `chars().take` is the codebase's idiom.
pub fn task_label(prompt: &str) -> String {
    let text = match dispatch_header_parts(prompt) {
        Some((name, body)) => format!("{name} · {body}"),
        None => prompt.to_string(),
    };
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() > 40 {
        format!("{} {}", one_line.chars().take(40).collect::<String>(), "…")
    } else {
        one_line
    }
}

/// `Some((name, body))` when the prompt starts with drover's own dispatch
/// header (`[workflow <uuid> | <name> | iteration i/max]`, one line, then
/// the prompt). Anything that does not match the shape exactly — a task
/// started by someone else, a name containing `]` — is `None` and the
/// label falls back to the whole prompt.
fn dispatch_header_parts(prompt: &str) -> Option<(String, String)> {
    let rest = prompt.strip_prefix("[workflow ")?;
    let (mid, body) = rest.split_once(']')?;
    let mut parts = mid.splitn(3, " | ");
    let _uuid = parts.next()?;
    let name = parts.next()?.trim();
    let tail = parts.next()?.trim();
    if name.is_empty() || !tail.starts_with("iteration ") || parts.next().is_some() {
        return None;
    }
    Some((name.to_string(), body.trim_start().to_string()))
}

/// The picker's rows: the browsed host's live tasks — the header (which
/// host of how many), the picked-so-far line, the windowed task rows
/// (the status mark, the ✓ on picked ones, the 40-char prompt clip) and
/// the `… N of M` tail.
/// How many task rows the window shows (`picker_rows` takes the same
/// slice) — one PgUp/PgDn step moves the cursor by exactly this page.
pub(crate) const TASKS_VISIBLE: usize = 18;

pub(crate) fn picker_rows(p: &SrcPickerState) -> (&'static str, Vec<Line<'static>>) {
    let n = p.tasks.len();
    let start = p.cursor.saturating_sub(8);
    // The host counter tells the truth: with zero command-capable hosts
    // the header reads (0/0), not a clamped (1/1) pretending there is
    // something to cycle (wave 153's honesty class).
    let host_total = p.hosts.len();
    let host_now = if host_total == 0 { 0 } else { p.host_idx + 1 };
    let mut rows: Vec<Line> = vec![Line::from(format!(
        " pick sources from {} ({}/{}) — tab next host · ⏎ toggle · g done · esc cancel",
        p.agent, host_now, host_total
    ))];
    rows.push(Line::from(Span::styled(
        format!("picked: {}", format_sources(&p.picked)),
        Style::new().fg(PAL.subtext),
    )));
    rows.push(Line::from(""));
    for (i, t) in p.tasks.iter().enumerate().skip(start).take(TASKS_VISIBLE) {
        let sel = i == p.cursor;
        let on = p.picked.iter().any(|s| s.task == t.id);
        let mark = task_mark(t.status);
        let style = if sel {
            Style::new().fg(PAL.accent).bold()
        } else {
            Style::new().fg(PAL.text)
        };
        let tick = if on { " ✓" } else { "" };
        let label = task_label(&t.prompt);
        rows.push(Line::from(vec![
            Span::styled(
                format!("{:>2} {mark} ", i + 1),
                Style::new().fg(PAL.subtext),
            ),
            Span::styled(format!("{label}{tick}"), style),
        ]));
    }
    if n > start + TASKS_VISIBLE {
        rows.push(Line::from(Span::styled(
            format!("… {} of {}", start + TASKS_VISIBLE, n),
            Style::new().fg(PAL.subtext),
        )));
    }
    rows.push(Line::from(""));
    rows.push(Line::from(Span::styled(
        "⏎ toggle a task · g merge into src · PgUp/PgDn page · esc cancel",
        Style::new().fg(PAL.subtext),
    )));
    (" pick sources ", rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;

    fn src(agent: &str, task: &str) -> SourceRef {
        SourceRef {
            agent: agent.into(),
            task: task.into(),
        }
    }

    #[test]
    fn pgdn_and_pgup_move_whole_pages_and_clamp() {
        // Wave 641: a busy host lists dozens of tasks — the picker pages
        // like the board does (the wave-10 pattern); `g` stays merge.
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let form = crate::ui::ArmFormData {
            field: 8,
            name: crate::text_editor::TextEditor::new("", true),
            dst: crate::text_editor::TextEditor::new("local", true),
            prompt: crate::text_editor::TextEditor::new("", true),
            verify: crate::text_editor::TextEditor::new("", true),
            verify_on: crate::text_editor::TextEditor::new("", true),
            max_iter: crate::text_editor::TextEditor::new("", true),
            wake_in: crate::text_editor::TextEditor::new("", true),
            join_any: false,
            gate: false,
            src: crate::text_editor::TextEditor::new("", true),
        };
        let p = SrcPickerState {
            form,
            agent: "local".into(),
            hosts: vec!["local".into()],
            host_idx: 0,
            tasks: (0..40)
                .map(|i| drover_core::remote_agents_shared::AutonomousTask {
                    id: format!("t{i}"),
                    initiator: None,
                    prompt: format!("task {i}"),
                    status: drover_core::remote_agents_shared::TaskStatus::Done,
                    result: None,
                    error: None,
                    created_at: 1,
                    started_at: None,
                    finished_at: None,
                    exit_code: None,
                })
                .collect(),
            picked: vec![],
            cursor: 0,
        };
        ui.modal = Some(Modal::SrcPicker(p.clone()));
        if let Some(Modal::SrcPicker(p)) = ui.modal.take() {
            crate::src_picker::picker_key(&mut ui, p, &pg(KeyCode::PageDown)).unwrap();
        }
        match ui.modal {
            Some(Modal::SrcPicker(ref pp)) => assert_eq!(pp.cursor, TASKS_VISIBLE, "one page down"),
            other => panic!("the picker stays, got {other:?}"),
        }
        // Page down to the clamp, then back up.
        if let Some(Modal::SrcPicker(mut pp)) = ui.modal.take() {
            pp.cursor = 39;
            crate::src_picker::picker_key(&mut ui, pp, &pg(KeyCode::PageDown)).unwrap();
        }
        match ui.modal {
            Some(Modal::SrcPicker(ref pp)) => assert_eq!(pp.cursor, 39, "clamped at the last task"),
            other => panic!("the picker stays, got {other:?}"),
        }
        if let Some(Modal::SrcPicker(pp)) = ui.modal.take() {
            crate::src_picker::picker_key(&mut ui, pp, &pg(KeyCode::PageUp)).unwrap();
        }
        match ui.modal {
            Some(Modal::SrcPicker(ref pp)) => assert_eq!(pp.cursor, 39 - TASKS_VISIBLE),
            other => panic!("the picker stays, got {other:?}"),
        }
        // The merge key `g` still returns to the arm form.
        if let Some(Modal::SrcPicker(pp)) = ui.modal.take() {
            crate::src_picker::picker_key(&mut ui, pp, &pg(KeyCode::Char('g'))).unwrap();
        }
        match ui.modal {
            Some(Modal::ArmForm(_)) => {}
            other => panic!("g still merges back to the arm form, got {other:?}"),
        }
    }

    fn pg(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::NONE)
    }

    #[test]
    fn picker_rows_header_counts_hosts_honestly() {
        // Wave 153's class: the `.max(1)` clamp claimed "(1/1)" even with
        // zero command-capable hosts — a cycle that cannot happen. The
        // header now reads (0/0), and a real host rides its own number.
        let mut p = SrcPickerState {
            form: crate::ui::ArmFormData {
                field: 8,
                name: crate::text_editor::TextEditor::new("", true),
                dst: crate::text_editor::TextEditor::new("local", true),
                prompt: crate::text_editor::TextEditor::new("", true),
                verify: crate::text_editor::TextEditor::new("", true),
                verify_on: crate::text_editor::TextEditor::new("", true),
                max_iter: crate::text_editor::TextEditor::new("", true),
                wake_in: crate::text_editor::TextEditor::new("", true),
                join_any: false,
                gate: false,
                src: crate::text_editor::TextEditor::new("", true),
            },
            agent: "local".into(),
            hosts: vec![],
            host_idx: 0,
            tasks: vec![],
            picked: vec![],
            cursor: 0,
        };
        let (title, rows) = picker_rows(&p);
        assert_eq!(title, " pick sources ");
        assert!(
            rows[0].to_string().contains("(0/0)"),
            "zero hosts reads (0/0): {}",
            rows[0]
        );
        p.hosts = vec!["local".into(), "web-1".into()];
        p.host_idx = 1;
        let (title, rows) = picker_rows(&p);
        assert_eq!(title, " pick sources ");
        assert!(
            rows[0].to_string().contains("(2/2)"),
            "the second host reads its own number: {}",
            rows[0]
        );
    }

    #[test]
    fn parse_text_splits_trims_and_dedupes() {
        assert_eq!(parse_sources_text(""), vec![]);
        assert_eq!(
            parse_sources_text("kkk:t1  web:t9"),
            vec![src("kkk", "t1"), src("web", "t9")],
            "whitespace-separated agent:task tokens"
        );
        assert_eq!(
            parse_sources_text("kkk:t1  kkk:t1"),
            vec![src("kkk", "t1")],
            "duplicate agent:task dedupes, first wins"
        );
        assert_eq!(
            parse_sources_text("kkk:t1  not-a-source  web:t9"),
            vec![src("kkk", "t1"), src("web", "t9")],
            "tokens without a ':' are skipped"
        );
    }

    #[test]
    fn skipped_tokens_reports_only_the_malformed_ones() {
        assert!(
            skipped_tokens("web-1:a1  web:t9").is_empty(),
            "well-formed agent:task tokens are never flagged"
        );
        assert_eq!(
            skipped_tokens("web-1:a1  stale-ref  g3  web:t9"),
            vec!["stale-ref".to_string(), "g3".to_string()],
            "tokens without a ':' are reported (order preserved), valid ones ignored"
        );
        assert!(
            skipped_tokens("").is_empty(),
            "empty src has nothing to skip"
        );
    }

    #[test]
    fn append_merges_typed_and_picked_without_doubling() {
        assert_eq!(append_sources_to_text("", &[src("kkk", "t1")]), "kkk:t1");
        assert_eq!(
            append_sources_to_text("kkk:t1", &[src("kkk", "t1"), src("web", "t9")]),
            "kkk:t1 web:t9",
            "picked already-typed source is not doubled"
        );
        assert_eq!(
            append_sources_to_text("kkk:t1 web:t9", &[]),
            "kkk:t1 web:t9",
            "empty merge leaves the text unchanged"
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
    fn task_mark_covers_every_status() {
        assert_eq!(task_mark(TaskStatus::Running), "●");
        assert_eq!(task_mark(TaskStatus::Queued), "◐");
        assert_eq!(task_mark(TaskStatus::Done), "✓");
        assert_eq!(task_mark(TaskStatus::Failed), "✗");
    }

    /// A multi-byte prompt must render, not panic. The label used to
    /// byte-slice (`&prompt[..40]`): byte 40 lands MID-CHARACTER whenever
    /// the byte count before it isn't a multiple of the char width — an
    /// operator prompt riding Cyrillic after one ASCII byte made the
    /// picker's RENDER panic (`byte index 40 is not a char boundary`),
    /// the silent-death class BACKLOG #22 hunts. Guarded through the real
    /// `picker_rows` (the render path the panic lived on).
    #[test]
    fn a_multibyte_prompt_over_40_bytes_renders_without_panic() {
        // The panic repro: one ASCII byte shifts every following 2-byte
        // char onto odd offsets — byte 40 is the middle of a char.
        // 41 bytes > 40, so the old code took the slice; 21 chars ≤ 40,
        // so the new code rides the prompt whole.
        let prompt = format!("x{}", "и".repeat(20));
        assert_eq!(prompt.len(), 41, "fixture: 41 bytes > 40");
        assert_eq!(prompt.chars().count(), 21, "fixture: 21 chars");
        assert!(
            !prompt.is_char_boundary(40),
            "fixture honesty: byte 40 is mid-char, the old slice panicked"
        );
        let p = picker_state(vec![task("t-кир", &prompt, TaskStatus::Done)]);
        let (_title, rows) = picker_rows(&p); // pre-fix: panics right here
        let row = rows[3].to_string();
        assert!(
            row.contains(&prompt),
            "the whole 21-char prompt rides the row: {row}"
        );
        // The clip branch on pure Cyrillic: 45 chars = 90 bytes — clipped
        // to 40 CHARS + the ellipsis (byte 40 happens to be a boundary
        // here, so even the old code survived; the point is the clip
        // stays honest and char-counted).
        let long = "и".repeat(45);
        assert_eq!(long.len(), 90, "fixture: 90 bytes");
        let p = picker_state(vec![task("t-long", &long, TaskStatus::Running)]);
        let (_title, rows) = picker_rows(&p);
        let row = rows[3].to_string();
        assert!(row.ends_with(" …"), "the clip marks itself: {row}");
        assert!(
            row.contains(&"и".repeat(40)),
            "the first 40 chars survive the clip: {row}"
        );
    }

    /// The ASCII behavior is pinned and unchanged: up to 40 chars rides
    /// whole, over 40 clips to 40 + ` …` (the byte version's exact shape,
    /// now char-counted).
    #[test]
    fn task_label_clips_ascii_exactly_as_before() {
        let short = "build backend";
        assert_eq!(task_label(short), short, "short rides whole");
        let long = "a".repeat(41);
        assert_eq!(task_label(&long), format!("{} …", "a".repeat(40)));
        let edge = "a".repeat(40);
        assert_eq!(task_label(&edge), edge, "exactly 40 rides whole");
    }

    /// Drover's dispatch header is machinery: a raw 40-char clip reads as
    /// a bare UUID prefix and no two tasks can be told apart (wave 738's
    /// live capture). The row speaks the workflow NAME and the real body.
    #[test]
    fn a_dispatch_headered_task_speaks_its_name_and_body_not_a_uuid() {
        let prompt = "[workflow 73c21f5f-1ee0-4875-912b-fb90cd6ab4da | w738 | iteration 1/1]\n\nпокажи список файлов";
        let label = task_label(prompt);
        assert!(
            label.starts_with("w738 · покажи список"),
            "name and body ride the row: {label}"
        );
        assert!(
            !label.contains("73c21f5f"),
            "the uuid is machinery and stays off the row: {label}"
        );
        // The chained case: source results live in the body and stay
        // visible behind the name (the WHY the operator picks this task).
        let chained = "[workflow abcd-1234 | release-chain | iteration 1/2]\n\n--- [1] web-1#t1 finished: done --- all green\n\nbump the version";
        let label = task_label(chained);
        assert!(
            label.starts_with("release-chain · --- [1] web-1#t1"),
            "the source result rides behind the name: {label}"
        );
        assert!(
            label.ends_with("…") && label.chars().count() <= 42,
            "the clip stays honest: {label}"
        );
    }

    /// A prompt that only LOOKS like the header (no pipes, short tail,
    /// name with `]`) is not ours to strip — the whole prompt rides the
    /// old clip. No wrong words, no panic.
    #[test]
    fn a_non_dispatch_prompt_rides_whole_through_the_old_clip() {
        assert_eq!(
            task_label("[workflow only-one-line]"),
            "[workflow only-one-line]",
            "no ` | iteration` tail: not our header"
        );
        assert_eq!(
            task_label("[workflow id | just two parts]"),
            "[workflow id | just two parts]",
            "missing the iteration segment: not our header"
        );
        let name_with_bracket = "[workflow uuid | na]me | iteration 1/1]\n\nbody text here";
        assert!(
            task_label(name_with_bracket).starts_with("[workflow"),
            "a `]` inside the name breaks the shape: fall back whole"
        );
    }

    /// One line is one label: whitespace runs (newlines included) collapse
    /// like the inbox previews (716's class — a raw \n in a Span is not a
    /// row break).
    #[test]
    fn a_multiline_prompt_collapses_to_one_line() {
        let multiline = "line one\nline two\n\nline three";
        assert_eq!(
            task_label(multiline),
            "line one line two line three",
            "flattened, no newlines"
        );
        // And the headered body collapses too (the header itself rides \n\n).
        let label = task_label("[workflow id | w | iteration 1/1]\n\nfirst\nsecond");
        assert_eq!(label, "w · first second");
    }

    // Shared fixtures for the label guards: a picker state with the
    // harness's ArmFormData, and one autonomous task.
    fn picker_state(
        tasks: Vec<drover_core::remote_agents_shared::AutonomousTask>,
    ) -> SrcPickerState {
        SrcPickerState {
            form: crate::ui::ArmFormData {
                field: 8,
                name: crate::text_editor::TextEditor::new("", true),
                dst: crate::text_editor::TextEditor::new("local", true),
                prompt: crate::text_editor::TextEditor::new("", true),
                verify: crate::text_editor::TextEditor::new("", true),
                verify_on: crate::text_editor::TextEditor::new("", true),
                max_iter: crate::text_editor::TextEditor::new("", true),
                wake_in: crate::text_editor::TextEditor::new("", true),
                join_any: false,
                gate: false,
                src: crate::text_editor::TextEditor::new("", true),
            },
            agent: "local".into(),
            hosts: vec!["local".into()],
            host_idx: 0,
            tasks,
            picked: vec![],
            cursor: 0,
        }
    }

    fn task(
        id: &str,
        prompt: &str,
        status: drover_core::remote_agents_shared::TaskStatus,
    ) -> drover_core::remote_agents_shared::AutonomousTask {
        drover_core::remote_agents_shared::AutonomousTask {
            id: id.into(),
            initiator: None,
            prompt: prompt.into(),
            status,
            result: None,
            error: None,
            created_at: 1,
            started_at: None,
            finished_at: None,
            exit_code: None,
        }
    }

    /// P3 #10-добор: the picker cycles ALL command-capable hosts, not just
    /// dst — send-only peers are not sources, names sort+dedup, Tab wraps.
    #[test]
    fn src_hosts_filters_send_only_and_next_host_wraps() {
        let kkk = drover_core::AgentInfo {
            id: "k1".into(),
            name: "kkk".into(),
            mode: drover_core::remote_agents_shared::AgentMode::Bypass,
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "h".into(),
            tags: Vec::new(),
            platform: Default::default(),
            version: "0.3.1".into(),
            autonomous: true,
            accepts_commands: true,
            connected_at: 0,
            connections: None,
            session_id: None,
            update_available: None,
        };
        let mut local = kkk.clone();
        local.id = "l1".into();
        local.name = "local".into();
        let mut drover = kkk.clone();
        drover.id = "d1".into();
        drover.name = "drover".into();
        drover.accepts_commands = false; // send-only: never a source
        let hosts = src_hosts(&[local.clone(), drover, kkk.clone(), local]);
        assert_eq!(
            hosts,
            vec!["kkk", "local"],
            "send-only out, sorted, deduped"
        );
        assert_eq!(next_host(&hosts, "kkk").as_deref(), Some("local"));
        assert_eq!(next_host(&hosts, "local").as_deref(), Some("kkk"), "wraps");
        assert_eq!(next_host(&hosts, "ghost"), None, "unknown current");
        let single = src_hosts(&[kkk]);
        assert_eq!(
            next_host(&single, "kkk"),
            None,
            "one host: nothing to cycle"
        );
    }
}
