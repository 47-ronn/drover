//! The confirm modal: one question, `y`/⏎ executes the carried action,
//! any other key cancels — the keys, the header and the action execution.

use crate::ui::{toast, Action, SendKind, Ui, PAL};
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

/// Execute the action the user just confirmed. `KillPane` rides the wire
/// DETACHED (wave 745, its sibling PaneSend's way): the keypress returns at
/// once, the single send worker parks on the reply bound, and the ack
/// speaks from the drain — the honest toast either way, no console park.
/// `CancelWorkflow` cancels in the store and wakes the tick loop so the
/// board moves immediately.
fn do_action(ui: &mut Ui, action: Action) {
    match action {
        Action::KillPane { agent, target } => {
            ui.send_detached(
                &agent,
                SendKind::KillPane {
                    agent: agent.clone(),
                    target: target.clone(),
                },
                drover_core::remote_agents_shared::Command::PaneKill {
                    target: target.clone(),
                },
            );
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

#[cfg(test)]
mod behavior_tests {
    use super::*;
    use crate::ui::direct_mode_tests::ui_with_engine;
    use crossterm::event::KeyModifiers;
    use drover_core::workflow::Workflow;

    fn key(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
    }

    fn wf() -> Workflow {
        Workflow {
            id: "confirm-wf".into(),
            name: "confirm proof".into(),
            sources: Vec::new(),
            join: drover_core::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: "armed".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: 0,
            state_changed_at: 0,
            wake_at: None,
            fired_task_status: None,
        }
    }

    #[test]
    fn y_fires_the_action_any_other_key_closes_without_it() {
        let (mut ui, _cap) = ui_with_engine();
        ui.store.insert(&wf()).unwrap();
        // `n`: the modal closes, the workflow is UNTOUCHED.
        confirm_key(
            &mut ui,
            Action::CancelWorkflow {
                id: "confirm-wf".into(),
            },
            &key('n'),
        )
        .unwrap();
        assert!(ui.modal.is_none(), "n closes");
        assert_eq!(
            ui.store.get("confirm-wf").unwrap().unwrap().state,
            "armed",
            "n does not fire the action"
        );
        // `y`: the modal closes AND the action fires — the row flips.
        confirm_key(
            &mut ui,
            Action::CancelWorkflow {
                id: "confirm-wf".into(),
            },
            &key('y'),
        )
        .unwrap();
        assert!(ui.modal.is_none(), "y closes too");
        assert_eq!(
            ui.store.get("confirm-wf").unwrap().unwrap().state,
            "ended:cancelled",
            "y fired the CancelWorkflow"
        );
    }

    #[test]
    fn enter_confirms_like_y() {
        let (mut ui, _cap) = ui_with_engine();
        ui.store.insert(&wf()).unwrap();
        confirm_key(
            &mut ui,
            Action::CancelWorkflow {
                id: "confirm-wf".into(),
            },
            &KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        )
        .unwrap();
        assert_eq!(
            ui.store.get("confirm-wf").unwrap().unwrap().state,
            "ended:cancelled",
            "⏎ is yes"
        );
    }

    #[test]
    fn y_on_the_kill_confirm_sends_panekill_and_n_sends_nothing() {
        // The 724 dead key: the confirm USED to discard the action (the
        // comment claimed "the kill happened when the modal opened" — it
        // never did). The contract: `y` sends PaneKill with the exact
        // target; `n` closes without touching the wire.
        crate::ui::direct_mode_tests::FAKE_WIRE_KILLS
            .lock()
            .unwrap()
            .clear();
        let action = Action::KillPane {
            agent: "kill-probe".into(),
            target: "ra:shell.0".into(),
        };
        let (mut ui, _cap) = ui_with_engine();
        confirm_key(&mut ui, action.clone(), &key('n')).unwrap();
        assert!(ui.modal.is_none(), "n closes the modal");
        assert!(
            crate::ui::direct_mode_tests::FAKE_WIRE_KILLS
                .lock()
                .unwrap()
                .is_empty(),
            "n must not kill"
        );
        confirm_key(&mut ui, action, &key('y')).unwrap();
        assert!(ui.modal.is_none(), "y closes too");
        // Wave 745: the kill DETACHES — the keypress returns at once and a
        // single worker carries it to the wire. Wait (bounded) for it.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while std::time::Instant::now() < deadline {
            let kills = crate::ui::direct_mode_tests::FAKE_WIRE_KILLS
                .lock()
                .unwrap();
            if kills.contains(&"ra:shell.0".to_string()) {
                break;
            }
            drop(kills);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let kills = crate::ui::direct_mode_tests::FAKE_WIRE_KILLS
            .lock()
            .unwrap();
        assert!(
            kills.contains(&"ra:shell.0".to_string()),
            "y sent the kill to the wire: {kills:?}"
        );
        drop(kills);
        // The ack speaks from the drain now (wave 745): the wire proof is
        // above, the operator's feedback is the toast — never silent.
        ui.drain_until_toast("killed ra:shell.0");
    }
}
