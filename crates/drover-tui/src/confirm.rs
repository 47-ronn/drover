//! The confirm modal: one question, `y`/⏎ executes the carried action,
//! any other key cancels — the keys, the header and the action execution.

use crate::ui::{toast, Action, Ui, PAL};
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::style::Style;
use ratatui::text::{Line, Span};

/// The confirm's keys: `y`/⏎ runs the carried action (the modal is already
/// closed — the action's own effects show as toasts), ANY other key is no.
pub(crate) fn confirm_key(ui: &mut Ui, then_do: Action, key: &KeyEvent) -> Result<()> {
    if matches!(key.code, KeyCode::Char('y') | KeyCode::Enter) {
        ui.modal = None;
        do_action(ui, then_do);
    } else {
        ui.modal = None;
    }
    Ok(())
}

/// Execute the action the user just confirmed. KillPane needs nothing (the
/// kill happened when the modal opened); CancelWorkflow cancels in the store
/// and wakes the tick loop so the board moves immediately.
fn do_action(ui: &mut Ui, action: Action) {
    match action {
        Action::KillPane { agent, target } => {
            let _ = target;
            let _ = agent;
            // kill by starting a fresh pane list (kill via modal already done)
        }
        Action::CancelWorkflow { id } => {
            if ui.store.cancel(&id).unwrap_or(false) {
                toast(ui, format!("cancelled {id}"), false);
                let _ = ui.wake.try_send(());
            }
        }
    }
}

/// The confirm's header: the question and the y/any-key hint.
pub(crate) fn confirm_rows(question: &str) -> (&'static str, Vec<Line<'static>>) {
    (
        " confirm ",
        vec![
            Line::from(question.to_string()),
            Line::from(""),
            Line::from(Span::styled(
                "y yes · any other key no",
                Style::new().fg(PAL.subtext),
            )),
        ],
    )
}
