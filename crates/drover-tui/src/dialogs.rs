//! The dialogs picker (⏎ on a host): the host's indexed dialogs as
//! rows (⏎ resume · esc cancel) — the keys and the rendering.
//!
//! The rows themselves (the ● live mark, the provider, the age, the
//! title, the windowing) stay in `ui::dialog_picker_rows` — this module
//! owns only the modal's behavior: its keys and its header.

use crate::text_editor::TextEditor;
use crate::ui::{toast, Modal, Ui};
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent};
use drover_core::remote_agents_shared::SessionMeta;
use ratatui::text::Line;

/// How many dialog rows the window shows (`ui::dialog_picker_rows`
/// windows around the cursor by the same number, clamped by
/// [`rows_budget`]) — one PgUp/PgDn step moves the cursor by exactly
/// this page when nothing has been painted yet.
pub(crate) const DIALOGS_VISIBLE: usize = 14;

/// How many dialog rows fit the popup on THIS terminal (wave 870, the
/// 868/869 contract): the popup is content-sized, but a short terminal
/// CLAMPS it — and the chrome wraps at a narrow width (the header alone
/// is ~92 chars). The budget subtracts that overhead WRAPPED at the
/// narrowest plausible popup (the elastic floor), never as a row
/// constant; the `borders` term is honest about the CLAMP (a popup that
/// hits the terminal's edge keeps its own 2 border rows inside the same
/// area). The const stays the ceiling on roomy terminals.
pub(crate) fn rows_budget(area_h: u16, area_w: u16, agent: &str) -> usize {
    let iw = usize::from(area_w * 60 / 100).max(20);
    // The header row carries the host's word (the 914 dictionary) — the
    // wrap is counted on the REAL text (a uuid word wraps wider). The
    // count is DISPLAY COLUMNS via the WordWrapper port (the 874
    // family): a wide-glyph name carries two columns per char, and a
    // chars-per-width ceil under-counted the header's rows — the budget
    // grew one row too big and the popup's own tail sank under the fold.
    let header = crate::ui::wrapped_rows(&header_text(agent, false), iw);
    // The wrap counts the IDLE header — the typed header is SHORTER (the
    // typing words yield the idle verbs), so the idle count over-counts
    // by at most one spare row while typing: heights must never
    // under-count (the tail-under-fold class, 874), a spare row is safe.
    let filter = 2; // the query line (grows while typing — pads wide)
    let counter = 1; // `… N of M`, when it appears
    let borders = 2; // the clamped popup's own border rows
    let overhead = header + filter + counter + borders;
    (usize::from(area_h).saturating_sub(2))
        .saturating_sub(overhead)
        .clamp(1, DIALOGS_VISIBLE)
}

/// The picker's header row: the keys and THE HOST'S WORD (the 914
/// dictionary) — "indexed dialogs" named nobody; on a same-named fleet
/// nobody is a lie. ONE dictionary: the rows builder renders it and the
/// budget counts its wrap (`rows_budget`). The keys SPEAK THE STATE
/// (the journal's typed footer, the 841 grammar): while the caret holds
/// the filter the idle verbs are dead (they gate on `!typing`) — the
/// words name what acts NOW, not what acts when the caret leaves.
pub(crate) fn header_text(agent: &str, typing: bool) -> String {
    let keys = if typing {
        // The editor owns the keyboard: letters feed the filter, the
        // arrows move its caret, ⏎ keeps the query and releases the
        // caret (the 794 rule), esc cancels the whole picker.
        "letters filter · ←/→ caret · ⏎ keep · esc cancel"
    } else {
        "/ filter · j/k move · PgUp/PgDn page · g/G ends · ⏎ resume · esc cancel"
    };
    format!(" {agent}'s dialogs — {keys} ")
}

/// The peer's untitled marker speaks the console's language: the host
/// agent hands untitled sessions over with its own "(без названия)"
/// literal (its sessions.rs `unwrap_or` — the protocol repo, not ours),
/// and the console rendered it verbatim in the picker, the resume form
/// and the host card — a Russian word in an otherwise English UI. The
/// DISPLAY word is "untitled"; the filter matches what is displayed
/// (`dialog_matches`). The wire and the store keep the raw peer word:
/// display-edge normalization, the strip_ansi class (the board's notes
/// are cleaned the same way — peers' words, our surface).
pub(crate) fn display_title(title: &str) -> &str {
    if title == "(без названия)" {
        "untitled"
    } else {
        title
    }
}

/// Does a dialog match the query? Substring, case-insensitive, across
/// title / provider / cwd (the board's `row_matches` contract — the query
/// is trimmed first, a paste's trailing newline must not filter all away).
/// Empty matches everything. The title matches as DISPLAYED
/// (`display_title`): the operator filters the word they can see.
pub(crate) fn dialog_matches(s: &SessionMeta, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    display_title(&s.title).to_lowercase().contains(&q)
        || s.provider.to_lowercase().contains(&q)
        || s.cwd
            .as_deref()
            .map(|c| c.to_lowercase().contains(&q))
            .unwrap_or(false)
}

/// The shown rows under the query — indices into the full list, order
/// preserved (the family `shown_indices` walker).
pub(crate) fn shown(sessions: &[SessionMeta], query: &str) -> Vec<usize> {
    crate::wf_filter::shown_indices(sessions, query, dialog_matches)
}

