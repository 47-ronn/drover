//! The form modals' keys: ResumeForm / SearchForm / SendForm — the
//! prompt/query/payload editors and their submits. The P5 slice: the
//! small forms' interactivity lives apart from the modal dispatch
//! (ArmForm/PaneForm stay in ui.rs — their field logic is entangled
//! with the src picker and the CLI template detection).

use crate::text_editor::TextEditor;
use crate::ui::{form3, shorten, toast, Modal, Ui};
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent};

/// The resume form: the prompt to continue with. Enter submits (an
/// empty prompt refuses honestly — the wave-77 contract).
pub(crate) fn resume_form_key(
    ui: &mut Ui,
    agent: String,
    provider: String,
    id: String,
    title: String,
    mut p: TextEditor,
    key: &KeyEvent,
) -> Result<()> {
    match key.code {
        KeyCode::Esc => ui.modal = None,
        // An empty prompt would resume the dialog with NOTHING to
        // continue — a wasted dispatch. Honest toast, the form
        // stays (the wave-68 contract: no silent no-ops).
        KeyCode::Enter if p.trim().is_empty() => {
            toast(
                ui,
                "prompt is empty — what should the host continue with?".into(),
                true,
            );
        }
        KeyCode::Enter if !p.trim().is_empty() => {
            ui.modal = None;
            // Resume in place: the host continues its own dialog with
            // full context (SessionResume → an autonomous task).
            match ui.cmd(
                &agent,
                drover_core::remote_agents_shared::Command::SessionResume {
                    provider: provider.clone(),
                    id: id.clone(),
                    prompt: p.trim().to_string(),
                },
            ) {
                Ok(drover_core::remote_agents_shared::CommandResult::TaskQueued { id: task }) => {
                    toast(
                        ui,
                        format!(
                            "resumed \"{}\" on {agent} → task {}",
                            shorten(&title, 30),
                            task.chars().take(8).collect::<String>()
                        ),
                        false,
                    )
                }
                Ok(_) => toast(ui, "resume queued".into(), false),
                Err(e) => toast(ui, format!("resume: {e}"), true),
            }
        }
        _ => {
            p.handle_key(key);
            ui.modal = Some(Modal::ResumeForm {
                agent,
                provider,
                id,
                title,
                prompt: p,
            });
        }
    }
    Ok(())
}

/// The BM25 history-search form: letters feed the query; Enter runs
/// the search (esc cancels via the caller's shape).
pub(crate) fn search_form_key(
    ui: &mut Ui,
    agent: String,
    mut q: TextEditor,
    key: &KeyEvent,
) -> Result<()> {
    match key.code {
        KeyCode::Esc => ui.modal = None,
        KeyCode::Enter if !q.trim().is_empty() => {
            // The host's own BM25 index answers — ranked, snippeted.
            let hits = match ui.cmd(
                &agent,
                drover_core::remote_agents_shared::Command::SessionSearch {
                    query: q.trim().to_string(),
                    providers: Vec::new(),
                    limit: Some(30),
                },
            ) {
                Ok(drover_core::remote_agents_shared::CommandResult::SessionSearch { hits }) => {
                    hits
                }
                Ok(_) => Vec::new(),
                Err(e) => {
                    toast(ui, format!("search: {e}"), true);
                    return Ok(());
                }
            };
            if hits.is_empty() {
                ui.modal = Some(Modal::Info {
                    title: " history search ".into(),
                    body: format!("no hits for {:?} on {agent}", q.trim()),
                    scroll: 0,
                });
            } else {
                ui.modal = Some(Modal::SearchHits {
                    agent: agent.clone(),
                    hits,
                    cursor: 0,
                });
            }
        }
        _ => {
            q.handle_key(key);
            ui.modal = Some(Modal::SearchForm { agent, query: q });
        }
    }
    Ok(())
}

/// The message form: to/topic/payload; Enter submits with the honest
/// validation (an empty payload would waste the agent's run).
pub(crate) fn send_form_key(
    ui: &mut Ui,
    field: usize,
    mut t: TextEditor,
    mut tp: TextEditor,
    mut pl: TextEditor,
    key: &KeyEvent,
) -> Result<()> {
    let mut f = field;

    let mut fields: [&mut TextEditor; 3] = [&mut t, &mut tp, &mut pl];
    match form3(&mut f, &mut fields[..], key) {
        None => {
            ui.modal = None;
        }
        Some(()) if key.code == KeyCode::Enter => {
            // An empty payload would hand the agent an empty prompt
            // (a wasted run); an empty `to` would queue an
            // undeliverable envelope. Honest toasts, the form stays.
            if t.trim().is_empty() {
                toast(ui, "to is empty — who receives this?".into(), true);
                return Ok(());
            }
            if pl.trim().is_empty() {
                toast(ui, "payload is empty — nothing to send".into(), true);
                return Ok(());
            }
            ui.modal = None;
            let from = ui.board.blocking_read().me.clone();
            let topic_s = if tp.trim().is_empty() {
                "msg".into()
            } else {
                tp.trim().to_string()
            };
            match ui
                .store
                .queue_envelope(t.trim(), &topic_s, pl.trim(), &from)
            {
                Ok(env) => {
                    toast(ui, format!("message → {}", env.to_agent), false);
                    let _ = ui.wake.try_send(());
                }
                Err(e) => toast(ui, format!("send: {e}"), true),
            }
        }
        Some(()) => {
            ui.modal = Some(Modal::SendForm {
                field: f,
                to: t,
                topic: tp,
                payload: pl,
            });
        }
    }
    Ok(())
}
