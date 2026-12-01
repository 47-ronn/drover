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

/// The dialogs picker's keys: j/k move, ⏎ opens the ResumeForm for the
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
            if !s.resumable {
                toast(
                    ui,
                    format!("{} history is view-only on this host", s.provider),
                    true,
                );
            } else {
                ui.modal = Some(Modal::ResumeForm {
                    agent: agent.clone(),
                    provider: s.provider.clone(),
                    id: s.id.clone(),
                    title: s.title.clone(),
                    prompt: TextEditor::new("", true),
                });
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