/// The picker's keys: j/k move over the SHOWN rows, PgUp/PgDn page a long
/// (filtered) list (the wave-10 board pattern — on a 125-dialog host `j`
/// alone was 100+ presses), g/G jump to the ends, ⏎ opens the `ResumeForm`
/// for the selected dialog, esc cancels.
///
/// The filter (the 792–796 family, here too): `/` starts typing, every
/// printable key then feeds the query (the verbs gate on `!typing` —
/// nothing is lost, `g` filters once you are typing), ⏎ keeps the filter
/// and leaves the caret, esc closes the picker ALWAYS — mid-typing too
/// (the modal invariant). The cursor stays an index into the FULL list
/// (the 802 refresh rides session ids over it) and names a SHOWN row at
/// every mutation point: an edit that filtered the current row out reseats
/// onto the first shown one.
///
/// The handler RECEIVES the picker's fields (the key dispatcher destructures
/// the modal) and re-puts the modal below — the guard contract: a modal is
/// never re-created after it closed itself (`left`).
#[allow(clippy::too_many_arguments)] // the modal's full state
pub(crate) fn picker_key(
    ui: &mut Ui,
    agent: String,
    agent_id: String,
    sessions: Vec<SessionMeta>,
    active: Vec<String>,
    mut cursor: usize,
    mut query: TextEditor,
    mut typing: bool,
    win: u16,
    key: &KeyEvent,
) -> Result<()> {
    // The shown set under the query AS IT STANDS — the nav verbs ride it;
    // the edit arm recomputes it after feeding the editor (the inbox
    // lesson: the clamp reads the CURRENT query, not the stale one).
    let mut shown_idx = shown(&sessions, query.as_str());
    // Repair any stale state BEFORE the key runs: the invariant "the
    // cursor names a shown row" holds at every key, not only after the
    // mutations below (a pre-applied query with a cursor past it must
    // never let ⏎ resume a hidden row).
    cursor = crate::wf_filter::shown_reseat(&shown_idx, cursor);
    // Whether the modal was REPLACED (resume form), closed, or KEPT (a
    // refused door — view-only or roster-refused — speaks and the list
    // stays, the 930 family): in the first two cases the picker must
    // not be re-created below.
    let mut left = false;
    match key.code {
        KeyCode::Esc => {
            ui.modal = None;
            left = true;
        }
        KeyCode::Char('/') if !typing => typing = true,
        // The walks go over the SHOWN set: a filtered list stops hiding
        // rows from the cursor (and an emptied list — a scan may legitimately
        // produce none, wave 802 — clamps to 0 instead of wrapping).
        KeyCode::Down | KeyCode::Char('j') if !typing => {
            cursor = crate::wf_filter::shown_step(&shown_idx, cursor, true);
        }
        KeyCode::Up | KeyCode::Char('k') if !typing => {
            cursor = crate::wf_filter::shown_step(&shown_idx, cursor, false);
        }
        KeyCode::PageDown | KeyCode::PageUp if !typing => {
            // The page rides what the renderer LAST painted (wave 870,
            // the 868/869 contract): the popup shrinks on a short
            // terminal and the const page would walk the cursor through
            // rows nobody sees. Unpainted (0) → the const applies.
            let page = if win > 0 {
                usize::from(win)
            } else {
                DIALOGS_VISIBLE
            };
            cursor = crate::wf_filter::shown_page(
                &shown_idx,
                cursor,
                page,
                key.code == KeyCode::PageDown,
            );
        }
        KeyCode::Home | KeyCode::Char('g') if !typing => {
            cursor = shown_idx.first().copied().unwrap_or(0);
        }
        KeyCode::End | KeyCode::Char('G') if !typing => {
            cursor = shown_idx.last().copied().unwrap_or(0);
        }
        KeyCode::Enter => {
            if typing {
                // Keep the filter applied; the caret leaves it (the 794
                // rule — an applied filter claims no focus).
                typing = false;
            } else {
                let Some(s) = sessions.get(cursor) else {
                    ui.modal = None;
                    return Ok(());
                };
                if s.resumable {
                    // The door speaks the roster's truth before the form
                    // (wave 1010): the peer's index marks sessions
                    // resumable by provider, and a non-autonomous host
                    // refused at the wire — AFTER the prompt was typed.
                    // The check here costs nothing and keeps the picker:
                    // the operator's place and cursor ride.
                    if let Err(e) = ui.resume_check(&agent) {
                        toast(ui, format!("resume: {e:#}"), true);
                    } else {
                        left = true;
                        ui.modal = Some(Modal::ResumeForm {
                            agent: agent.clone(),
                            agent_id: agent_id.clone(),
                            provider: s.provider.clone(),
                            id: s.id.clone(),
                            title: s.title.clone(),
                            prompt: TextEditor::new("", true),
                        });
                    }
                } else {
                    toast(
                        ui,
                        format!("{} history is view-only on this host", s.provider),
                        true,
                    );
                }
            }
        }
        _ if typing => {
            // The editor owns the keyboard while typing (the 795 family):
            // printable, Backspace/Delete, ←/→ caret, the ctrl-chords. An
            // edit that filtered the cursor's row out reseats it onto the
            // first shown row — a cursor on an invisible row is a lie.
            query.handle_key(key);
            shown_idx = shown(&sessions, query.as_str());
            cursor = crate::wf_filter::shown_reseat(&shown_idx, cursor);
        }
        _ => {}
    }
    if !left {
        ui.modal = Some(Modal::DialogPicker {
            agent,
            agent_id,
            sessions,
            active,
            cursor,
            query,
            typing,
            win,
        });
    }
    Ok(())
}

