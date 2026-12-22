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

/// Does a task match the query? Substring, case-insensitive, over the words
/// the row shows — the `task_label` text (the workflow name · body for our
/// dispatches, the raw prompt otherwise) — plus the task's id, the canonical
/// handle the journal and the board speak (`task <id> ended …`). An empty
/// query shows everything (the family `shown_indices` contract).
pub(crate) fn task_matches(
    t: &drover_core::remote_agents_shared::AutonomousTask,
    query: &str,
) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    task_label(&t.prompt).to_lowercase().contains(&q) || t.id.to_lowercase().contains(&q)
}

/// The shown rows under the query — indices into the full list, order
/// preserved (the family `shown_indices` walker; nav verbs and the toggle
/// ride this set — a filtered list never hides a row from the cursor).
pub(crate) fn shown(
    tasks: &[drover_core::remote_agents_shared::AutonomousTask],
    query: &str,
) -> Vec<usize> {
    crate::wf_filter::shown_indices(tasks, query, task_matches)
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

/// The host the src picker's open asks FIRST for this dst: the dst when it
/// names a command-capable host, else the first one. ONE computation for
/// both mouths — the press that fires the ask and the render that says
/// "fetching" — so they can never drift apart (the wave-1314 voice).
pub(crate) fn src_start_host(agents: &[drover_core::AgentInfo], dst: &str) -> Option<String> {
    let hosts = src_hosts(agents);
    let idx = hosts.iter().position(|h| h == dst).unwrap_or(0);
    hosts.get(idx).cloned()
}

/// Toggle the SHOWN row under the cursor (⏎/space in the picker): the
/// rank in the shown set maps back to the full-list index, so a filtered
/// view toggles exactly the row the operator sees. An empty shown set or
/// a stale cursor toggles nothing.
fn toggle_shown(p: &mut SrcPickerState, shown_idx: &[usize]) {
    let rank = crate::wf_filter::shown_rank(shown_idx, p.cursor).unwrap_or(0);
    let Some(&full) = shown_idx.get(rank) else {
        return;
    };
    let Some(t) = p.tasks.get(full) else {
        return;
    };
    let src = drover_core::SourceRef {
        agent: p.agent.clone(),
        task: t.id.clone(),
    };
    p.picked = crate::src_picker::toggle_source(&p.picked, &src);
}

/// The src picker's keys — the interactive layer: Esc returns to the arm
/// form (VISIBLE — the picker can never eat keys), j/k move over the SHOWN
/// rows, PgUp/PgDn page a long (filtered) task list, Home/End jump to the
/// ends, Enter/space toggle the SHOWN row under the cursor, `g` merges the
/// picks into the arm form's src text, Tab cycles to the next
/// command-capable host (the wire `TaskList`).
///
/// The filter (the 792–806 family, here too): `/` starts typing, every
/// printable key then feeds the query (the verbs gate on `!typing` —
/// nothing is lost, `g` merges once you are not), ⏎ keeps the filter and
/// leaves the caret (no toggle from the filter line — the 794 rule), esc
/// closes the picker ALWAYS — mid-typing too (the modal invariant). The
/// cursor stays an index into the FULL list and names a SHOWN row at every
/// mutation point: an edit that filtered the current row out reseats it
/// onto the first shown one.
pub(crate) fn picker_key(ui: &mut Ui, mut p: SrcPickerState, key: &KeyEvent) -> Result<()> {
    // The shown set under the query AS IT STANDS — the nav verbs ride it;
    // the edit arm recomputes it after feeding the editor (the inbox
    // lesson: the clamp reads the CURRENT query, not the stale one).
    let mut shown_idx = shown(&p.tasks, p.query.as_str());
    // Repair any stale state BEFORE the key runs (the 805 dialogs rule):
    // the cursor names a shown row at every key, so ⏎ never toggles a
    // hidden row.
    p.cursor = crate::wf_filter::shown_reseat(&shown_idx, p.cursor);
    // Return path: Some(form) = back to the arm form (which is VISIBLE
    // again — the picker is gone, so it can never eat keys); None =
    // stay in the picker. `g` merges the picks, Esc returns unchanged.
    let mut back: Option<ArmFormData> = None;
    match key.code {
        KeyCode::Esc => back = Some(p.form.clone()),
        KeyCode::Char('/') if !p.typing => p.typing = true,
        KeyCode::Down | KeyCode::Char('j') if !p.typing => {
            p.cursor = crate::wf_filter::shown_step(&shown_idx, p.cursor, true);
        }
        KeyCode::Up | KeyCode::Char('k') if !p.typing => {
            p.cursor = crate::wf_filter::shown_step(&shown_idx, p.cursor, false);
        }
        // The page rides what the renderer LAST painted (wave 868): the
        // popup shrinks on a short terminal and the const page would
        // walk the cursor through rows nobody sees. Unpainted (0) → the
        // const applies.
        KeyCode::PageDown | KeyCode::PageUp if !p.typing => {
            let page = if p.win > 0 {
                usize::from(p.win)
            } else {
                TASKS_VISIBLE
            };
            p.cursor = crate::wf_filter::shown_page(
                &shown_idx,
                p.cursor,
                page,
                key.code == KeyCode::PageDown,
            );
        }
        KeyCode::Home if !p.typing => {
            p.cursor = shown_idx.first().copied().unwrap_or(0);
        }
        KeyCode::End if !p.typing => {
            p.cursor = shown_idx.last().copied().unwrap_or(0);
        }
        KeyCode::Enter => {
            if p.typing {
                // Applied filter claims no focus (the 794 rule); Enter on
                // the filter line never toggles a task.
                p.typing = false;
            } else {
                toggle_shown(&mut p, &shown_idx);
            }
        }
        KeyCode::Char(' ') if !p.typing => toggle_shown(&mut p, &shown_idx),
        KeyCode::Char('g') if !p.typing => {
            let mut f = p.form.clone();
            let merged = crate::src_picker::append_sources_to_text(&f.src.to_string(), &p.picked);
            f.src = TextEditor::new(merged.as_str(), true);
            back = Some(f);
        }
        // P3 #10-добор: cycle to the next command-capable host and
        // list ITS live tasks. Detached (wave 747): the picker stays with
        // its current tasks; the answer refills it in the drain — same
        // host only (a cycled-away picker is not resurrected). The query
        // rides across hosts (the intent survives the switch; the drain
        // reseats the cursor onto the shown set of the fresh list).
        KeyCode::Tab if !p.typing => {
            if let Some(next) = crate::src_picker::next_host(&p.hosts, &p.agent) {
                // The picker advances AT ONCE — the header names the host
                // whose tasks are on the way; the answer refills it in the
                // drain (same host only: a cycled-away picker is not fed).
                if let Some(i) = p.hosts.iter().position(|h| *h == next) {
                    p.host_idx = i;
                }
                p.agent = next.clone();
                if let Err(e) = ui.send_only_check(&next) {
                    toast(ui, format!("{next}: {e:#}"), true);
                } else {
                    // The wait-state is SHARED across the picker's two
                    // doors (wave 1315): the Tab ask rides the same
                    // src_pending the form's `p` fires — a quick g→p on
                    // the same host speaks "already fetching" instead of
                    // double-firing the wire.
                    ui.src_pending = Some(next.clone());
                    let host = next.clone();
                    spawn_wire_job(ui, next.as_str(), Command::TaskList, move |outcome| {
                        JobDone::HostTasks {
                            agent: host,
                            outcome,
                        }
                    });
                }
            }
        }
        _ if p.typing => {
            // The editor owns the keyboard while typing (the 795 family):
            // printable, Backspace/Delete, ←/→ caret, the ctrl-chords, space.
            // An edit that filtered the cursor's row out reseats it onto the
            // first shown row — a cursor on an invisible row is a lie.
            p.query.handle_key(key);
            shown_idx = shown(&p.tasks, p.query.as_str());
            p.cursor = crate::wf_filter::shown_reseat(&shown_idx, p.cursor);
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
    // The cap is DISPLAY COLUMNS (the 868/872 discipline): a wide-glyph
    // label painted up to twice its char budget, and the picker's row-wrap
    // budget (`SRC_ROW_W`) lied with it — on a narrow popup the window
    // showed rows the fold then ate. A glyph straddling the cut drops —
    // пол-глифа не красимая правда; ASCII keeps the byte-for-byte old
    // contract (width == chars there, so a 40-column cut IS the old
    // 40-char cut).
    if unicode_width::UnicodeWidthStr::width(one_line.as_str()) > 40 {
        let mut cut = String::new();
        let mut w = 0usize;
        for ch in one_line.chars() {
            let cw = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
            if w + cw > 40 {
                break;
            }
            cut.push(ch);
            w += cw;
        }
        format!("{cut} …")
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

/// How many task rows fit the popup on THIS terminal (wave 868): the
/// popup is content-sized, but a short terminal CLAMPS it — and the
/// chrome wraps at a narrow width (the header alone is ~90 chars). The
/// budget subtracts that overhead WRAPPED at the narrowest plausible
/// popup (the elastic floor), never as a row constant: an uncounted wrap
/// is a clipped tail and a cursor walking rows nobody painted.
/// The task row's painted ceiling: the `NN ● ` prefix (6 with a 3-digit
/// rank), the label capped at 40 columns + ` …` (task_label), the ` ✓`
/// tick. `rows_budget` counts each task row's DISPLAY height from it —
/// the 870 hits contract: the wrap budget speaks the rows' painted
/// widths, not a per-row-constant lie.
const SRC_ROW_W: usize = 6 + 42 + 2;
/// The header's painted width (`pick sources from <host> (n/m) — / …`).
const SRC_HEADER_W: usize = 90;

pub(crate) fn rows_budget(area_h: u16, area_w: u16) -> usize {
    // The popup's REAL inner width (picker_popup): the elastic 60% is the
    // floor, the content can widen it, the area clamps. The old math
    // budgeted the elastic floor alone — the chrome was over-counted
    // there (safe), but the task rows' own wrap went UNcounted: a
    // wide-glyph label doubled its row and the fold ate the keys line.
    let aw = usize::from(area_w);
    let elastic = (aw * 60 / 100).max(6);
    let content = (SRC_ROW_W.max(SRC_HEADER_W) + 2).min(aw);
    let iw = elastic.max(content).saturating_sub(2).max(1);
    let header = SRC_HEADER_W.div_ceil(iw).max(1);
    let keys = 64usize.div_ceil(iw).max(1);
    let filter = 2; // the query line (padded to ~70; wraps on a narrow popup)
    let picked = 1; // `picked: …`
    let blanks = 3; // separators
    let counter = 1; // `… N of M`, when it appears
    let rr = SRC_ROW_W.div_ceil(iw).max(1); // each task row's display height
    let overhead = header + keys + filter + picked + blanks + counter;
    ((usize::from(area_h).saturating_sub(2)).saturating_sub(overhead) / rr).clamp(1, TASKS_VISIBLE)
}

pub(crate) fn picker_rows_in(
    p: &SrcPickerState,
    budget: usize,
) -> (&'static str, Vec<Line<'static>>) {
    // The shown set under the query — every row, the counter and the tail
    // speak THIS set (the 792–806 family: the filter line carries the
    // N-of-M against the full list).
    let shown_idx = shown(&p.tasks, p.query.as_str());
    let n = shown_idx.len();
    // The host counter tells the truth: with zero command-capable hosts
    // the header reads (0/0), not a clamped (1/1) pretending there is
    // something to cycle (wave 153's honesty class).
    let host_total = p.hosts.len();
    let host_now = if host_total == 0 { 0 } else { p.host_idx + 1 };
    // The keys SPEAK THE STATE (the journal's typed footer grammar):
    // under the caret tab/toggle/g are dead (they gate on `!typing`).
    let keys = if p.typing {
        "letters filter · ←/→ caret · ⏎ keep · esc cancel"
    } else {
        "/ filter · tab next host · ⏎ toggle · g done · esc cancel"
    };
    let mut rows: Vec<Line> = vec![Line::from(format!(
        " pick sources from {} ({}/{}) — {keys}",
        p.agent, host_now, host_total
    ))];
    // The filter line (the 792–806 family): the caret rides ITS position
    // while typing; an applied-but-idle filter claims no caret (the 794
    // rule); the counter keeps its columns however long the query grows.
    let suffix = if p.query.as_str().is_empty() && !p.typing {
        "( / filters — prompt/id )".to_string()
    } else {
        format!("  ·  {} of {}", n, p.tasks.len())
    };
    rows.push(Line::from(crate::filter_line::filter_line_spans(
        "filter ▏ ",
        &p.query,
        &suffix,
        70,
        p.typing,
    )));
    rows.push(Line::from(Span::styled(
        format!("picked: {}", format_sources(&p.picked)),
        Style::new().fg(PAL.subtext),
    )));
    rows.push(Line::from(""));
    if n == 0 {
        // The words name the CAUSE (the 153 class, caught live on a fresh
        // host: `(no tasks match "")` blamed a filter that wasn't there —
        // the host simply lists nothing). An empty query matches
        // EVERYTHING, so an empty shown set means the host has no tasks:
        // the drain toast's own words, one vocabulary. A typed query that
        // matches nothing keeps the match words.
        let cause = if p.query.as_str().trim().is_empty() {
            format!("(no tasks on {} yet — arm via --src a:t)", p.agent)
        } else {
            format!("(no tasks match {:?})", p.query.as_str())
        };
        rows.push(Line::from(Span::styled(
            cause,
            Style::new().fg(PAL.subtext),
        )));
    } else {
        let rank = crate::wf_filter::shown_rank(&shown_idx, p.cursor).unwrap_or(0);
        let height = budget.min(n);
        // The cursor rides mid-window when the window is tall (8 rows of
        // head); a short terminal's window keeps it IN frame instead —
        // the margin shrinks with the budget, never past the window end.
        let start = rank.saturating_sub(8.min(budget.saturating_sub(1)));
        for (off, &i) in shown_idx.iter().skip(start).take(height).enumerate() {
            let t = &p.tasks[i];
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
                // Row numbers speak the SHOWN rank (the 805 model-picker
                // rule): the number is the position in what you see.
                Span::styled(
                    format!("{:>2} {mark} ", start + off + 1),
                    Style::new().fg(PAL.subtext),
                ),
                Span::styled(format!("{label}{tick}"), style),
            ]));
        }
        if n > start + height {
            // The tail counts what the window actually covers — clamped to
            // the shown list (the wave-153 honesty class); the filter line
            // carries the N-of-M against the full list.
            let seen = (start + height).min(n);
            rows.push(Line::from(Span::styled(
                format!("… {seen} of {n}"),
                Style::new().fg(PAL.subtext),
            )));
        }
    }
    rows.push(Line::from(""));
    // The hint speaks the state too (one dictionary with the header):
    // under the caret only the editor's verbs act.
    rows.push(Line::from(Span::styled(
        if p.typing {
            "letters feed the filter · ⏎ keep · esc cancel".to_string()
        } else {
            "⏎ toggle a task · g merge into src · PgUp/PgDn page · esc cancel".to_string()
        },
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
            query: crate::text_editor::TextEditor::new("", true),
            typing: false,
            win: 0,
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
    fn the_header_and_hint_speak_the_typing_state_not_the_idle_verbs() {
        // The 841 grammar on the picker's own mouths (the journal's typed
        // footer): under the caret tab/toggle/g are DEAD (they gate on
        // `!typing`) — the words name what acts NOW, the idle words
        // return when the caret leaves.
        let mut p = picker_state(vec![task(
            "t1",
            "build",
            drover_core::remote_agents_shared::TaskStatus::Running,
        )]);
        p.typing = true;
        let (_, rows) = picker_rows_in(&p, TASKS_VISIBLE);
        let header = rows[0].to_string();
        assert!(
            header.contains("letters filter · ←/→ caret · ⏎ keep"),
            "the typing words: {header}"
        );
        for dead in ["tab next host", "⏎ toggle", "g done"] {
            assert!(
                !header.contains(dead),
                "idle verb under the caret: {header}"
            );
        }
        let hint = rows
            .iter()
            .map(|l| l.to_string())
            .find(|l| l.contains("letters feed the filter"))
            .expect("the hint line");
        assert!(
            hint.contains("⏎ keep") && hint.contains("esc cancel"),
            "the hint speaks the state too: {hint}"
        );
        // The idle mouths return when the caret leaves.
        let p = picker_state(vec![task(
            "t1",
            "build",
            drover_core::remote_agents_shared::TaskStatus::Running,
        )]);
        let (_, rows) = picker_rows_in(&p, TASKS_VISIBLE);
        let header = rows[0].to_string();
        assert!(
            header.contains("tab next host") && header.contains("⏎ toggle"),
            "the idle words survive the caret's leave: {header}"
        );
        let hint = rows
            .iter()
            .map(|l| l.to_string())
            .find(|l| l.contains("PgUp/PgDn page"))
            .expect("the idle hint");
        assert!(hint.contains("g merge into src"), "the idle hint: {hint}");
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
            query: crate::text_editor::TextEditor::new("", true),
            win: 0,
            typing: false,
        };
        let (title, rows) = picker_rows_in(&p, TASKS_VISIBLE);
        assert_eq!(title, " pick sources ");
        assert!(
            rows[0].to_string().contains("(0/0)"),
            "zero hosts reads (0/0): {}",
            rows[0]
        );
        p.hosts = vec!["local".into(), "web-1".into()];
        p.host_idx = 1;
        let (title, rows) = picker_rows_in(&p, TASKS_VISIBLE);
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
        let (_title, rows) = picker_rows_in(&p, TASKS_VISIBLE); // pre-fix: panics right here
                                                                // rows: header, filter line, picked, blank, then the task rows.
        let row = rows[4].to_string();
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
        let (_title, rows) = picker_rows_in(&p, TASKS_VISIBLE);
        let row = rows[4].to_string();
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

    /// THE wave-873 pin: the cap is DISPLAY COLUMNS. A 41-glyph CJK
    /// label rode 82 columns into a row whose wrap budget counts 42 —
    /// the fold ate the keys line on a short popup (the window showed
    /// rows nobody painted). A glyph straddling the cut drops; cyrillic
    /// rides the same column cap as CJK.
    #[test]
    fn task_label_caps_wide_glyphs_at_columns() {
        let label = task_label(&"长".repeat(41));
        let w = unicode_width::UnicodeWidthStr::width(label.as_str());
        assert_eq!(w, 42, "20 glyphs + ` …` = 42 columns, not 82: {label:?}");
        assert!(label.ends_with(" …"), "the cut names itself: {label:?}");
        let mixed = task_label(&format!("x{}", "и".repeat(60))); // 121 columns
        assert!(
            unicode_width::UnicodeWidthStr::width(mixed.as_str()) <= 42,
            "cyrillic rides the same column cap: {mixed:?}"
        );
    }

    /// The wrap budget speaks the rows' painted widths (the 870 hits
    /// contract): the standard keeps the const, 60×16 keeps its honest 3,
    /// and where each capped row wraps to 2 display rows (the popup's
    /// inner under SRC_ROW_W) the window halves instead of walking rows
    /// nobody painted.
    #[test]
    fn rows_budget_counts_the_task_rows_wrap() {
        assert_eq!(
            rows_budget(44, 150),
            TASKS_VISIBLE,
            "the standard geometry keeps the const"
        );
        assert_eq!(
            rows_budget(16, 60),
            3,
            "60×16: the exact chrome leaves 3 task rows (the 869 pin's geometry)"
        );
        // iw 56: a capped row (50) fits one display row → 7 tasks.
        assert_eq!(rows_budget(20, 58), 7, "rows fit → the body splits whole");
        // iw 42: a capped row wraps to 2 display rows → the window halves.
        assert_eq!(
            rows_budget(20, 44),
            3,
            "rows wrap → the budget counts their display heights, not 1 apiece"
        );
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
            win: 0,
            query: crate::text_editor::TextEditor::new("", true),
            typing: false,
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

    // --- wave 806: the filter is a real editor (the 792–806 family) -----

    fn key(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::NONE)
    }

    fn three_tasks() -> Vec<drover_core::remote_agents_shared::AutonomousTask> {
        vec![
            task("t1", "task one alpha", TaskStatus::Running),
            task("t2", "task two beta", TaskStatus::Queued),
            task("t3", "task three gamma", TaskStatus::Done),
        ]
    }

    /// The matcher rides the words the ROW shows (the 805 lesson: the
    /// filter must never match machinery the operator cannot see — here
    /// the dispatch header's uuid) plus the task's id, the handle the
    /// journal speaks (`task <id> ended …`).
    #[test]
    fn task_matches_rides_the_visible_words_and_the_id() {
        let headered = task(
            "da500db6-1ee0",
            "[workflow 73c21f5f-1ee0-4875-912b-fb90cd6ab4da | w806 | iteration 1/1]\n\nпокажи список файлов",
            TaskStatus::Running,
        );
        assert!(task_matches(&headered, "w806"), "the workflow NAME rides");
        assert!(
            task_matches(&headered, "список"),
            "the body rides (case-insensitive, cyrillic)"
        );
        assert!(
            !task_matches(&headered, "73c21f5f"),
            "the uuid is machinery and never matches"
        );
        assert!(
            task_matches(&headered, "da50"),
            "the id — the journal's handle — rides"
        );
        let plain = task("t-1", "build backend", TaskStatus::Done);
        assert!(task_matches(&plain, "BUILD"), "case-insensitive");
        assert!(task_matches(&plain, "   "), "blank query matches all");
        assert!(!task_matches(&plain, "frontend"), "a miss is a miss");
    }

    /// Drive the picker through a real `Ui` — the keys land through
    /// `picker_key`, the modal comes back or not.
    fn press_picker(ui: &mut Ui, c: KeyCode) {
        if let Some(Modal::SrcPicker(p)) = ui.modal.take() {
            picker_key(ui, p, &key(c)).unwrap();
        } else {
            panic!("the picker must still be open, got {:?}", ui.modal);
        }
    }

    /// `/` starts typing; printed letters feed the QUERY, not the verbs —
    /// `g` filters instead of merging, the shown set narrows and the
    /// cursor stays on a visible row.
    #[test]
    fn slash_starts_typing_and_letters_feed_the_query_not_the_verbs() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let mut p = picker_state(three_tasks());
        p.cursor = 1; // "task two beta"
        ui.modal = Some(Modal::SrcPicker(p));
        press_picker(&mut ui, KeyCode::Char('/'));
        {
            let Modal::SrcPicker(p) = ui.modal.clone().unwrap() else {
                unreachable!()
            };
            assert!(p.typing, "`/` opens the filter");
        }
        press_picker(&mut ui, KeyCode::Char('t'));
        press_picker(&mut ui, KeyCode::Char('w'));
        press_picker(&mut ui, KeyCode::Char('o'));
        {
            let Modal::SrcPicker(p) = ui.modal.clone().unwrap() else {
                unreachable!()
            };
            assert_eq!(p.query.as_str(), "two", "the letters feed the editor");
            assert!(p.typing, "still typing");
            // The shown set narrowed to the matching row and the cursor —
            // which named full-index 1 — is NOT stranded on a hidden row.
            let shown_idx = shown(&p.tasks, p.query.as_str());
            assert_eq!(shown_idx, vec![1], "only `task two beta` matches");
            assert_eq!(p.cursor, 1, "the cursor still names the shown row");
        }
        // `g` while typing is a LETTER in the query, never a merge.
        press_picker(&mut ui, KeyCode::Char('g'));
        {
            let Modal::SrcPicker(p) = ui.modal.clone().unwrap() else {
                unreachable!()
            };
            assert_eq!(p.query.as_str(), "twog", "g fed the editor");
        }
        assert!(
            matches!(ui.modal, Some(Modal::SrcPicker(_))),
            "no merge, no form — the picker stays"
        );
    }

    /// ⏎ while typing APPLIES the filter (caret leaves, query kept) and
    /// never toggles a task from the filter line (the 794 rule).
    #[test]
    fn enter_applies_the_filter_and_never_toggles_from_the_filter_line() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let mut p = picker_state(three_tasks());
        p.cursor = 1;
        p.query = TextEditor::new("two", true);
        p.typing = true;
        ui.modal = Some(Modal::SrcPicker(p));
        press_picker(&mut ui, KeyCode::Enter);
        let Modal::SrcPicker(p) = ui.modal.clone().unwrap() else {
            unreachable!()
        };
        assert!(!p.typing, "the caret left the filter");
        assert_eq!(p.query.as_str(), "two", "the filter is kept");
        assert!(
            p.picked.is_empty(),
            "Enter on the filter line toggles nothing"
        );
    }

    /// After the filter is applied, ⏎ toggles the SHOWN row — the full
    /// list's row 0 stays untouched even though the cursor sits on a
    /// filtered list whose first visible row is not list row 0.
    #[test]
    fn toggle_after_apply_takes_the_shown_row() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let mut p = picker_state(three_tasks());
        p.query = TextEditor::new("gamma", true); // shown = full index 2
        p.cursor = 2;
        ui.modal = Some(Modal::SrcPicker(p));
        press_picker(&mut ui, KeyCode::Enter);
        {
            let Modal::SrcPicker(p) = ui.modal.clone().unwrap() else {
                unreachable!()
            };
            assert_eq!(
                p.picked,
                vec![drover_core::SourceRef {
                    agent: "local".into(),
                    task: "t3".into()
                }],
                "the SHOWN row toggled, not full-index 0"
            );
        }
        // space toggles the shown row out again (the same judge).
        press_picker(&mut ui, KeyCode::Char(' '));
        let Modal::SrcPicker(p) = ui.modal.clone().unwrap() else {
            unreachable!()
        };
        assert!(p.picked.is_empty(), "space un-toggled the shown row");
    }

    /// Esc closes the picker ALWAYS — mid-typing too — and the VISIBLE
    /// arm form comes back (the invisible-modal invariant).
    #[test]
    fn esc_mid_typing_returns_to_the_arm_form() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let mut p = picker_state(three_tasks());
        p.typing = true;
        p.query = TextEditor::new("ga", true);
        ui.modal = Some(Modal::SrcPicker(p));
        press_picker(&mut ui, KeyCode::Esc);
        assert!(
            matches!(ui.modal, Some(Modal::ArmForm(_))),
            "esc mid-typing returns to the form, got {:?}",
            ui.modal
        );
    }

    /// Home/End walk the SHOWN set's ends (g is merge, so the ends ride
    /// Home/End next to PgUp/PgDn — the same rule the board uses).
    #[test]
    fn home_and_end_walk_the_shown_ends() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let mut p = picker_state(three_tasks());
        // "task t" matches "task two beta" and "task three gamma" — NOT
        // "task one alpha" ("task one" has no second word starting with t).
        // The shown set is [1, 2]; the ends ride exactly that set.
        p.query = TextEditor::new("task t", true);
        assert_eq!(
            shown(&p.tasks, p.query.as_str()),
            vec![1, 2],
            "fixture honesty: the shown set is the two matching rows"
        );
        p.cursor = 1;
        ui.modal = Some(Modal::SrcPicker(p));
        press_picker(&mut ui, KeyCode::End);
        {
            let Modal::SrcPicker(p) = ui.modal.clone().unwrap() else {
                unreachable!()
            };
            assert_eq!(p.cursor, 2, "End = the last SHOWN row");
        }
        press_picker(&mut ui, KeyCode::Home);
        let Modal::SrcPicker(p) = ui.modal.clone().unwrap() else {
            unreachable!()
        };
        assert_eq!(p.cursor, 1, "Home = the first SHOWN row");
    }

    /// The render speaks the filter honestly: the filter line carries the
    /// caret while typing and the honest `N of M` against the FULL list;
    /// a query matching nothing says so in words (wave 153) and shows no
    /// task rows.
    #[test]
    fn render_speaks_the_filter_honestly() {
        // Typing: caret glyph on the filter line, honest counter.
        let mut p = picker_state(three_tasks());
        p.typing = true;
        p.query = TextEditor::new("beta", true);
        let (_t, rows) = picker_rows_in(&p, TASKS_VISIBLE);
        let filter = rows[1].to_string();
        assert!(filter.contains("filter ▏ "), "the filter line: {filter}");
        assert!(
            filter.contains('▕'),
            "the caret rides while typing: {filter}"
        );
        assert!(filter.contains("1 of 3"), "honest counter: {filter}");
        let task_row = rows[4].to_string();
        assert!(
            task_row.contains("task two beta"),
            "the shown row rides: {task_row}"
        );
        // Applied: no caret claims the line, the counter stays.
        p.typing = false;
        let (_t, rows) = picker_rows_in(&p, TASKS_VISIBLE);
        let filter = rows[1].to_string();
        assert!(!filter.contains('▕'), "an applied filter claims no caret");
        assert!(filter.contains("1 of 3"), "the counter stays: {filter}");
        // Nothing matches: words, not rows (the 153 honesty class).
        p.query = TextEditor::new("zzz", true);
        let (_t, rows) = picker_rows_in(&p, TASKS_VISIBLE);
        let joined: Vec<String> = rows.iter().map(|l| l.to_string()).collect();
        assert!(
            joined.iter().any(|l| l.contains("(no tasks match")),
            "honest empty: {joined:?}"
        );
        assert!(
            !joined.iter().any(|l| l.contains("task two")),
            "no task rows under an empty shown set: {joined:?}"
        );
    }

    /// The empty set names its CAUSE (the 864 live find): an empty query
    /// matches EVERYTHING, so an empty shown set on an idle filter means
    /// the HOST lists no tasks — the drain toast's own words. `(no tasks
    /// match "")` blamed a filter that wasn't there.
    #[test]
    fn an_empty_set_on_an_idle_filter_blames_the_host_not_a_filter() {
        // A fresh host: no tasks at all, no filter typed.
        let p = picker_state(vec![]);
        let (_t, rows) = picker_rows_in(&p, TASKS_VISIBLE);
        let joined: Vec<String> = rows.iter().map(|l| l.to_string()).collect();
        assert!(
            joined
                .iter()
                .any(|l| l.contains("(no tasks on local yet — arm via --src a:t)")),
            "the host's own emptiness speaks: {joined:?}"
        );
        assert!(
            !joined.iter().any(|l| l.contains("no tasks match")),
            "no filter — no match words: {joined:?}"
        );
        // A typed query that matches nothing keeps the match words.
        let mut p = picker_state(vec![task("t1", "build backend", TaskStatus::Done)]);
        p.query = TextEditor::new("zzz", true);
        let (_t, rows) = picker_rows_in(&p, TASKS_VISIBLE);
        let joined: Vec<String> = rows.iter().map(|l| l.to_string()).collect();
        assert!(
            joined
                .iter()
                .any(|l| l.contains("(no tasks match \"zzz\")")),
            "a real filter miss speaks the match words: {joined:?}"
        );
    }

    /// A refill (the Tab drain, same host) KEEPS the query and reseats the
    /// cursor onto the shown set — the landing names a visible row even
    /// when the fresh list's row 0 is filtered out.
    #[test]
    fn a_refill_keeps_the_query_and_reseats_onto_the_shown_set() {
        use drover_core::remote_agents_shared::CommandResult;
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let mut p = picker_state(three_tasks());
        p.query = TextEditor::new("gamma", true); // only full-index 2 shows
        p.typing = false;
        ui.modal = Some(Modal::SrcPicker(p));
        // The fresh list's row 0 ("task one") does NOT match the query.
        ui.job_tx
            .send(JobDone::HostTasks {
                agent: "local".into(),
                outcome: Ok(CommandResult::TaskList {
                    tasks: three_tasks(),
                }),
            })
            .unwrap();
        ui.drain_until(&|ui| matches!(&ui.modal, Some(Modal::SrcPicker(p)) if p.cursor == 2));
        let Modal::SrcPicker(p) = ui.modal.clone().unwrap() else {
            unreachable!()
        };
        assert_eq!(p.query.as_str(), "gamma", "the query survives the refill");
        assert_eq!(
            p.cursor, 2,
            "the cursor landed on the shown row, not on hidden row 0"
        );
    }

    // --- wave 864 → 1316: the drain refusals keep the form --------------
    // Wave 864 defended the form under the believed take-dispatch: the
    // press "emptied the modal's own editors", so the job carried a
    // snapshot and the refusals put it back. The dispatch is a CLONE
    // (ui.rs swallow) — the modal's editors were never emptied, and the
    // carried snapshot became a corpse that could resurrect text the
    // operator had already out-typed (and a submitted form's corpse over
    // a fresh one). Wave 1316: the drain reads the CURRENT form and the
    // landing is gated on the wait still being THIS ask's.

    /// The live arm form while the wire flies.
    fn live_form(name: &str) -> crate::ui::ArmFormData {
        crate::ui::ArmFormData {
            field: 8,
            name: crate::text_editor::TextEditor::new(name, true),
            dst: crate::text_editor::TextEditor::new("local", true),
            prompt: crate::text_editor::TextEditor::new("say ok", true),
            verify: crate::text_editor::TextEditor::new("", true),
            verify_on: crate::text_editor::TextEditor::new("", true),
            max_iter: crate::text_editor::TextEditor::new("", true),
            wake_in: crate::text_editor::TextEditor::new("", true),
            join_any: false,
            gate: false,
            src: crate::text_editor::TextEditor::new("", true),
        }
    }

    /// The open path's answer is an EMPTY task list: the drain speaks its
    /// words and keeps the LIVE form whole — the form the operator is in
    /// is the truth of what was typed (wave 1316); there is nothing to
    /// "put back" (the modal never left).
    #[test]
    fn a_no_tasks_answer_speaks_and_keeps_the_live_form() {
        use drover_core::remote_agents_shared::CommandResult;
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        ui.modal = Some(Modal::ArmForm(live_form("w1316live")));
        ui.src_pending = Some("local".into());
        ui.job_tx
            .send(JobDone::HostTasks {
                agent: "local".into(),
                outcome: Ok(CommandResult::TaskList { tasks: vec![] }),
            })
            .unwrap();
        ui.drain_until_toast("no tasks on local");
        let Some(Modal::ArmForm(f)) = &ui.modal else {
            panic!("the live form stays, got {:?}", ui.modal)
        };
        assert_eq!(
            f.name.trim(),
            "w1316live",
            "the LIVE form's own data survives the refusal"
        );
        assert!(ui.src_pending.is_none(), "the answer ended the wait");
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("no tasks on local yet")),
            "the refusal speaks: {:?}",
            ui.toasts.last().map(|t| t.text())
        );
    }

    /// A FAILED task list (the host erred) keeps the live form too — and
    /// a surface the operator replaced is never resurrected: the words
    /// speak, the Journal stays the Journal.
    #[test]
    fn a_failed_task_list_keeps_the_form_up_and_resurrects_nothing() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        ui.modal = Some(Modal::ArmForm(live_form("w1316live")));
        ui.src_pending = Some("local".into());
        ui.job_tx
            .send(JobDone::HostTasks {
                agent: "local".into(),
                outcome: Err("host gone".into()),
            })
            .unwrap();
        ui.drain_until_toast("local: host gone");
        let Some(Modal::ArmForm(f)) = &ui.modal else {
            panic!("the live form stays, got {:?}", ui.modal)
        };
        assert_eq!(f.name.trim(), "w1316live", "the LIVE form rides");
        assert!(ui.src_pending.is_none(), "the error ended the wait");
        // The replaced surface: the same answer lands, nothing resurrects.
        ui.modal = Some(Modal::Journal {
            entries: Vec::new(),
            query: TextEditor::new("", true),
            cursor: 0,
            can_stop: false,
            can_read: false,
            hx: 0,
        });
        ui.job_tx
            .send(JobDone::HostTasks {
                agent: "local".into(),
                outcome: Err("host gone again".into()),
            })
            .unwrap();
        ui.drain_until_toast("local: host gone again");
        assert!(
            matches!(ui.modal, Some(Modal::Journal { .. })),
            "a closed/replaced surface is never resurrected, got {:?}",
            ui.modal
        );
    }
}
