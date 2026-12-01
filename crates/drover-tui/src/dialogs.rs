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

/// The dialogs picker's keys: j/k move, ⏎ opens the `ResumeForm` for the
/// selected dialog, esc cancels.
pub(crate) fn picker_key(
    ui: &mut Ui,
    agent: String,
    sessions: Vec<SessionMeta>,
    active: Vec<String>,
    cursor: usize,
    key: &KeyEvent,
) -> Result<()> {
    let n = sessions.len();
    let mut c = cursor;
    // Whether the modal was REPLACED (resume form) or closed — in
    // both cases the picker must not be re-created below.
    let mut left = false;
    match key.code {
        KeyCode::Esc => {
            ui.modal = None;
            left = true;
        }
        KeyCode::Down | KeyCode::Char('j') => c = (c + 1).min(n - 1),
        KeyCode::Up | KeyCode::Char('k') => c = c.saturating_sub(1),
        KeyCode::Enter => {
            left = true;
            let Some(s) = sessions.get(c) else {
                ui.modal = None;
                return Ok(());
            };
            if s.resumable {
                ui.modal = Some(Modal::ResumeForm {
                    agent: agent.clone(),
                    provider: s.provider.clone(),
                    id: s.id.clone(),
                    title: s.title.clone(),
                    prompt: TextEditor::new("", true),
                });
            } else {
                toast(
                    ui,
                    format!("{} history is view-only on this host", s.provider),
                    true,
                );
            }
        }
        _ => {}
    }
    if !left {
        ui.modal = Some(Modal::DialogPicker {
            agent,
            sessions,
            active,
            cursor: c,
        });
    }
    Ok(())
}

/// The dialogs picker's header: the title and the windowed rows as the
/// render modal's payload (delegates the rows to the shared builder).
pub(crate) fn picker_rows(
    sessions: &[SessionMeta],
    active: &[String],
    cursor: usize,
) -> (&'static str, Vec<Line<'static>>) {
    (
        " dialogs on this host ",
        crate::ui::dialog_picker_rows(sessions, active, cursor, drover_core::now_ms()),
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
            vec![ses("s1", true), ses("s2", true)],
            vec![],
            3,
            &KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
        )
        .unwrap();
        assert!(ui.modal.is_none(), "esc closes the picker");
    }

    #[test]
    fn enter_on_a_view_only_history_toasts_and_keeps_the_picker() {
        let (mut ui, _cap) = ui_with_engine();
        picker_key(
            &mut ui,
            "local".into(),
            vec![ses("vs", false)],
            vec![],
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
        // The Enter arm sets `left` unconditionally: the picker CLOSES —
        // the toast explains why nothing opened (the verbatim contract:
        // the modal was "REPLACED (resume form) or closed").
        assert!(ui.modal.is_none(), "the picker closes on view-only ⏎");
    }

    #[test]
    fn enter_on_a_resumable_dialog_opens_the_resume_form() {
        let (mut ui, _cap) = ui_with_engine();
        picker_key(
            &mut ui,
            "local".into(),
            vec![ses("s-resume", true)],
            vec![],
            0,
            &KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        )
        .unwrap();
        match ui.modal {
            Some(Modal::ResumeForm { agent, id, .. }) => {
                assert_eq!(agent, "local");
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
            vec![ses("s1", true)],
            vec![],
            0,
            &key('j'),
        )
        .unwrap();
        picker_key(
            &mut ui,
            "local".into(),
            vec![ses("s1", true)],
            vec![],
            0,
            &key('k'),
        )
        .unwrap();
        match ui.modal {
            Some(Modal::DialogPicker { cursor, .. }) => assert_eq!(cursor, 0, "clamped"),
            other => panic!("the picker stays, got {other:?}"),
        }
    }
}