/// Wave 802 — the open picker follows the board's dialog cache (the render
/// pre-step calls this every frame): a dialog created while you browse (the
/// workflow you just approved, a teammate's session) shows up without an
/// esc+reopen, and the cursor RIDES ITS SESSION — the list is newest-first,
/// so a fresh dialog lands at index 0 and a row-index cursor would silently
/// move onto the stranger (the 781/784 selection-identity class on the last
/// snapshot surface; siblings: inbox 639, envelope detail 797, transcript
/// 798/799).
///
/// `live: None` (the agent is unknown to the board — it left the roster, or
/// the entry was pruned) is NO NEWS: the snapshot stays, a reading surface
/// never closes itself. A `Some` with an EMPTY list is honest truth (the
/// host's own scan said so) and applies.
pub(crate) fn refresh(
    live: Option<&drover_core::board::HostSessions>,
    sessions: &mut Vec<SessionMeta>,
    active: &mut Vec<String>,
    cursor: &mut usize,
) {
    let Some(hs) = live else { return };
    // The dialog under the cursor rides its id, not its row.
    let under = sessions.get(*cursor).map(|s| s.id.clone());
    *sessions = hs.list.clone();
    *active = hs.active.clone();
    let fell_back = (*cursor).min(sessions.len().saturating_sub(1));
    *cursor = under
        .and_then(|id| sessions.iter().position(|s| s.id == id))
        .unwrap_or(fell_back);
}

/// The dialogs picker's header: the title and the windowed rows as the
/// render modal's payload (delegates the rows to the shared builder).
/// `budget` is how many dialog rows the popup on THIS terminal really
/// shows (`rows_budget`, the 868/869 contract).
pub(crate) fn picker_rows(
    sessions: &[SessionMeta],
    active: &[String],
    cursor: usize,
    query: &TextEditor,
    typing: bool,
    budget: usize,
    agent: &str,
) -> (&'static str, Vec<Line<'static>>) {
    (
        " dialogs ",
        crate::ui::dialog_picker_rows(
            sessions,
            active,
            cursor,
            query,
            typing,
            drover_core::now_ms(),
            budget,
            agent,
        ),
    )
}

#[cfg(test)]
mod behavior_tests {
    use super::*;
    use crate::ui::direct_mode_tests::ui_with_engine;
    use crossterm::event::KeyModifiers;

    fn key(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
    }

    fn ses(id: &str, resumable: bool) -> SessionMeta {
        SessionMeta {
            provider: "opencode".into(),
            id: id.into(),
            title: format!("session {id}"),
            updated: 0,
            cwd: None,
            resumable,
        }
    }

    #[test]
    fn esc_closes_the_picker() {
        // The picker opens FROM THE HOSTS VIEW (the envelope reader is the
        // one that rebuilds its inbox row) — esc closes, the hosts view is
        // behind it.
        let (mut ui, _cap) = ui_with_engine();
        picker_key(
            &mut ui,
            "local".into(),
            "aid".into(),
            vec![ses("s1", true), ses("s2", true)],
            vec![],
            3,
            TextEditor::new("", false),
            false,
            0,
            &KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
        )
        .unwrap();
        assert!(ui.modal.is_none(), "esc closes the picker");
    }

