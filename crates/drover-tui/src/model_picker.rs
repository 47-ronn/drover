//! The model picker (`m` on a host CLI): the host's LIVE model list
//! (`opencode models` over the wire) — the keys and the rendering.
//!
//! BACKLOG #15 lives here twice: while the list job is in flight the keys
//! refuse to move over an empty list and the render shows ONE honest
//! loading row — not an empty list pretending to be the host's answer.

use crate::ui::{toast, JobDone, Modal, Ui, PAL};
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
    /// The type-to-filter query (the 792–796 family, here too): `/`
    /// starts typing, the verbs gate on `!typing`, the shown rows are
    /// `model_matches` over the full list.
    pub query: crate::text_editor::TextEditor,
    pub typing: bool,
}

/// How many model rows the window shows (`picker_rows` windows around the
/// cursor by the same number) — one PgUp/PgDn step moves the cursor by
/// exactly this page. Letters stay the wave-129 letter-jump, so the ends
/// ride paging alone here.
pub(crate) const MODELS_VISIBLE: usize = 12;

/// The picker's keys: j/k move over the SHOWN rows (never on an empty/
/// loading list), PgUp/PgDn page (same guards), ⏎ sets the cursor model on
/// the host, a letter (NOT typing) jumps to its first prefix match, esc
/// cancels.
///
/// The filter (the 792–796 family, here too): `/` starts typing, every
/// printable key then feeds the query (the letter-jump gates on `!typing`
/// — nothing is lost, letters filter once you are typing), ⏎ keeps the
/// filter and leaves the caret, esc closes the picker ALWAYS — mid-typing
/// too (the modal invariant). The cursor stays an index into the FULL
/// model list and names a SHOWN row at every mutation point: an edit that
/// filtered the current model out reseats onto the first shown one.
///
/// The filter matches the model NAME after the provider slash (the
/// wave-129 honest rule: every model here is `provider/…` — matching the
/// whole string would make any letter inside the provider match
/// everything).
pub(crate) fn picker_key(ui: &mut Ui, p: ModelPickerState, key: &KeyEvent) -> Result<()> {
    let ModelPickerState {
        agent,
        kind,
        models: list,
        current,
        mut cursor,
        job,
        mut query,
        mut typing,
    } = p;
    // BACKLOG #15: while the list loads (or is somehow empty) there
    // is nothing to move over or pick — j/k must not underflow on
    // n == 0, and Enter must not write an empty model.
    let loading = job.is_some();
    // The shown set under the query AS IT STANDS — the nav verbs ride it;
    // the edit arm recomputes it after feeding the editor.
    let mut shown = shown_models(&list, query.as_str());
    // The same repair as the dialogs picker: the cursor names a SHOWN row
    // at every key, whatever brought the state here.
    cursor = crate::wf_filter::shown_reseat(&shown, cursor);
    // Esc/⏎ close the picker — the re-create at the bottom of this arm
    // must not resurrect it (that made the picker unclosable: it kept
    // swallowing every key while looking like a normal screen).
    let mut closed = false;
    match key.code {
        KeyCode::Esc => {
            ui.modal = None;
            closed = true;
        }
        KeyCode::Char('/') if !typing => typing = true,
        KeyCode::Down | KeyCode::Char('j') if !typing && !loading && !shown.is_empty() => {
            cursor = crate::wf_filter::shown_step(&shown, cursor, true);
        }
        KeyCode::Up | KeyCode::Char('k') if !typing && !loading && !shown.is_empty() => {
            cursor = crate::wf_filter::shown_step(&shown, cursor, false);
        }
        // A host can expose dozens of models — page the SHOWN list (the
        // wave-10 board pattern; the window in `picker_rows` is
        // MODELS_VISIBLE rows). NO g/G: the letters stay the wave-129
        // letter-jump when idle and feed the filter when typing.
        KeyCode::PageDown | KeyCode::PageUp if !typing && !loading && !shown.is_empty() => {
            cursor = crate::wf_filter::shown_page(
                &shown,
                cursor,
                MODELS_VISIBLE,
                key.code == KeyCode::PageDown,
            );
        }
        KeyCode::Enter => {
            if typing {
                // Keep the filter applied; the caret leaves it (the 794
                // rule — an applied filter claims no focus).
                typing = false;
            } else {
                ui.modal = None;
                closed = true;
                let pick = list.get(cursor).cloned();
                let Some(pick) = pick else {
                    return Ok(());
                };
                // Wave 822: the write is a wire read+write — it used to
                // ride ON the ⏎ (the console parked up to two reply bounds
                // after the picker closed). The press re-guards send-only
                // instantly, spawns the job, and the drain speaks the
                // verb's words (the 747 tail).
                if let Err(e) = ui.send_only_check(&agent) {
                    toast(ui, format!("models: {e}"), true);
                    return Ok(());
                }
                let (tx, req, aid, k, model) = (
                    ui.job_tx.clone(),
                    ui.req.clone(),
                    agent.clone(),
                    kind,
                    pick.clone(),
                );
                std::thread::spawn(move || {
                    let cmd = models::ReqCmd(&req);
                    let det = models::detect(&cmd, &aid)
                        .ok()
                        .and_then(|l| l.into_iter().find(|d| d.kind == kind))
                        .unwrap_or(models::Detected {
                            kind,
                            home: String::new(),
                            config_root: String::new(),
                            data_root: String::new(),
                        });
                    let outcome =
                        models::set_model(&cmd, &aid, &det, &model).map_err(|e| e.to_string());
                    let _ = tx.send(JobDone::ModelSet {
                        kind: k,
                        model,
                        outcome,
                    });
                });
            }
        }
        _ if typing => {
            // The editor owns the keyboard while typing (the 795 family):
            // printable, Backspace/Delete, ←/→ caret, the ctrl-chords. An
            // edit that filtered the cursor's model out reseats it onto
            // the first shown row — a cursor on an invisible row is a lie.
            query.handle_key(key);
            shown = shown_models(&list, query.as_str());
            cursor = crate::wf_filter::shown_reseat(&shown, cursor);
        }
        _ => {
            // Idle letters stay the wave-129 letter-jump: any char jumps
            // to the first match (prefix first, then SUBSTRING). No
            // match: the cursor stays.
            if let KeyCode::Char(ch) = key.code {
                if let Some(pos) = jump_to(&list, ch) {
                    cursor = pos;
                }
            }
        }
    }
    if !closed {
        ui.modal = Some(Modal::ModelPicker(ModelPickerState {
            agent,
            kind,
            models: list,
            current,
            cursor,
            job,
            query,
            typing,
        }));
    }
    Ok(())
}

