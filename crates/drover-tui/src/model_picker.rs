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
    /// The file a ⏎ write touches (the 1031 contract, model half): the
    /// frame NAMES WHERE before Enter can fire — the companion keeps its
    /// CONFIG isolated while the key rides the shared data root, and the
    /// path in the frame is the only place the difference is visible.
    /// Empty = this kind keeps no model file (no line renders).
    pub path: String,
    /// The model-window the renderer LAST painted (wave 869, the 868
    /// contract — the screen_h pattern): on a short terminal the popup
    /// shrinks and the page rides what was actually visible, not the
    /// MODELS_VISIBLE const. 0 = not painted yet → the const applies.
    pub win: u16,
}

/// How many model rows the window shows (`picker_rows` windows around the
/// cursor by the same number) — one PgUp/PgDn step moves the cursor by
/// exactly this page. Letters stay the wave-129 letter-jump (over the
/// SHOWN set), so the ends ride Home/End here — the family walker; g/G
/// stay letter-jump's letters.
pub(crate) const MODELS_VISIBLE: usize = 12;

/// How many model rows fit the popup on THIS terminal (wave 869, the 868
/// contract): the popup is content-sized, but a short terminal CLAMPS it —
/// and the chrome wraps at a narrow width (the header alone is ~76 chars).
/// The budget subtracts that overhead WRAPPED at the narrowest plausible
/// popup (the elastic floor), never as a row constant: an uncounted wrap
/// is a clipped tail and a cursor walking rows nobody painted. The
/// `borders` term is honest about the CLAMP: a popup that hits the
/// terminal's edge (`form_height`'s `min`) keeps its own 2 border rows
/// inside the same area, so the true inner is `area_h − 4`, not `− 2`.
pub(crate) fn rows_budget(area_h: u16, area_w: u16) -> usize {
    let iw = usize::from(area_w * 60 / 100).max(20);
    let header = 76usize.div_ceil(iw); // `{kind} models — / filter · …`
    let hint = 55usize.div_ceil(iw); // the letter-jump footer line
    let filter = 2; // the query line (grows while typing — pads wide)
    let current = 1; // `current: …`, when the host names one
    let writes = 1; // `writes → <file>` (the 1031 contract — when the kind keeps a model file)
    let blanks = 2; // separators
    let counter = 1; // `… N of M`, when it appears
    let borders = 2; // the clamped popup's own border rows
    let overhead = header + hint + filter + current + writes + blanks + counter + borders;
    (usize::from(area_h).saturating_sub(2))
        .saturating_sub(overhead)
        .clamp(1, MODELS_VISIBLE)
}