    #[test]
    fn enter_on_a_view_only_history_speaks_and_keeps_the_picker() {
        let (mut ui, _cap) = ui_with_engine();
        picker_key(
            &mut ui,
            "local".into(),
            "aid".into(),
            vec![ses("vs", false)],
            vec![],
            0,
            TextEditor::new("", false),
            false,
            0,
            &KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        )
        .unwrap();
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("history is view-only")),
            "the view-only history is called out: {:?}",
            ui.toasts
        );
        // The refused door speaks and KEEPS the list (the 930 family: a
        // door returns the reader to their place) — the row that cannot
        // open never costs the operator their place and cursor. The old
        // contract closed the picker on ANY refused ⏎ (`left` was set
        // unconditionally); wave 1010 unified both refusals.
        assert!(
            matches!(ui.modal, Some(Modal::DialogPicker { .. })),
            "the picker stays on a refused ⏎, got {:?}",
            ui.modal
        );
    }

    #[test]
    fn enter_on_a_resumable_row_on_an_autonomous_off_host_speaks_and_keeps_the_picker() {
        // The peer's index marks sessions resumable by PROVIDER support;
        // the roster knows the host's agent runs non-autonomous (the
        // card's caps line shows the flag). Found live: the form opened,
        // the prompt was typed, and only the wire's answer said
        // "autonomous mode is not enabled on this host". The door speaks
        // the roster's truth and KEEPS the picker — no form, no typing,
        // no wire; the operator's place and cursor ride.
        let (mut ui, _cap) = ui_with_engine();
        {
            let mut host = crate::ui::direct_mode_tests::agent("local");
            host.autonomous = false;
            ui.board.blocking_write().agents = vec![host];
        }
        picker_key(
            &mut ui,
            "local".into(),
            "aid".into(),
            vec![ses("s-refused", true)],
            vec![],
            0,
            TextEditor::new("", false),
            false,
            0,
            &KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        )
        .unwrap();
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("resume needs autonomous mode")),
            "the roster's truth speaks at the door: {:?}",
            ui.toasts
        );
        assert!(
            matches!(ui.modal, Some(Modal::DialogPicker { .. })),
            "the picker stays — the place and cursor ride, got {:?}",
            ui.modal
        );
    }

    #[test]
    fn enter_on_a_resumable_dialog_opens_the_resume_form() {
        let (mut ui, _cap) = ui_with_engine();
        // The picker's agent word rides UNCHANGED (the 914 dictionary): the
        // hosts view opens the picker with the id-hybrid word and the
        // resume door speaks exactly that word — no re-derivation, one
        // dictionary from row to form.
        picker_key(
            &mut ui,
            "local (0f089154)".into(),
            "aid".into(),
            vec![ses("s-resume", true)],
            vec![],
            0,
            TextEditor::new("", false),
            false,
            0,
            &KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        )
        .unwrap();
        match ui.modal {
            Some(Modal::ResumeForm { agent, id, .. }) => {
                assert_eq!(agent, "local (0f089154)", "the word rides unchanged");
                assert_eq!(id, "s-resume");
            }
            other => panic!("⏎ opens the resume form, got {other:?}"),
        }
    }

    #[test]
    fn j_and_k_clamp_at_the_ends() {
        // j on a ONE-session list must not run away (n - 1 = 0).
        let (mut ui, _cap) = ui_with_engine();
        picker_key(
            &mut ui,
            "local".into(),
            "aid".into(),
            vec![ses("s1", true)],
            vec![],
            0,
            TextEditor::new("", false),
            false,
            0,
            &key('j'),
        )
        .unwrap();
        picker_key(
            &mut ui,
            "local".into(),
            "aid".into(),
            vec![ses("s1", true)],
            vec![],
            0,
            TextEditor::new("", false),
            false,
            0,
            &key('k'),
        )
        .unwrap();
        match ui.modal {
            Some(Modal::DialogPicker { cursor, .. }) => assert_eq!(cursor, 0, "clamped"),
            other => panic!("the picker stays, got {other:?}"),
        }
    }

    // --- paging a long list (wave 641: 125 dialogs, j alone = 100+
    // --- presses; the wave-10 board pattern lands in the picker) --------

    fn page(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::NONE)
    }

    fn many(n: usize) -> Vec<SessionMeta> {
        (0..n).map(|i| ses(&format!("s{i}"), true)).collect()
    }

    #[test]
    fn pgdn_and_pgup_move_whole_pages_and_clamp() {
        let (mut ui, _cap) = ui_with_engine();
        let sessions = many(125);
        picker_key(
            &mut ui,
            "local".into(),
            "aid".into(),
            sessions.clone(),
            vec![],
            0,
            TextEditor::new("", false),
            false,
            0,
            &page(KeyCode::PageDown),
        )
        .unwrap();
        match ui.modal {
            Some(Modal::DialogPicker { cursor, .. }) => {
                assert_eq!(cursor, DIALOGS_VISIBLE, "one page down");
            }
            other => panic!("the picker stays, got {other:?}"),
        }
        // Two more pages then one past the end — clamped at n-1.
        for _ in 0..9 {
            let cur = match ui.modal {
                Some(Modal::DialogPicker { cursor, .. }) => cursor,
                _ => 0,
            };
            picker_key(
                &mut ui,
                "local".into(),
                "aid".into(),
                sessions.clone(),
                vec![],
                cur,
                TextEditor::new("", false),
                false,
                0,
                &page(KeyCode::PageDown),
            )
            .unwrap();
        }
        match ui.modal {
            Some(Modal::DialogPicker { cursor, .. }) => {
                assert_eq!(cursor, 124, "clamped at the last dialog");
            }
            other => panic!("the picker stays, got {other:?}"),
        }
        picker_key(
            &mut ui,
            "local".into(),
            "aid".into(),
            sessions,
            vec![],
            124,
            TextEditor::new("", false),
            false,
            0,
            &page(KeyCode::PageUp),
        )
        .unwrap();
        match ui.modal {
            Some(Modal::DialogPicker { cursor, .. }) => {
                assert_eq!(cursor, 124 - DIALOGS_VISIBLE, "one page up from the end");
            }
            other => panic!("the picker stays, got {other:?}"),
        }
    }

    #[test]
    fn g_and_g_jump_to_the_ends() {
        let (mut ui, _cap) = ui_with_engine();
        let sessions = many(30);
        picker_key(
            &mut ui,
            "local".into(),
            "aid".into(),
            sessions.clone(),
            vec![],
            5,
            TextEditor::new("", false),
            false,
            0,
            &key('G'),
        )
        .unwrap();
        match ui.modal {
            Some(Modal::DialogPicker { cursor, .. }) => assert_eq!(cursor, 29, "G = last"),
            other => panic!("the picker stays, got {other:?}"),
        }
        picker_key(
            &mut ui,
            "local".into(),
            "aid".into(),
            sessions,
            vec![],
            29,
            TextEditor::new("", false),
            false,
            0,
            &key('g'),
        )
        .unwrap();
        match ui.modal {
            Some(Modal::DialogPicker { cursor, .. }) => assert_eq!(cursor, 0, "g = first"),
            other => panic!("the picker stays, got {other:?}"),
        }
    }

    #[test]
    fn paging_keeps_enter_and_esc_contracts() {
        // ⏎ lands on the CURSOR dialog even after a page jump; esc closes.
        let (mut ui, _cap) = ui_with_engine();
        let sessions = many(40);
        picker_key(
            &mut ui,
            "local".into(),
            "aid".into(),
            sessions.clone(),
            vec![],
            0,
            TextEditor::new("", false),
            false,
            0,
            &page(KeyCode::PageDown),
        )
        .unwrap();
        picker_key(
            &mut ui,
            "local".into(),
            "aid".into(),
            sessions,
            vec![],
            14,
            TextEditor::new("", false),
            false,
            0,
            &page(KeyCode::Enter),
        )
        .unwrap();
        match ui.modal {
            Some(Modal::ResumeForm { id, .. }) => assert_eq!(id, "s14", "⏎ rides the paged cursor"),
            other => panic!("⏎ opens the resume form, got {other:?}"),
        }
        ui.modal = Some(Modal::DialogPicker {
            agent: "local".into(),
            agent_id: "aid".into(),
            sessions: many(5),
            active: vec![],
            cursor: 0,
            query: TextEditor::new("", false),
            typing: false,
            win: 0,
        });
        picker_key(
            &mut ui,
            "local".into(),
            "aid".into(),
            Vec::new(),
            vec![],
            0,
            TextEditor::new("", false),
            false,
            0,
            &page(KeyCode::Esc),
        )
        .unwrap();
        assert!(ui.modal.is_none(), "esc still closes");
    }

    // --- wave 802: the open picker follows the board (the last snapshot
    // --- surface; siblings: inbox list 639, envelope detail 797,
    // --- transcript 798/799) --------------------------------------------

    fn hs(list: Vec<SessionMeta>, active: Vec<String>) -> drover_core::board::HostSessions {
        drover_core::board::HostSessions { list, active }
    }

    #[test]
    fn refresh_applies_a_newer_scan_and_the_cursor_rides_its_session() {
        // A workflow fired while you browse: the next scan lands a NEW
        // dialog at index 0 (newest-first). A row-index cursor would move
        // onto the stranger; the cursor rides ITS session instead — ⏎
        // still resumes the dialog it pointed at.
        let mut sessions = vec![ses("old", true), ses("older", true)];
        let mut active: Vec<String> = vec![];
        let mut cursor = 0usize; // on "old"
        let live = hs(
            vec![ses("new", true), ses("old", true), ses("older", true)],
            vec!["new".into()],
        );
        crate::dialogs::refresh(Some(&live), &mut sessions, &mut active, &mut cursor);
        assert_eq!(sessions[0].id, "new", "the fresh dialog is in the list");
        assert_eq!(active, ["new"], "the live mark rides the same scan");
        assert_eq!(sessions[cursor].id, "old", "the cursor rides its session");
        // The operator-facing truth: ⏎ after the shift resumes what the
        // cursor NAMES, not what row 0 became.
        let (mut ui, _cap) = ui_with_engine();
        picker_key(
            &mut ui,
            "local".into(),
            "aid".into(),
            sessions,
            active,
            cursor,
            TextEditor::new("", false),
            false,
            0,
            &KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        )
        .unwrap();
        match ui.modal {
            Some(Modal::ResumeForm { id, .. }) => assert_eq!(id, "old", "⏎ names the session"),
            other => panic!("⏎ opens the resume form, got {other:?}"),
        }
    }

    #[test]
    fn refresh_keeps_the_snapshot_when_the_board_knows_nothing() {
        // Unknown agent (left the roster, entry pruned) = no news: the
        // reading surface never empties or closes itself.
        let mut sessions = vec![ses("s1", true)];
        let mut active: Vec<String> = vec![];
        let mut cursor = 0usize;
        crate::dialogs::refresh(None, &mut sessions, &mut active, &mut cursor);
        assert_eq!(sessions.len(), 1, "the snapshot stays");
        assert_eq!(cursor, 0, "the cursor is untouched");
    }

    #[test]
    fn refresh_clamps_when_the_session_vanished_and_honors_an_empty_scan() {
        // The cursor's dialog is gone from the new scan → clamp into range;
        // an EMPTY scan is honest truth (the host's own list) and applies.
        let mut sessions = vec![ses("s1", true), ses("s2", true)];
        let mut active: Vec<String> = vec![];
        let mut cursor = 1usize; // on "s2"
        let live = hs(vec![ses("s1", true)], vec![]);
        crate::dialogs::refresh(Some(&live), &mut sessions, &mut active, &mut cursor);
        assert_eq!(sessions.len(), 1, "the vanished dialog is gone");
        assert_eq!(cursor, 0, "clamped into the smaller list");
        let live_empty = hs(vec![], vec![]);
        crate::dialogs::refresh(Some(&live_empty), &mut sessions, &mut active, &mut cursor);
        assert!(sessions.is_empty(), "an empty scan applies");
        assert_eq!(cursor, 0, "the cursor sits at the empty list's start");
    }

    #[test]
    fn keys_do_not_run_away_on_an_emptied_list() {
        // The refresh made an empty in-open list reachable (an honest scan
        // can empty it) — j/k/G must clamp, not wrap n-1 past every row.
        let (mut ui, _cap) = ui_with_engine();
        for k in [key('j'), key('k'), key('G'), key('g')] {
            picker_key(
                &mut ui,
                "local".into(),
                "aid".into(),
                Vec::new(),
                vec![],
                0,
                TextEditor::new("", false),
                false,
                0,
                &k,
            )
            .unwrap();
            match &ui.modal {
                Some(Modal::DialogPicker { cursor, .. }) => {
                    assert_eq!(*cursor, 0, "clamped on an empty list");
                }
                other => panic!("the picker stays, got {other:?}"),
            }
        }
    }

    // --- the picker filters as you type (the 792–796 family, here too) --

    fn titled(id: &str, title: &str, resumable: bool) -> SessionMeta {
        SessionMeta {
            provider: "opencode".into(),
            id: id.into(),
            title: title.into(),
            updated: 0,
            cwd: None,
            resumable,
        }
    }

    #[test]
    fn slash_starts_typing_and_letters_feed_the_query_gated_verbs_still_work() {
        let (mut ui, _cap) = ui_with_engine();
        let sessions = vec![
            titled("s1", "Fix the fleet tree", true),
            titled("s2", "Review the diff", true),
            titled("s3", "fleet heartbeat", true),
        ];
        picker_key(
            &mut ui,
            "local".into(),
            "aid".into(),
            sessions.clone(),
            vec![],
            0,
            TextEditor::new("", false),
            false,
            0,
            &key('/'),
        )
        .unwrap();
        match &ui.modal {
            Some(Modal::DialogPicker { typing, .. }) => assert!(*typing, "/ starts typing"),
            other => panic!("the picker stays, got {other:?}"),
        }
        // While typing, a letter is a LETTER, not the g-jump verb.
        picker_key(
            &mut ui,
            "local".into(),
            "aid".into(),
            sessions.clone(),
            vec![],
            0,
            TextEditor::new("fleet", false),
            true,
            0,
            &key('f'),
        )
        .unwrap();
        match &ui.modal {
            Some(Modal::DialogPicker { query, .. }) => {
                assert_eq!(query.as_str(), "fleetf", "the letter fed the filter");
            }
            other => panic!("the picker stays, got {other:?}"),
        }
        // Not typing: `g` jumps to the ends like before (no breakage).
        picker_key(
            &mut ui,
            "local".into(),
            "aid".into(),
            sessions,
            vec![],
            1,
            TextEditor::new("", false),
            false,
            0,
            &key('g'),
        )
        .unwrap();
        match &ui.modal {
            Some(Modal::DialogPicker { cursor, .. }) => {
                assert_eq!(*cursor, 0, "g = first, unchanged")
            }
            other => panic!("the picker stays, got {other:?}"),
        }
    }

    #[test]
    fn typing_narrows_the_shown_rows_and_the_cursor_reseats_honestly() {
        let (mut ui, _cap) = ui_with_engine();
        let sessions = vec![
            titled("s1", "Fix the fleet tree", true),
            titled("s2", "Review the diff", true),
            titled("s3", "fleet heartbeat", true),
        ];
        // Cursor on s2 ("Review the diff"); typing "fleet " hides it —
        // the cursor must NOT stay on an invisible row: it reseats onto
        // the first shown row.
        picker_key(
            &mut ui,
            "local".into(),
            "aid".into(),
            sessions,
            vec![],
            1,
            TextEditor::new("fleet", false),
            true,
            0,
            &key(' '),
        )
        .unwrap();
        match &ui.modal {
            Some(Modal::DialogPicker { cursor, query, .. }) => {
                assert_eq!(query.as_str(), "fleet ", "the edit landed");
                assert_eq!(*cursor, 0, "a filtered-away row never keeps the cursor");
            }
            other => panic!("the picker stays, got {other:?}"),
        }
    }

    #[test]
    fn enter_while_typing_keeps_the_filter_and_caret_leaves() {
        let (mut ui, _cap) = ui_with_engine();
        picker_key(
            &mut ui,
            "local".into(),
            "aid".into(),
            vec![titled("s1", "Fix the fleet tree", true)],
            vec![],
            0,
            TextEditor::new("fleet", false),
            true,
            0,
            &page(KeyCode::Enter),
        )
        .unwrap();
        match &ui.modal {
            Some(Modal::DialogPicker { query, typing, .. }) => {
                assert!(!*typing, "⏎ leaves the caret");
                assert_eq!(query.as_str(), "fleet", "the filter STAYS applied");
            }
            other => panic!("the picker stays on ⏎-while-typing, got {other:?}"),
        }
    }

    #[test]
    fn esc_closes_the_picker_even_mid_typing() {
        // The modal invariant: esc closes EVERY modal ALWAYS — a typed
        // filter does not make the picker unclosable.
        let (mut ui, _cap) = ui_with_engine();
        picker_key(
            &mut ui,
            "local".into(),
            "aid".into(),
            vec![titled("s1", "Fix the fleet tree", true)],
            vec![],
            0,
            TextEditor::new("fleet", false),
            true,
            0,
            &page(KeyCode::Esc),
        )
        .unwrap();
        assert!(ui.modal.is_none(), "esc wins over the typed query");
    }

    #[test]
    fn enter_after_a_filter_resumes_the_shown_dialog() {
        // ⏎ resumes what the SHOWN list names — the filter narrowed to one
        // row and the cursor reseated onto it; the resume form carries that
        // dialog, not a hidden one.
        let (mut ui, _cap) = ui_with_engine();
        let sessions = vec![
            titled("s1", "Fix the fleet tree", true),
            titled("s2", "Review the diff", true),
            titled("s3", "fleet heartbeat", true),
        ];
        picker_key(
            &mut ui,
            "local".into(),
            "aid".into(),
            sessions,
            vec![],
            1,
            TextEditor::new("heartbeat", false),
            false,
            0,
            &page(KeyCode::Enter),
        )
        .unwrap();
        match ui.modal {
            Some(Modal::ResumeForm { id, .. }) => assert_eq!(id, "s3", "the shown row resumes"),
            other => panic!("⏎ opens the resume form, got {other:?}"),
        }
    }

    #[test]
    fn dialog_matches_covers_title_provider_and_cwd_case_insensitively() {
        let mut s = titled("s1", "Workflow w805 heartbeat", true);
        assert!(dialog_matches(&s, "HEART"));
        assert!(dialog_matches(&s, "w805"));
        assert!(!dialog_matches(&s, "zzz"));
        s.provider = "claude".into();
        assert!(dialog_matches(&s, "claud"));
        s.cwd = Some("/home/kkk/dev/drover".into());
        assert!(dialog_matches(&s, "dev/drover"));
        assert!(dialog_matches(&s, "  heartbeat\n "), "the query trims");
    }

    /// The peer's untitled marker is its word; the console's DISPLAY word
    /// is "untitled" (wave 918) — and the filter matches what is
    /// displayed: "untitl" finds the row, the peer's Russian literal does
    /// not (nothing on the screen says it anymore).
    #[test]
    fn the_untitled_marker_speaks_the_consoles_word_and_the_filter_matches_the_display() {
        assert_eq!(display_title("(без названия)"), "untitled");
        assert_eq!(
            display_title("Fleet-chat tags, contributors"),
            "Fleet-chat tags, contributors",
            "a real title rides untouched"
        );
        assert_eq!(display_title(""), "", "an empty title stays empty");
        let s = titled("s9", "(без названия)", true);
        assert!(
            dialog_matches(&s, "untitl"),
            "the operator filters the word they see"
        );
        assert!(
            !dialog_matches(&s, "без"),
            "the raw peer marker is not on display anymore"
        );
    }
}