/// The filter matches the model NAME after the provider slash — substring,
/// case-insensitive, the query trimmed (an empty query shows everything).
pub(crate) fn model_matches(m: &str, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let name = m.rsplit('/').next().unwrap_or(m);
    name.to_lowercase().contains(&q)
}

/// The shown rows under the query — indices into the full list, order
/// preserved (the family `shown_indices` walker).
pub(crate) fn shown_models(list: &[String], query: &str) -> Vec<usize> {
    crate::wf_filter::shown_indices(list, query, |m: &String, q| model_matches(m, q))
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
    query: &crate::text_editor::TextEditor,
    typing: bool,
) -> (&'static str, Vec<Line<'static>>) {
    // The filter line (the 795 family renderer) rides EVERY state — even
    // loading: pre-typing a query is free, and the counter stays honest
    // (`0 of 0` until the list lands). The caret draws only while typing
    // (the 794 rule — an applied filter claims no focus).
    let shown = shown_models(list, query.as_str());
    let filter_suffix = if query.as_str().is_empty() && !typing {
        "( / filters — model name )".to_string()
    } else {
        format!("  ·  {} of {}", shown.len(), list.len())
    };
    let filter_line =
        crate::filter_line::filter_line_spans("filter ▏ ", query, &filter_suffix, 70, typing);
    if job.is_some() {
        let mut rows = vec![
            Line::from(format!(
                " {} models — loading from the host…",
                kind.as_str()
            )),
            Line::from(""),
        ];
        rows.push(Line::from(filter_line));
        rows.push(Line::from(Span::styled(
            "esc cancel",
            Style::new().fg(PAL.subtext),
        )));
        return (" pick a model ", rows);
    }
    // A scrollable list of the host's LIVE models (opencode models),
    // the cursor row highlighted; the current model marked. The window
    // and the numbering ride the SHOWN set (a filtered list numbers what
    // the eye sees).
    let rank = crate::wf_filter::shown_rank(&shown, cursor).unwrap_or(0);
    let height = MODELS_VISIBLE.min(shown.len());
    let start = rank.saturating_sub(height / 2);
    let mut rows: Vec<Line> = vec![Line::from(format!(
        " {} models — / filter · j/k move · PgUp/PgDn page · ⏎ set · esc cancel",
        kind.as_str()
    ))];
    if let Some(cur) = current {
        rows.push(Line::from(Span::styled(
            format!("current: {cur}"),
            Style::new().fg(PAL.subtext),
        )));
    }
    rows.push(Line::from(""));
    rows.push(Line::from(filter_line));
    if shown.is_empty() {
        // The words name the CAUSE (the 153 class — the src picker's
        // `(no tasks match "")` sibling): an empty query matches
        // everything, so empty shown means the host itself lists no
        // models; a typed query that matches nothing keeps the match
        // words.
        let cause = if query.as_str().trim().is_empty() {
            "(no models listed on this host)".to_string()
        } else {
            format!("(no models match {:?})", query.as_str())
        };
        rows.push(Line::from(Span::styled(
            cause,
            Style::new().fg(PAL.subtext),
        )));
    }
    for (r, &i) in shown.iter().skip(start).take(height).enumerate() {
        let m = &list[i];
        let sel = i == cursor;
        let style = if sel {
            Style::new().fg(PAL.accent).bold()
        } else {
            Style::new().fg(PAL.text)
        };
        let mark = if Some(m) == current { " ●" } else { "" };
        rows.push(Line::from(vec![
            Span::styled(
                format!("{:>4} ", r + start + 1),
                Style::new().fg(PAL.subtext),
            ),
            Span::styled(format!("{m}{mark}"), style),
        ]));
    }
    if shown.len() > height {
        let seen = (start + height).min(shown.len());
        rows.push(Line::from(Span::styled(
            format!("… {} of {}", seen, shown.len()),
            Style::new().fg(PAL.subtext),
        )));
    }
    rows.push(Line::from(""));
    rows.push(Line::from(Span::styled(
        "a letter jumps to its first match · / filters the list",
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
    use crate::ui::direct_mode_tests::ui_with_engine;
    use crossterm::event::KeyModifiers;

    fn key(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::NONE)
    }

    fn state(models: Vec<String>, cursor: usize, job: Option<u64>) -> ModelPickerState {
        ModelPickerState {
            agent: "local".into(),
            kind: AgentKind::Opencode,
            models,
            current: None,
            cursor,
            job,
            query: crate::text_editor::TextEditor::new("", false),
            typing: false,
        }
    }

    fn cursor_of(ui: &Ui) -> usize {
        match &ui.modal {
            Some(Modal::ModelPicker(p)) => p.cursor,
            other => panic!("the picker stays, got {other:?}"),
        }
    }

    #[test]
    fn pgdn_and_pgup_move_whole_pages_and_clamp() {
        // Wave 641: a host can expose dozens of models — the picker pages
        // like the board does (the wave-10 pattern). Letters stay the
        // wave-129 letter-jump, so the ends ride paging alone.
        let (mut ui, _cap) = ui_with_engine();
        let models: Vec<String> = (0..30).map(|i| format!("opencode/model-{i:02}")).collect();
        ui.modal = Some(Modal::ModelPicker(state(models.clone(), 0, None)));
        picker_key(
            &mut ui,
            state(models.clone(), 0, None),
            &key(KeyCode::PageDown),
        )
        .unwrap();
        assert_eq!(cursor_of(&ui), MODELS_VISIBLE, "one page down");
        picker_key(
            &mut ui,
            state(models.clone(), 28, None),
            &key(KeyCode::PageDown),
        )
        .unwrap();
        assert_eq!(cursor_of(&ui), 29, "clamped at the last model");
        picker_key(
            &mut ui,
            state(models.clone(), 29, None),
            &key(KeyCode::PageUp),
        )
        .unwrap();
        assert_eq!(cursor_of(&ui), 29 - MODELS_VISIBLE, "one page up");
        // An empty list never moves (the same guard as j/k).
        ui.modal = Some(Modal::ModelPicker(state(Vec::new(), 0, None)));
        picker_key(&mut ui, state(Vec::new(), 0, None), &key(KeyCode::PageDown)).unwrap();
        assert_eq!(cursor_of(&ui), 0, "no paging over an empty list");
        // The loading job freezes paging like it freezes j/k.
        ui.modal = Some(Modal::ModelPicker(state(models.clone(), 3, Some(7))));
        picker_key(&mut ui, state(models, 3, Some(7)), &key(KeyCode::PageDown)).unwrap();
        assert_eq!(cursor_of(&ui), 3, "loading freezes paging");
    }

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

    // --- the picker filters as you type (the 792–796 family, here too) --

    fn typed_state(
        models: Vec<String>,
        cursor: usize,
        query: &str,
        typing: bool,
    ) -> ModelPickerState {
        ModelPickerState {
            query: crate::text_editor::TextEditor::new(query, false),
            typing,
            ..state(models, cursor, None)
        }
    }

    #[test]
    fn model_matches_only_the_name_after_the_slash() {
        // The wave-129 honest rule carries to the filter: the provider
        // never matches (every letter sits inside "opencode"), the name
        // does — case-insensitive, trimmed.
        let m = "opencode/beam-free".to_string();
        assert!(model_matches(&m, "beam"));
        assert!(model_matches(&m, "BEAM-F"));
        assert!(model_matches(&m, " beam "), "the query trims");
        assert!(!model_matches(&m, "opencode"), "the provider never matches");
        assert!(model_matches(&m, ""), "empty shows everything");
    }

    #[test]
    fn slash_starts_typing_and_letters_feed_instead_of_jumping() {
        let (mut ui, _cap) = ui_with_engine();
        let models: Vec<String> = ["opencode/beam-free", "opencode/big-pickle"]
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        ui.modal = Some(Modal::ModelPicker(state(models.clone(), 0, None)));
        picker_key(
            &mut ui,
            state(models.clone(), 0, None),
            &key(KeyCode::Char('/')),
        )
        .unwrap();
        match &ui.modal {
            Some(Modal::ModelPicker(p)) => assert!(p.typing, "/ starts typing"),
            other => panic!("the picker stays, got {other:?}"),
        }
        // While typing, 'd' FEEDS the query instead of jumping to the
        // first d-model (the letter-jump gates on !typing).
        picker_key(
            &mut ui,
            typed_state(models, 0, "b", true),
            &key(KeyCode::Char('d')),
        )
        .unwrap();
        match &ui.modal {
            Some(Modal::ModelPicker(p)) => {
                assert_eq!(p.query.as_str(), "bd", "the letter fed the filter");
                assert!(p.typing, "still typing");
            }
            other => panic!("the picker stays, got {other:?}"),
        }
    }

    #[test]
    fn typing_narrows_the_models_and_the_cursor_reseats_honestly() {
        let (mut ui, _cap) = ui_with_engine();
        let models: Vec<String> = [
            "opencode/beam-free",
            "opencode/big-pickle",
            "opencode/deepseek-v4",
        ]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
        // Cursor on deepseek (2); typing "beam" hides it — the cursor
        // reseats onto the first shown model.
        picker_key(
            &mut ui,
            typed_state(models, 2, "bea", true),
            &key(KeyCode::Char('m')),
        )
        .unwrap();
        match &ui.modal {
            Some(Modal::ModelPicker(p)) => {
                assert_eq!(p.query.as_str(), "beam", "the edit landed");
                assert_eq!(p.cursor, 0, "a filtered-away model never keeps the cursor");
            }
            other => panic!("the picker stays, got {other:?}"),
        }
    }

    #[test]
    fn esc_closes_the_model_picker_even_mid_typing() {
        // The modal invariant: esc closes EVERY modal ALWAYS.
        let (mut ui, _cap) = ui_with_engine();
        let models = vec!["opencode/beam-free".to_string()];
        picker_key(
            &mut ui,
            typed_state(models, 0, "beam", true),
            &key(KeyCode::Esc),
        )
        .unwrap();
        assert!(ui.modal.is_none(), "esc wins over the typed query");
    }

    #[test]
    fn idle_letter_jump_still_works_with_the_filter_present() {
        // Not typing: the wave-129 letter-jump is untouched.
        let (mut ui, _cap) = ui_with_engine();
        let models: Vec<String> = ["opencode/beam-free", "opencode/deepseek-v4"]
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        picker_key(&mut ui, state(models, 0, None), &key(KeyCode::Char('d'))).unwrap();
        match &ui.modal {
            Some(Modal::ModelPicker(p)) => assert_eq!(p.cursor, 1, "d jumps to deepseek"),
            other => panic!("the picker stays, got {other:?}"),
        }
    }

    #[test]
    fn rows_number_and_count_the_shown_set() {
        let models: Vec<String> = [
            "opencode/beam-free",
            "opencode/big-pickle",
            "opencode/deepseek-v4",
        ]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
        let q = crate::text_editor::TextEditor::new("big", false);
        let (_, rows) = picker_rows(&AgentKind::Opencode, &models, None, 1, None, &q, false);
        let flat: Vec<String> = rows
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.to_string())
                    .collect::<String>()
            })
            .collect();
        let joined = flat.join("\n");
        assert!(
            joined.contains("  ·  1 of 3"),
            "the honest counter: {joined}"
        );
        assert!(joined.contains("opencode/big-pickle"), "the match shows");
        assert!(!joined.contains("beam-free"), "the hidden model does not");
        assert!(joined.contains("1 "), "the row numbers the shown rank");
    }

    /// The empty set names its CAUSE (the 864 class — the src picker's
    /// `(no tasks match "")` sibling): an idle filter over a host that
    /// lists no models says the HOST lists none; a typed query that
    /// matches nothing keeps the match words.
    #[test]
    fn an_empty_model_set_on_an_idle_filter_blames_the_host_not_a_filter() {
        let empty: Vec<String> = vec![];
        let flat = |rows: &[ratatui::text::Line<'static>]| -> String {
            rows.iter()
                .map(|l| {
                    l.spans
                        .iter()
                        .map(|s| s.content.as_ref())
                        .collect::<String>()
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        let q = crate::text_editor::TextEditor::new("", false);
        let (_, rows) = picker_rows(&AgentKind::Opencode, &empty, None, 0, None, &q, false);
        let s = flat(&rows);
        assert!(
            s.contains("(no models listed on this host)"),
            "the host's own emptiness speaks: {s}"
        );
        assert!(
            !s.contains("no models match"),
            "no filter — no match words: {s}"
        );
        let q = crate::text_editor::TextEditor::new("zzz", false);
        let (_, rows) = picker_rows(&AgentKind::Opencode, &empty, None, 0, None, &q, false);
        let s = flat(&rows);
        assert!(
            s.contains("(no models match \"zzz\")"),
            "a real filter miss speaks the match words: {s}"
        );
    }
}
