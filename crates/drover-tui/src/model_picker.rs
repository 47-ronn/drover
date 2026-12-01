//! The model picker (`m` on a host CLI): the host's LIVE model list
//! (`opencode models` over the wire) — the keys and the rendering.
//!
//! BACKLOG #15 lives here twice: while the list job is in flight the keys
//! refuse to move over an empty list and the render shows ONE honest
//! loading row — not an empty list pretending to be the host's answer.

use crate::ui::{toast, Modal, Ui, PAL};
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent};
use drover_core::models::{self, AgentKind};
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};

/// The picker's whole state — the modal variant carries it as one named
/// struct (the `SrcPickerState` precedent), so the keys fn takes it whole
/// instead of six loose parameters.
#[derive(Debug, Clone)]
pub(crate) struct ModelPickerState {
    pub agent: String,
    pub kind: AgentKind,
    pub models: Vec<String>,
    pub current: Option<String>,
    pub cursor: usize,
    /// The `opencode models` job id while the list is in flight.
    pub job: Option<u64>,
}

/// The picker's keys: j/k move (never on an empty/loading list),
/// ⏎ sets the cursor model on the host, a letter jumps to its first
/// prefix match, esc cancels.
pub(crate) fn picker_key(ui: &mut Ui, p: ModelPickerState, key: &KeyEvent) -> Result<()> {
    let ModelPickerState {
        agent,
        kind,
        models: list,
        current,
        cursor,
        job,
    } = p;
    let n = list.len();
    // BACKLOG #15: while the list loads (or is somehow empty) there
    // is nothing to move over or pick — j/k must not underflow on
    // n == 0, and Enter must not write an empty model.
    let loading = job.is_some();
    let mut c = cursor;
    // Esc/⏎ close the picker — the re-create at the bottom of this arm
    // must not resurrect it (that made the picker unclosable: it kept
    // swallowing every key while looking like a normal screen).
    let mut closed = false;
    match key.code {
        KeyCode::Esc => {
            ui.modal = None;
            closed = true;
        }
        KeyCode::Down | KeyCode::Char('j') if !loading && n > 0 => c = (c + 1).min(n - 1),
        KeyCode::Up | KeyCode::Char('k') if !loading && n > 0 => c = c.saturating_sub(1),
        KeyCode::Enter => {
            ui.modal = None;
            closed = true;
            let pick = list.get(c).cloned();
            let Some(pick) = pick else {
                return Ok(());
            };
            let det = models::detect(&models::ReqCmd(&ui.req), &agent)
                .ok()
                .and_then(|l| l.into_iter().find(|d| d.kind == kind))
                .unwrap_or(models::Detected {
                    kind,
                    home: String::new(),
                });
            match models::set_model(&models::ReqCmd(&ui.req), &agent, &det, &pick) {
                Ok(()) => toast(ui, format!("{} model → {}", kind.as_str(), pick), false),
                Err(e) => toast(ui, format!("set model: {e}"), true),
            }
        }
        _ => {
            // Filter-as-you-type? v0: keep the cursor model simple.
            // Any char jumps to the first match: prefix first (the
            // unprefixed case), then SUBSTRING (wave 129's honest note:
            // every model here is `opencode/…` — a bare letter can never
            // prefix-match, the hint promised a jump that could not
            // happen). No match: the cursor stays.
            if let KeyCode::Char(ch) = key.code {
                if let Some(pos) = jump_to(&list, ch) {
                    c = pos;
                }
            }
            ui.modal = Some(Modal::ModelPicker(ModelPickerState {
                agent,
                kind,
                models: list,
                current,
                cursor: c,
                job,
            }));
            return Ok(());
        }
    }
    if !closed {
        ui.modal = Some(Modal::ModelPicker(ModelPickerState {
            agent,
            kind,
            models: list,
            current,
            cursor: c,
            job,
        }));
    }
    Ok(())
}