/// Wave 870 (the 868/869 contract's last picker): the dialog window
/// follows the POPUP's fact, not the DIALOGS_VISIBLE const — on a short
/// terminal the popup clamps, and a const window painted rows nobody saw
/// while the cursor walked them.
#[cfg(test)]
mod window_tests {
    use super::*;
    use crate::ui::direct_mode_tests::ui_with_engine;
    use crossterm::event::KeyModifiers;

    fn ses(id: &str, resumable: bool) -> SessionMeta {
        SessionMeta {
            provider: "opencode".into(),
            id: id.into(),
            title: format!("session {id}"),
            updated: 0,
            cwd: None,
            resumable,
        }
    }

    fn many(n: usize) -> Vec<SessionMeta> {
        (0..n).map(|i| ses(&format!("s{i}"), true)).collect()
    }

    #[test]
    fn budget_keeps_the_const_at_the_standard_geometry_and_shrinks_low() {
        // 150×44: the popup fits whole — the const page everyone knows.
        assert_eq!(rows_budget(44, 150, "kkk"), DIALOGS_VISIBLE);
        // 60×16: the popup clamps AND the header wraps — the honest
        // budget is a fraction of the const, never 0.
        let short = rows_budget(16, 60, "kkk");
        assert!(short < DIALOGS_VISIBLE, "60×16 shrinks: {short}");
        assert!(short >= 1);
        assert_eq!(rows_budget(6, 40, "kkk"), 1, "one row is the floor");
    }