/// The picker's keys: j/k move over the SHOWN rows (never on an empty/
/// loading list), PgUp/PgDn page (same guards), Home/End jump to the
/// shown ends, ⏎ sets the cursor model on the host, a letter (NOT
/// typing) jumps to its first match over the SHOWN set, esc cancels.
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
        path,
        mut query,
        mut typing,
        win,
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
        // letter-jump when idle and feed the filter when typing — the
        // ends ride Home/End instead (the family walker).
        // The page rides what the renderer LAST painted (wave 869, the
        // 868 contract): the popup shrinks on a short terminal and the
        // const page would walk the cursor through rows nobody sees.
        // Unpainted (0) → the const applies.
        KeyCode::PageDown | KeyCode::PageUp if !typing && !loading && !shown.is_empty() => {
            let page = if win > 0 {
                usize::from(win)
            } else {
                MODELS_VISIBLE
            };
            cursor =
                crate::wf_filter::shown_page(&shown, cursor, page, key.code == KeyCode::PageDown);
        }
        KeyCode::Home if !typing => {
            // The ends ride Home/End (the family walker — dialogs, src and
            // host pickers walk the shown ends the same way; keys that
            // never collide with the letter-jump or the filter).
            cursor = shown.first().copied().unwrap_or(0);
        }
        KeyCode::End if !typing => {
            cursor = shown.last().copied().unwrap_or(0);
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
                    toast(ui, format!("models: {e:#}"), true);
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
                        models::set_model(&cmd, &aid, &det, &model).map_err(|e| format!("{e:#}"));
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
            // Idle letters stay the wave-129 letter-jump — over the SHOWN
            // set (the family law: the cursor names a shown row at every
            // key; a full-list jump under an applied filter landed the
            // cursor on a hidden row, the highlight vanished and the next
            // key silently reseated it). Any char jumps to its first match
            // (prefix first, then SUBSTRING). No match in the shown set:
            // the cursor stays.
            if let KeyCode::Char(ch) = key.code {
                if let Some(pos) = jump_to(&list, &shown, ch) {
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
            path,
            query,
            typing,
            win,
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
/// the `… N of M` tail and the letter-jump hint). `budget` is how many
/// MODEL rows the popup on THIS terminal really shows (`rows_budget`, the
/// 868 contract): the standard geometry passes `MODELS_VISIBLE` and the
/// paint is unchanged; a short terminal's shrunk budget keeps the tail
/// and the keys line in frame.
pub(crate) fn picker_rows(
    p: &ModelPickerState,
    budget: usize,
) -> (&'static str, Vec<Line<'static>>) {
    let (kind, list, current, cursor, job, query, typing) = (
        &p.kind,
        &p.models,
        p.current.as_ref(),
        p.cursor,
        p.job,
        &p.query,
        p.typing,
    );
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
        // The WHERE line rides the loading state too (the 1031 contract):
        // the operator reads where the write will land before the list
        // even arrives.
        if !p.path.is_empty() {
            rows.push(Line::from(Span::styled(
                format!("writes → {}", p.path),
                Style::new().fg(PAL.subtext),
            )));
        }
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
    let height = budget.min(shown.len());
    let start = rank.saturating_sub(height / 2);
    // The keys SPEAK THE STATE (the journal's typed footer grammar):
    // while the caret holds the filter, j/k/page/⏎-set are dead (they
    // gate on `!typing`) — the words name what acts NOW.
    let keys = if typing {
        "letters filter · ←/→ caret · ⏎ keep · esc cancel"
    } else {
        "/ filter · j/k move · PgUp/PgDn page · ⏎ set · esc cancel"
    };
    let mut rows: Vec<Line> = vec![Line::from(format!(" {} models — {keys}", kind.as_str()))];
    // The WHERE line (the 1031 contract, the key form's twin): the path
    // rides verbatim, ABOVE the list — the ask ⏎ answers includes where
    // the write lands (the companion's isolated config vs the shared
    // data root is visible in the frame, not guessed).
    if !p.path.is_empty() {
        rows.push(Line::from(Span::styled(
            format!("writes → {}", p.path),
            Style::new().fg(PAL.subtext),
        )));
    }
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
    // The hint speaks the state too (one dictionary with the title): at
    // idle a letter jumps and `/` opens the filter; under the caret the
    // letters FEED the filter (the letter-jump gates on `!typing`) — the
    // typing words name the editor's truth (the live find: the idle hint
    // promised the jump while the caret held the filter).
    rows.push(Line::from(Span::styled(
        if typing {
            "letters feed the filter · ⏎ keep · esc cancel"
        } else {
            "a letter jumps to its first match · / filters the list"
        },
        Style::new().fg(PAL.subtext),
    )));
    (" pick a model ", rows)
}

/// The letter-jump: the first model matching `ch` — prefix first (the
/// unprefixed case), then SUBSTRING (wave 129's honest note: every model
/// here is `opencode/…`, a bare letter can never prefix-match, the hint
/// promised a jump that could not happen). `None`: no match, keep the
/// cursor.
fn jump_to(list: &[String], shown: &[usize], ch: char) -> Option<usize> {
    let needle = ch.to_lowercase().to_string();
    // The MODEL name only (after the provider slash) — the provider
    // itself must never match ("opencode" contains 'd', 'e', 'n'…).
    let name = |m: &String| m.rsplit('/').next().unwrap_or(m).to_lowercase();
    // The jump rides the SHOWN set (the family law: the cursor names a
    // shown row at every key) — find the rank in what the operator sees,
    // then map it back to the full-list index. No filter → shown is the
    // whole list in order, so the match is byte-for-byte the old walk.
    let rank = shown
        .iter()
        .position(|&i| name(&list[i]).starts_with(&needle))
        .or_else(|| shown.iter().position(|&i| name(&list[i]).contains(&needle)));
    rank.map(|r| shown[r])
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
            path: String::new(),
            agent: "local".into(),
            kind: AgentKind::Opencode,
            models,
            current: None,
            cursor,
            job,
            query: crate::text_editor::TextEditor::new("", false),
            typing: false,
            win: 0,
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
        let shown = shown_models(&list, "");
        assert_eq!(jump_to(&list, &shown, 'd'), Some(2), "d jumps to deepseek");
    }

    #[test]
    fn prefix_match_wins_over_substring() {
        let list: Vec<String> = ["opencode/beam-free", "opencode/big-pickle", "opencode/bolt"]
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        let shown = shown_models(&list, "");
        assert_eq!(jump_to(&list, &shown, 'b'), Some(0), "the first match wins");
    }

    #[test]
    fn no_match_keeps_the_cursor() {
        let list: Vec<String> = [
            "opencode/beam-free".to_string(),
            "opencode/big-pickle".to_string(),
        ]
        .to_vec();
        let shown = shown_models(&list, "");
        assert_eq!(jump_to(&list, &shown, 'z'), None);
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
    fn a_letter_jumps_within_the_shown_set_under_an_applied_filter() {
        // The family law (stated in every picker's edit arm): the cursor
        // names a shown row at every key. The wave-129 jump rode the FULL
        // list — under an applied filter it landed the cursor on a hidden
        // row: the highlight vanished from the frame and the next key's
        // reseat silently dropped the jump. The jump now walks the shown
        // set: no match in what the operator sees — the cursor stays.
        let (mut ui, _cap) = ui_with_engine();
        let models: Vec<String> = [
            "opencode/beam-free",
            "opencode/big-pickle",
            "opencode/deepseek-v4",
        ]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
        // Applied filter "b": shown = beam-free + big-pickle; deepseek is
        // hidden (the 794 rule — an applied filter claims no focus).
        // Cursor 2 (deepseek) is stale — the entry reseat lands on the
        // first shown row first.
        let applied = typed_state(models.clone(), 2, "b", false);
        picker_key(&mut ui, applied, &key(KeyCode::Char('d'))).unwrap();
        assert_eq!(
            cursor_of(&ui),
            0,
            "a hidden row never takes the cursor — the jump stays in the shown set"
        );
        // A letter the SHOWN set does hold still jumps (substring rank 1):
        picker_key(
            &mut ui,
            typed_state(models.clone(), 0, "b", false),
            &key(KeyCode::Char('p')),
        )
        .unwrap();
        assert_eq!(cursor_of(&ui), 1, "the jump walks the shown set");
        // Without a filter the jump is byte-for-byte the old walk (the
        // whole list is shown): 'd' reaches deepseek.
        picker_key(
            &mut ui,
            typed_state(models, 0, "", false),
            &key(KeyCode::Char('d')),
        )
        .unwrap();
        assert_eq!(
            cursor_of(&ui),
            2,
            "no filter — the whole list is the shown set"
        );
    }

    #[test]
    fn home_end_walk_the_shown_ends_last_picker_catches_up() {
        // The ends dictionary: dialogs, src and host pickers walk the shown
        // ends with Home/End — the model picker rode paging alone (a stale
        // comment from before the family's Home/End era; 352 models on a
        // live host = 30 PgDn presses). Letters keep the letter-jump, so
        // Home/End are the collision-free ends keys.
        let (mut ui, _cap) = ui_with_engine();
        let models: Vec<String> = (0..30).map(|i| format!("opencode/model-{i:02}")).collect();
        picker_key(
            &mut ui,
            typed_state(models.clone(), 5, "", false),
            &key(KeyCode::Home),
        )
        .unwrap();
        assert_eq!(cursor_of(&ui), 0, "Home is the head");
        picker_key(
            &mut ui,
            typed_state(models.clone(), 5, "", false),
            &key(KeyCode::End),
        )
        .unwrap();
        assert_eq!(cursor_of(&ui), 29, "End is the tail");
        // Under an applied filter the ends are the SHOWN ends: "model-2"
        // shows 20..=29 — from inside the shown set (25), Home lands on 20,
        // never on a hidden row (red on the old code: the dead key left the
        // cursor on 25).
        picker_key(
            &mut ui,
            typed_state(models.clone(), 25, "model-2", false),
            &key(KeyCode::Home),
        )
        .unwrap();
        assert_eq!(cursor_of(&ui), 20, "Home is the head of the SHOWN set");
        picker_key(
            &mut ui,
            typed_state(models.clone(), 20, "model-2", false),
            &key(KeyCode::End),
        )
        .unwrap();
        assert_eq!(cursor_of(&ui), 29, "End is the tail of the SHOWN set");
        // A filter matching nothing: the honest 0 (the render says "no
        // models match" — there is no row to point at).
        picker_key(
            &mut ui,
            typed_state(models, 7, "zzz", false),
            &key(KeyCode::End),
        )
        .unwrap();
        assert_eq!(cursor_of(&ui), 0, "an empty shown set lands on 0");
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
        let mut st = state(models, 1, None);
        st.query = q;
        let (_, rows) = picker_rows(&st, MODELS_VISIBLE);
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
        let mut st = state(Vec::new(), 0, None);
        st.query = q;
        let (_, rows) = picker_rows(&st, MODELS_VISIBLE);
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
        let mut st = state(Vec::new(), 0, None);
        st.query = q;
        let (_, rows) = picker_rows(&st, MODELS_VISIBLE);
        let s = flat(&rows);
        assert!(
            s.contains("(no models match \"zzz\")"),
            "a real filter miss speaks the match words: {s}"
        );
    }
}

/// Wave 869 (BACKLOG #40, the 868 contract): the model window follows the
/// POPUP's fact, not the MODELS_VISIBLE const — on a short terminal the
/// popup clamps, and a const window painted rows nobody saw while the
/// cursor walked them.
#[cfg(test)]
mod window_tests {
    use super::*;
    use crate::ui::direct_mode_tests::ui_with_engine;
    use crossterm::event::KeyModifiers;

    fn key(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::NONE)
    }

    fn many(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("opencode/model-{i:02}")).collect()
    }

    fn state(models: Vec<String>, cursor: usize, job: Option<u64>) -> ModelPickerState {
        ModelPickerState {
            path: String::new(),
            agent: "local".into(),
            kind: AgentKind::Opencode,
            models,
            current: None,
            cursor,
            job,
            query: crate::text_editor::TextEditor::new("", false),
            typing: false,
            win: 0,
        }
    }

    fn flat(rows: &[Line<'static>]) -> Vec<String> {
        rows.iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.to_string())
                    .collect::<String>()
            })
            .collect()
    }

    fn model_rows(rows: &[Line<'static>]) -> Vec<String> {
        flat(rows)
            .into_iter()
            .filter(|l| l.contains("opencode/model-"))
            .collect()
    }

    #[test]
    fn budget_keeps_the_const_at_the_standard_geometry_and_shrinks_low() {
        // 150×44: the popup fits whole — the const page everyone knows.
        assert_eq!(rows_budget(44, 150), MODELS_VISIBLE);
        // 60×16: the popup clamps AND the chrome wraps — the honest
        // budget is a fraction of the const, never 0 (something shows).
        let short = rows_budget(16, 60);
        assert!(short < MODELS_VISIBLE, "60×16 shrinks: {short}");
        assert!(short >= 1);
        // Absurdly short: one row is the floor — the picker never lies
        // with an empty window.
        assert_eq!(rows_budget(6, 40), 1);
    }

    #[test]
    fn the_page_rides_the_painted_window_not_the_const() {
        let (mut ui, _cap) = ui_with_engine();
        let models = many(30);
        // The renderer painted a 3-row window (a short terminal's fact):
        // one PgDn moves the cursor by 3, not by the const 12.
        let mut painted = state(models.clone(), 0, None);
        painted.win = 3;
        picker_key(&mut ui, painted, &key(KeyCode::PageDown)).unwrap();
        match &ui.modal {
            Some(Modal::ModelPicker(p)) => {
                assert_eq!(p.cursor, 3, "one page = what the popup paints");
                assert_eq!(p.win, 3, "the painted window survives the key");
            }
            other => panic!("the picker stays, got {other:?}"),
        }
        // Unpainted (win = 0, a fresh open before the first frame): the
        // const applies — the standard page everyone knows.
        picker_key(&mut ui, state(many(30), 0, None), &key(KeyCode::PageDown)).unwrap();
        match &ui.modal {
            Some(Modal::ModelPicker(p)) => {
                assert_eq!(p.cursor, MODELS_VISIBLE, "unpainted → the const page");
                assert_eq!(p.win, 0, "no paint, no fact");
            }
            other => panic!("the picker stays, got {other:?}"),
        }
    }

    #[test]
    fn picker_rows_paint_exactly_the_budget_and_the_tail_is_honest() {
        let models = many(30);
        // A short terminal's budget: 4 model rows painted, the tail names
        // what the window covers.
        let st = state(models.clone(), 0, None);
        let (_, rows) = picker_rows(&st, 4);
        let painted = model_rows(&rows);
        assert_eq!(painted.len(), 4, "the window IS the budget: {painted:?}");
        let lines = flat(&rows);
        let tail = lines.iter().find(|l| l.contains("…")).expect("a tail");
        assert!(
            tail.contains("4 of 30"),
            "the tail counts the window: {tail}"
        );
        // The const budget: 12 rows, the familiar standard paint.
        let st = state(models, 0, None);
        let (_, rows) = picker_rows(&st, MODELS_VISIBLE);
        assert_eq!(model_rows(&rows).len(), 12, "the const keeps the standard");
    }

    #[test]
    fn the_title_speaks_the_typing_state_not_the_idle_verbs() {
        // The 841 grammar on the picker's own title (the journal's typed
        // footer, the copy-mode search hint): while the caret holds the
        // filter j/k/page/⏎-set are DEAD (they gate on `!typing`) — the
        // words name what acts NOW (live: paging keys under a typed
        // filter did nothing while the title kept promising them).
        let mut st = state(many(30), 0, None);
        st.typing = true;
        let (t, rows) = picker_rows(&st, MODELS_VISIBLE);
        assert_eq!(t, " pick a model ");
        let lines = flat(&rows);
        let title = lines
            .iter()
            .find(|l| l.contains("models —"))
            .expect("title");
        assert!(
            title.contains("letters filter · ←/→ caret · ⏎ keep"),
            "the typing words: {title}"
        );
        for dead in ["j/k move", "PgUp/PgDn page", "⏎ set"] {
            assert!(!title.contains(dead), "idle verb under the caret: {title}");
        }
        // The hint speaks the state too (the live find): no letter-jump
        // word under the caret — the letters FEED the filter there.
        let lines = flat(&rows);
        let hint = lines
            .iter()
            .find(|l| l.contains("letters feed the filter"))
            .expect("the typed hint");
        assert!(
            !lines.iter().any(|l| l.contains("a letter jumps")),
            "the idle jump word under the caret: {hint}"
        );
        // The idle title returns when the caret leaves.
        let st = state(many(30), 0, None);
        let (_, rows) = picker_rows(&st, MODELS_VISIBLE);
        let title = flat(&rows)
            .into_iter()
            .find(|l| l.contains("models —"))
            .expect("title");
        assert!(
            title.contains("j/k move") && title.contains("⏎ set"),
            "the idle words survive the caret's leave: {title}"
        );
    }
}