/// The picker's rows: the honest loading row while the job is in flight,
/// else the windowed list (cursor highlighted, the ● current-model mark,
/// the `… N of M` tail and the letter-jump hint).
pub(crate) fn picker_rows(
    kind: &AgentKind,
    list: &[String],
    current: Option<&String>,
    cursor: usize,
    job: Option<u64>,
) -> (&'static str, Vec<Line<'static>>) {
    if job.is_some() {
        return (
            " pick a model ",
            vec![
                Line::from(format!(
                    " {} models — loading from the host…",
                    kind.as_str()
                )),
                Line::from(""),
                Line::from(Span::styled("esc cancel", Style::new().fg(PAL.subtext))),
            ],
        );
    }
    // A scrollable list of the host's LIVE models (opencode models),
    // the cursor row highlighted; the current model marked.
    let height = 12usize.min(list.len());
    let start = cursor.saturating_sub(height / 2);
    let mut rows: Vec<Line> = vec![Line::from(format!(
        " {} models — j/k move · ⏎ set · esc cancel",
        kind.as_str()
    ))];
    if let Some(cur) = current {
        rows.push(Line::from(Span::styled(
            format!("current: {cur}"),
            Style::new().fg(PAL.subtext),
        )));
    }
    rows.push(Line::from(""));
    for (i, m) in list.iter().enumerate().skip(start).take(height) {
        let sel = i == cursor;
        let style = if sel {
            Style::new().fg(PAL.accent).bold()
        } else {
            Style::new().fg(PAL.text)
        };
        let mark = if Some(m) == current { " ●" } else { "" };
        rows.push(Line::from(vec![
            Span::styled(format!("{:>4} ", i + 1), Style::new().fg(PAL.subtext)),
            Span::styled(format!("{m}{mark}"), style),
        ]));
    }
    if list.len() > height {
        rows.push(Line::from(Span::styled(
            format!("… {} of {}", start + height, list.len()),
            Style::new().fg(PAL.subtext),
        )));
    }
    rows.push(Line::from(""));
    rows.push(Line::from(Span::styled(
        "type a letter to jump to its first match",
        Style::new().fg(PAL.subtext),
    )));
    (" pick a model ", rows)
}

/// The letter-jump: the first model matching `ch` — prefix first (the
/// unprefixed case), then SUBSTRING (wave 129's honest note: every model
/// here is `opencode/…`, a bare letter can never prefix-match, the hint
/// promised a jump that could not happen). `None`: no match, keep the
/// cursor.
fn jump_to(list: &[String], ch: char) -> Option<usize> {
    let needle = ch.to_lowercase().to_string();
    // The MODEL name only (after the provider slash) — the provider
    // itself must never match ("opencode" contains 'd', 'e', 'n'…).
    let name = |m: &String| m.rsplit('/').next().unwrap_or(m).to_lowercase();
    list.iter()
        .position(|m| name(m).starts_with(&needle))
        .or_else(|| list.iter().position(|m| name(m).contains(&needle)))
}

#[cfg(test)]
mod jump_tests {
    use super::*;

    #[test]
    fn a_letter_jumps_to_the_first_substring_match() {
        let list: Vec<String> = [
            "opencode/beam-free",
            "opencode/big-pickle",
            "opencode/deepseek-v4",
        ]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
        assert_eq!(jump_to(&list, 'd'), Some(2), "d jumps to deepseek");
    }

    #[test]
    fn prefix_match_wins_over_substring() {
        let list: Vec<String> = ["opencode/beam-free", "opencode/big-pickle", "opencode/bolt"]
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        assert_eq!(jump_to(&list, 'b'), Some(0), "the first match wins");
    }

    #[test]
    fn no_match_keeps_the_cursor() {
        let list: Vec<String> = [
            "opencode/beam-free".to_string(),
            "opencode/big-pickle".to_string(),
        ]
        .to_vec();
        assert_eq!(jump_to(&list, 'z'), None);
    }
}