    #[test]
    fn budget_counts_the_hosts_word_in_the_header() {
        // The header carries the host's word (the 914 dictionary): a long
        // uuid word wraps wider than a short name — the budget must
        // shrink with it, never clip the popup's own tail.
        let name = rows_budget(16, 60, "kkk");
        let uuid = rows_budget(16, 60, "0f089154-15dc-4e31-90f7-0581528ccf93");
        assert!(
            uuid < name,
            "a longer word wraps into fewer dialog rows: {uuid} < {name}"
        );
    }

    #[test]
    fn the_budget_counts_the_wraps_in_display_columns_not_chars() {
        // The 874-family tail: the header's wrap is a word-wrap over
        // DISPLAY columns. The chars-per-width ceil ignores the slack a
        // greedy word-wrap leaves on every row — the 914 live class (a
        // uuid word in the header) wraps into one row MORE than the ceil
        // sees, so the naive budget spent that row and the popup rode
        // h−2 instead of the contract's h−3. The budget rides the
        // wrapped truth.
        let name = "0f089154-15dc-4e31-90f7-0581528ccf93";
        let naive = header_text(name, false).chars().count().div_ceil(36);
        let honest = crate::ui::wrapped_rows(&header_text(name, false), 36);
        assert!(
            honest > naive,
            "the greedy wrap's slack exceeds the char-ceil: {honest} > {naive}"
        );
        assert_eq!(
            rows_budget(16, 60, name),
            14usize.saturating_sub(honest + 2 + 1 + 2),
            "the budget rides the wrapped truth, not the char-ceil"
        );
        // And the short real names both maths agree on — the 869
        // geometry contract stands untouched.
        assert_eq!(rows_budget(16, 60, "kkk"), 6);
    }