/// The 1031 contract, model half: the picker NAMES the file a ⏎ write
/// touches — the `writes →` line rides the state's path verbatim, above
/// the list (and above `current:`), in the loading state too; the path
/// survives every re-create (the key-form pin family: an edit or a paste
/// never loses the WHERE word).
#[cfg(test)]
mod path_tests {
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
            path: "/tmp/isolated/config/opencode/opencode.json".into(),
            query: crate::text_editor::TextEditor::new("", false),
            typing: false,
            win: 0,
        }
    }

    fn flat(rows: &[Line<'static>]) -> Vec<String> {
        rows.iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.to_string())
                    .collect::<String>()
            })
            .collect()
    }

    #[test]
    fn picker_rows_name_the_file_the_set_touches() {
        let st = state(vec!["opencode/beam-free".to_string()], 0, None);
        let (_, rows) = picker_rows(&st, MODELS_VISIBLE);
        let line = flat(&rows)
            .into_iter()
            .find(|l| l.contains("writes →"))
            .expect("the WHERE line renders");
        assert!(
            line.contains("/tmp/isolated/config/opencode/opencode.json"),
            "the path rides verbatim: {line}"
        );
        // The line sits ABOVE the list rows (the ask ⏎ answers includes
        // where the write lands, before the eye reaches the models).
        let writes_idx = flat(&rows)
            .iter()
            .position(|l| l.contains("writes →"))
            .unwrap();
        let model_idx = flat(&rows)
            .iter()
            .position(|l| l.contains("opencode/beam-free"))
            .unwrap();
        assert!(writes_idx < model_idx, "WHERE above the list");
        // A kind with no model file draws no line (the empty default).
        let mut bare = state(vec!["opencode/beam-free".to_string()], 0, None);
        bare.path = String::new();
        let (_, rows) = picker_rows(&bare, MODELS_VISIBLE);
        assert!(
            !flat(&rows).iter().any(|l| l.contains("writes →")),
            "an empty path draws no line: {rows:?}"
        );
    }

    #[test]
    fn the_loading_state_carries_the_where_line_too() {
        // The operator reads where the write will land before the list
        // even arrives — the loading frame names the file as well.
        let st = state(Vec::new(), 0, Some(7));
        let (_, rows) = picker_rows(&st, MODELS_VISIBLE);
        let line = flat(&rows)
            .into_iter()
            .find(|l| l.contains("writes →"))
            .expect("the WHERE line rides loading");
        assert!(
            line.contains("opencode.json"),
            "the file's name is visible: {line}"
        );
    }

    #[test]
    fn the_path_survives_every_re_create() {
        // The key-form pin family: typing, a page key and esc-adjacent
        // arms all rebuild the state — the path must never be lost.
        let (mut ui, _cap) = ui_with_engine();
        // Typing a filter edit.
        picker_key(
            &mut ui,
            state(vec!["opencode/beam-free".to_string()], 0, None),
            &key(KeyCode::Char('/')),
        )
        .unwrap();
        picker_key(
            &mut ui,
            {
                let mut t = state(vec!["opencode/beam-free".to_string()], 0, None);
                t.typing = true;
                t
            },
            &key(KeyCode::Char('b')),
        )
        .unwrap();
        match &ui.modal {
            Some(Modal::ModelPicker(p)) => assert_eq!(
                p.path, "/tmp/isolated/config/opencode/opencode.json",
                "the edit's re-create keeps the WHERE word"
            ),
            other => panic!("the picker stays, got {other:?}"),
        }
        // A page move.
        picker_key(
            &mut ui,
            state(
                (0..30).map(|i| format!("opencode/model-{i:02}")).collect(),
                0,
                None,
            ),
            &key(KeyCode::PageDown),
        )
        .unwrap();
        match &ui.modal {
            Some(Modal::ModelPicker(p)) => assert_eq!(
                p.path, "/tmp/isolated/config/opencode/opencode.json",
                "the page's re-create keeps the WHERE word"
            ),
            other => panic!("the picker stays, got {other:?}"),
        }
    }
}