    #[test]
    fn the_picker_header_speaks_the_hosts_word() {
        // The 914 dictionary: the header carries the host's word —
        // "indexed dialogs" named nobody, and on a same-named fleet
        // nobody is a lie.
        let t = header_text("kkk", false);
        assert!(t.contains("kkk"), "the word rides the header: {t}");
        assert!(!t.contains("indexed"), "the nobody-word is gone: {t}");
    }

    #[test]
    fn the_header_speaks_the_typing_state_not_the_idle_verbs() {
        // The 841 grammar on the picker's own header (the journal's typed
        // footer, the copy-mode search hint): while the caret holds the
        // filter the idle verbs are DEAD (every arm gates on `!typing`) —
        // promising `⏎ resume` there was the 975-class words-without-hand.
        // The typing words name what acts NOW; the idle words return when
        // the caret leaves.
        let typed = header_text("kkk", true);
        assert!(
            typed.contains("letters filter · ←/→ caret · ⏎ keep"),
            "the typing words: {typed}"
        );
        assert!(
            typed.contains("esc cancel"),
            "the way out never yields: {typed}"
        );
        for dead in ["j/k move", "PgUp/PgDn page", "g/G ends", "⏎ resume"] {
            assert!(
                !typed.contains(dead),
                "idle verb under the caret: {dead}: {typed}"
            );
        }
        let idle = header_text("kkk", false);
        assert!(
            idle.contains("j/k move") && idle.contains("⏎ resume"),
            "the idle words survive the caret's leave: {idle}"
        );
        assert!(
            !idle.contains("letters filter"),
            "no typing words at idle: {idle}"
        );
    }

    #[test]
    fn the_page_rides_the_painted_window_not_the_const() {
        let (mut ui, _cap) = ui_with_engine();
        // The renderer painted a 3-row window (a short terminal's fact):
        // one PgDn moves the cursor by 3, not by the const 14.
        picker_key(
            &mut ui,
            "local".into(),
            "aid".into(),
            many(40),
            vec![],
            0,
            TextEditor::new("", false),
            false,
            3,
            &KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE),
        )
        .unwrap();
        match &ui.modal {
            Some(Modal::DialogPicker { cursor, win, .. }) => {
                assert_eq!(*cursor, 3, "one page = what the popup paints");
                assert_eq!(*win, 3, "the painted window survives the key");
            }
            other => panic!("the picker stays, got {other:?}"),
        }
        // Unpainted (win = 0, a fresh open before the first frame): the
        // const applies.
        picker_key(
            &mut ui,
            "local".into(),
            "aid".into(),
            many(40),
            vec![],
            0,
            TextEditor::new("", false),
            false,
            0,
            &KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE),
        )
        .unwrap();
        match &ui.modal {
            Some(Modal::DialogPicker { cursor, win, .. }) => {
                assert_eq!(*cursor, DIALOGS_VISIBLE, "unpainted → the const page");
                assert_eq!(*win, 0, "no paint, no fact");
            }
            other => panic!("the picker stays, got {other:?}"),
        }
    }

    #[test]
    fn picker_rows_paint_exactly_the_budget_and_the_tail_is_honest() {
        let sessions = many(40);
        let q = TextEditor::new("", false);
        // A short terminal's budget: 4 dialog rows painted, the tail
        // names what the window covers.
        let rows = crate::ui::dialog_picker_rows(&sessions, &[], 0, &q, false, 1, 4, "kkk");
        let painted = rows
            .iter()
            .filter(|l| l.to_string().contains("session s"))
            .count();
        assert_eq!(painted, 4, "the window IS the budget: {rows:?}");
        let tail = rows.iter().map(|l| l.to_string()).find(|l| l.contains("…"));
        assert!(
            tail.as_ref().is_some_and(|t| t.contains("4 of 40")),
            "the tail counts the window: {tail:?}"
        );
        // The const budget: 14 rows, the familiar standard paint.
        let rows =
            crate::ui::dialog_picker_rows(&sessions, &[], 0, &q, false, 1, DIALOGS_VISIBLE, "kkk");
        let painted = rows
            .iter()
            .filter(|l| l.to_string().contains("session s"))
            .count();
        assert_eq!(painted, DIALOGS_VISIBLE, "the const keeps the standard");
    }
}
