//! The confirm modal: one question, `y`/⏎ executes the carried action,
//! any other key cancels — the keys, the header and the action execution.

use crate::ui::{toast, Action, Modal, SendKind, Ui, PAL};
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::style::Style;
use ratatui::text::{Line, Span};

/// The confirm's keys: `y`/⏎ runs the carried action, ANY other key is
/// no — and BOTH hand back the modal the question replaced (wave 800):
/// the journal's X stop swaps the journal for the question, so answering
/// it must return the journal, not close to nothing (a reading surface
/// never closes itself). `restore: None` (nothing under — the \[1]
/// kill-pane confirm) resolves to no modal, as always. The restore rides
/// through the dispatcher — the modal is already taken off `ui` when the
/// keys run.
pub(crate) fn confirm_key(
    ui: &mut Ui,
    then_do: Action,
    restore: Option<Box<Modal>>,
    key: &KeyEvent,
) -> Result<()> {
    if matches!(key.code, KeyCode::Char('y') | KeyCode::Enter) {
        ui.modal = restore.map(|m| *m);
        do_action(ui, then_do);
    } else {
        ui.modal = restore.map(|m| *m);
    }
    Ok(())
}

/// The standing-verdict words, shared by BOTH cancel paths so they can
/// never drift: the confirm's yes that lost a race (the store refused),
/// and the press-time guard (wave 919, live find: `x` on an ended row
/// ran a full confirm for an action that cannot happen — asking a
/// question whose answer is predetermined). y already refuses dead ends
/// directly ("not parked at a gate"); x now matches it.
pub(crate) fn verdict_words(name: &str, verdict: &str) -> String {
    format!("{name} already {verdict} — the verdict stands")
}

/// The dead-end words of the approve family, spoken at every surface that
/// refuses before (or after) asking the store — one string so the
/// press-time guards and the store-refusal leg can never drift.
pub(crate) const NOT_PARKED: &str = "not parked at a gate";

/// The approve verdict's words, shared by BOTH approve surfaces (the
/// board's `y` and the detail card's `y`) so they can never drift:
/// a release speaks the name (the board's receipt), the store's refusal
/// keeps the family's dead-end words, and a STORE ERROR speaks its own —
/// the row may well be parked, the write just failed; claiming "not
/// parked" would be a lie about the world. The board's old path
/// `?`-ed this error into the run loop, which ends the process — a
/// transient sqlite hiccup (the 5 s busy timeout exhausted, a disk
/// error) must never be a verdict, let alone a farewell.
pub(crate) fn approve_words(res: &anyhow::Result<bool>, name: &str) -> String {
    match res {
        Ok(true) => format!("approved {name}"),
        Ok(false) => NOT_PARKED.into(),
        Err(e) => format!("approve failed: {e:#}"),
    }
}

/// One operator line into the F3 journal (the 884 lifecycle family, live
/// find, wave 1015): the engine's own endings speak there (`end_line` —
/// "did it fire, how did it end"), but the operator's decisions bypass the
/// engine — direct store writes — and the F3 journal would never hear
/// them. The narrowed J-door on a cancelled life showed a life that never
/// ended: the store knew `ended:cancelled — cancelled by operator`, the
/// journal kept the workflow parked forever. One row, the engine's own
/// words, the console's own decision (agent `None`, the stall precedent):
/// the toast is instant, the journal is durable, and both say the same
/// thing. The single `x`, the batch `X` and the board's broom speak
/// through this one mouth.
fn push_journal_line(ui: &mut Ui, line_text: String) {
    let mut b = ui.board.blocking_write();
    // Same law as the peer's push (board::distinct_t): the operator's line
    // gets a free identity against the rows the journal already holds.
    let row = crate::board::JournalLine {
        t: drover_core::board::distinct_t(
            b.journal.iter(),
            None,
            &line_text,
            drover_core::now_ms(),
        ),
        agent: None,
        line: line_text,
    };
    b.journal = drover_core::board::merge_journal(
        &b.journal,
        &[row],
        drover_core::board::JOURNAL_BOARD_CAP,
    );
}

fn cancel_note_in_journal(ui: &mut Ui, name: &str) {
    push_journal_line(
        ui,
        // The WHY rides: the store's note for a cancel is this literal
        // (`Store::cancel`), and the foreign diff reconstructs the SAME
        // words from the row's note (`end_line_why`, wave 1434) — the
        // dedupe catches twins by words, so the press row must speak the
        // same shape or the verdict would land twice in F3.
        drover_core::engine::end_line_why(
            name,
            drover_core::workflow::Ending::Cancelled.as_str(),
            "cancelled by operator",
        ),
    );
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
        Action::CancelWorkflow { id, name } => {
            // The no-op cases must SPEAK (the wave-839 rule: the confirm's
            // yes never dies in silence). `Ok(false)` is either the row
            // already `ended:cancelled` — or the row pruned from the
            // history cap between the ask and the yes (ended rows are
            // deleted past WORKFLOW_HISTORY_CAP, the evidence survives in
            // `drover log`). One store read tells the two apart.
            let gone = matches!(ui.store.get(&id), Ok(None));
            match ui.store.cancel(&id) {
                Ok(true) => {
                    toast(ui, format!("cancelled {name}"), false);
                    // The quiet set joins AT THE PRESS (the mail withdraw's
                    // rule, the 962 twin): the board's caught-up
                    // `ended:cancelled` rides the wake — faster than a full
                    // tick — and `note_changes` must not re-announce the
                    // operator's own verdict as a RED "ended: cancelled".
                    // The refusals below (already ended / gone) change
                    // nothing — no transition, no set.
                    ui.locally_cancelled_wf.push(id.clone());
                    let _ = ui.wake.try_send(());
                    // The verdict lands in the JOURNAL too (the 884
                    // lifecycle family, live find, wave 1015) — the same
                    // mouth the batch cancel speaks through.
                    cancel_note_in_journal(ui, &name);
                }
                Ok(false) if gone => toast(
                    ui,
                    format!("{name} is gone from the store — nothing to cancel"),
                    true,
                ),
                Ok(false) => {
                    // The row ended on its own terms (wave 884: the store
                    // refuses to rewrite a standing verdict) — the words
                    // NAME that verdict instead of claiming a cancel that
                    // never happened.
                    let verdict = ui
                        .store
                        .get(&id)
                        .ok()
                        .flatten()
                        .map(|wf| wf.state)
                        .unwrap_or_else(|| "ended".to_string());
                    toast(ui, verdict_words(&name, &verdict), true);
                }
                Err(e) => toast(ui, format!("cancel failed: {e:#}"), true),
            }
        }
        Action::CancelWorkflows { items } => {
            // The selection's batch cancel (compozy's selection verbs): the
            // store decides each row on its own (rows ended between the ask
            // and the yes refuse honestly — the 919 law asked only about the
            // ACTIVE ones, but the world moves), and ONE summary toast says
            // what happened — honest counts, no max(1)-clamps, red only when
            // nothing moved. The quiet set joins per cancelled id (the 962
            // twin), the journal speaks per cancelled name (the 884
            // lifecycle), the wake fires once, and the marks are consumed:
            // the selection's verb is spent.
            let mut ok = 0usize;
            let mut ended = 0usize;
            let mut gone = 0usize;
            let mut failed = 0usize;
            let mut first_err: Option<String> = None;
            for (id, name) in &items {
                let missing = matches!(ui.store.get(id), Ok(None));
                match ui.store.cancel(id) {
                    Ok(true) => {
                        ok += 1;
                        ui.locally_cancelled_wf.push(id.clone());
                        cancel_note_in_journal(ui, name);
                    }
                    Ok(false) if missing => gone += 1,
                    Ok(false) => ended += 1,
                    Err(e) => {
                        failed += 1;
                        first_err.get_or_insert(format!("{e:#}"));
                    }
                }
            }
            ui.wf_multi.clear();
            if ok > 0 {
                let _ = ui.wake.try_send(());
            }
            let mut words = format!("cancelled {ok}");
            if ended > 0 {
                words.push_str(&format!(" · {ended} already ended"));
            }
            if gone > 0 {
                words.push_str(&format!(" · {gone} gone from the store"));
            }
            if let Some(e) = &first_err {
                words.push_str(&format!(" · {failed} failed: {e}"));
            }
            toast(ui, words, ok == 0);
        }
        Action::SweepEnded => {
            // The board's broom (compozy's archived-cleanup parity): the
            // store deletes every ended row (active rows are untouchable by
            // the same predicate) and its OWN count answers — the board was
            // a 2-s snapshot, the store is the truth. The marks drop with
            // their rows (a swept id holds no mark), one journal line says
            // the operator swept, and the wake moves the board at once.
            // Zero means the ask answered a pile that ended before the
            // yes — the words say so, silence never.
            match ui.store.clear_ended() {
                Ok(0) => toast(ui, "nothing ended to clear".into(), true),
                Ok(n) => {
                    toast(ui, format!("cleared {n} ended"), false);
                    push_journal_line(ui, format!("swept {n} ended workflows off the board"));
                    let _ = ui.wake.try_send(());
                }
                Err(e) => toast(ui, format!("clear failed: {e:#}"), true),
            }
            // The marks drop with their rows: a swept id holds no mark (the
            // title's count stays honest without waiting for a tick).
            ui.wf_multi = ui
                .wf_multi
                .iter()
                .filter(|id| !matches!(ui.store.get(id), Ok(None)))
                .cloned()
                .collect();
        }
        Action::StopResumeTask { task, host } => {
            // The stop DETACHES like its wire siblings (wave 745): the
            // keypress returns at once, the ack speaks from the drain, and
            // the task's END arrives through the engine's resume poll (the
            // journal row flips to `ended <status>` there).
            ui.send_detached(
                &host,
                SendKind::ResumeStop {
                    task: task.clone(),
                    host: host.clone(),
                },
                drover_core::remote_agents_shared::Command::TaskCancel { id: task },
            );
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
    use crate::ui::Modal;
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
                name: "confirm proof".into(),
            },
            None,
            &key('n'),
        )
        .unwrap();
        assert!(ui.modal.is_none(), "n closes");
        assert_eq!(
            ui.store.get("confirm-wf").unwrap().unwrap().state,
            "armed",
            "n does not fire the action"
        );
        // `y`: the modal closes AND the action fires — the row flips, and
        // the toast speaks the NAME the question spoke (the approve toast's
        // currency; the raw id used to ride the success line, wave 840).
        confirm_key(
            &mut ui,
            Action::CancelWorkflow {
                id: "confirm-wf".into(),
                name: "confirm proof".into(),
            },
            None,
            &key('y'),
        )
        .unwrap();
        assert!(ui.modal.is_none(), "y closes too");
        assert_eq!(
            ui.store.get("confirm-wf").unwrap().unwrap().state,
            "ended:cancelled",
            "y fired the CancelWorkflow"
        );
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text() == "cancelled confirm proof"),
            "the yes speaks the workflow's name: {:?}",
            ui.toasts
        );
        assert!(
            !ui.toasts.iter().any(|t| t.text().contains("confirm-wf")),
            "the raw id never rides the toast: {:?}",
            ui.toasts
        );
    }

    /// The batch cancel (the board's `X`, compozy's selection verbs): the
    /// store decides each row on its own, ONE summary toast names the
    /// counts (honest — no clamps, no red when something moved), the quiet
    /// set joins per cancelled id (the 962 twin), and the marks are
    /// consumed — the selection's verb is spent.
    #[test]
    fn the_batch_cancel_speaks_one_summary_and_consumes_the_marks() {
        let (mut ui, _cap) = ui_with_engine();
        let mut a = wf();
        a.id = "batch-a".into();
        a.name = "alpha".into();
        let mut b = wf();
        b.id = "batch-b".into();
        b.name = "beta".into();
        b.state = "ended:done".into();
        ui.store.insert(&a).unwrap();
        ui.store.insert(&b).unwrap();
        ui.wf_multi = vec!["batch-a".into(), "batch-b".into()];
        confirm_key(
            &mut ui,
            Action::CancelWorkflows {
                items: vec![
                    ("batch-a".into(), "alpha".into()),
                    ("batch-b".into(), "beta".into()),
                ],
            },
            None,
            &key('y'),
        )
        .unwrap();
        assert_eq!(
            ui.store.get("batch-a").unwrap().unwrap().state,
            "ended:cancelled",
            "the active row cancelled"
        );
        assert_eq!(
            ui.store.get("batch-b").unwrap().unwrap().state,
            "ended:done",
            "a standing verdict is not rewritten"
        );
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text() == "cancelled 1 · 1 already ended"),
            "one summary, honest counts: {:?}",
            ui.toasts
        );
        assert!(ui.wf_multi.is_empty(), "the marks are consumed");
        assert_eq!(
            ui.locally_cancelled_wf,
            vec!["batch-a".to_string()],
            "the quiet set joins per cancelled id"
        );
    }

    /// Wave 840: the confirm ADVERTISES `y yes` — and the yes used to die
    /// in silence when the store's cancel was a no-op (`Ok(false)`, a row
    /// already `ended:cancelled`) or failed (`Err` swallowed by
    /// `unwrap_or(false)`). The yes answers in words, every time.
    #[test]
    fn the_yes_never_dies_in_silence_on_an_already_cancelled_row() {
        let (mut ui, _cap) = ui_with_engine();
        ui.store.insert(&wf()).unwrap();
        let action = Action::CancelWorkflow {
            id: "confirm-wf".into(),
            name: "confirm proof".into(),
        };
        confirm_key(&mut ui, action.clone(), None, &key('y')).unwrap();
        assert_eq!(
            ui.store.get("confirm-wf").unwrap().unwrap().state,
            "ended:cancelled",
            "the first cancel takes"
        );
        // The SECOND yes on the same row: the cancel is a no-op now — the
        // old code answered with NOTHING (the silent-swallow class, wave
        // 839). The words name the workflow and the STANDING verdict
        // (wave 884: the verdict names itself, never a cancel that did
        // not happen).
        ui.toasts.clear();
        confirm_key(&mut ui, action, None, &key('y')).unwrap();
        assert!(ui.modal.is_none(), "y closes too");
        assert!(
            ui.toasts.iter().any(|t| {
                t.text().contains("confirm proof")
                    && t.text().contains("already ended:cancelled")
                    && t.text().contains("the verdict stands")
            }),
            "the repeated yes speaks the standing verdict: {:?}",
            ui.toasts
        );
    }

    /// Wave 1015 (live find): the operator's cancel bypasses the engine —
    /// a direct store write — so the engine's `end_line` never spoke for
    /// it, and the F3 journal never heard the end. The narrowed J-door
    /// (881) then showed a life that never ended: the store knew
    /// `ended:cancelled — cancelled by operator`, the journal kept the
    /// workflow parked forever. The verdict lands in the journal AT the
    /// press, the engine's own words (`end_line`), the console's own
    /// decision (agent `None`, the stall precedent). No-op arms speak in
    /// words only — no verdict happened, no row exists (884: the verdict
    /// stands, it is not re-announced).
    #[test]
    fn the_operators_cancel_lands_in_the_journal_the_life_ends_there_too() {
        let (mut ui, _cap) = ui_with_engine();
        ui.store.insert(&wf()).unwrap();
        let action = Action::CancelWorkflow {
            id: "confirm-wf".into(),
            name: "confirm proof".into(),
        };
        // `n` refuses: no verdict, no journal row.
        confirm_key(&mut ui, action.clone(), None, &key('n')).unwrap();
        assert!(
            ui.board
                .blocking_read()
                .journal
                .iter()
                .all(|l| !l.line.contains("confirm proof")),
            "a refused cancel is silent in the journal"
        );
        // `y` on the live row: the verdict lands.
        confirm_key(&mut ui, action.clone(), None, &key('y')).unwrap();
        let journal = ui.board.blocking_read().journal.clone();
        let rows: Vec<_> = journal
            .iter()
            .filter(|l| l.line.contains("confirm proof"))
            .collect();
        assert_eq!(rows.len(), 1, "exactly one row: {:?}", journal);
        assert_eq!(
            rows[0].line, "workflow confirm proof ended cancelled — cancelled by operator",
            "the engine's own ending words, why included (wave 1434): {}",
            rows[0].line
        );
        assert!(
            rows[0].agent.is_none(),
            "the console's own decision — no host holds it"
        );
        // The second yes is a no-op (`already ended:cancelled — the verdict
        // stands`): words, not a second row.
        ui.toasts.clear();
        confirm_key(&mut ui, action, None, &key('y')).unwrap();
        let journal = ui.board.blocking_read().journal.clone();
        assert_eq!(
            journal
                .iter()
                .filter(|l| l.line.contains("confirm proof"))
                .count(),
            1,
            "the standing verdict is not re-announced: {:?}",
            journal
        );
    }

    /// Wave 884: an `x` on a row that ended on its OWN terms (blocked — a
    /// source failed) refuses in words and keeps the verdict: the row is
    /// not re-labelled `cancelled`, the WHY stays on the contract.
    #[test]
    fn cancel_on_a_blocked_row_speaks_the_verdict_and_keeps_it() {
        let (mut ui, _cap) = ui_with_engine();
        ui.store.insert(&wf()).unwrap();
        ui.store
            .set_ended(
                "confirm-wf",
                drover_core::workflow::Ending::Blocked,
                Some("source local#abc failed: cancelled by user"),
            )
            .unwrap();
        confirm_key(
            &mut ui,
            Action::CancelWorkflow {
                id: "confirm-wf".into(),
                name: "confirm proof".into(),
            },
            None,
            &key('y'),
        )
        .unwrap();
        assert!(ui.modal.is_none(), "y closes too");
        let got = ui.store.get("confirm-wf").unwrap().unwrap();
        assert_eq!(got.state, "ended:blocked", "the verdict stands");
        assert_eq!(
            got.note.as_deref(),
            Some("source local#abc failed: cancelled by user"),
            "the WHY survives the operator's hand"
        );
        assert!(
            ui.toasts.iter().any(|t| {
                t.text().contains("confirm proof") && t.text().contains("already ended:blocked")
            }),
            "the toast names the standing verdict: {:?}",
            ui.toasts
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
                name: "confirm proof".into(),
            },
            None,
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
        confirm_key(&mut ui, action.clone(), None, &key('n')).unwrap();
        assert!(ui.modal.is_none(), "n closes the modal");
        assert!(
            crate::ui::direct_mode_tests::FAKE_WIRE_KILLS
                .lock()
                .unwrap()
                .is_empty(),
            "n must not kill"
        );
        confirm_key(&mut ui, action, None, &key('y')).unwrap();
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

    #[test]
    fn x_on_a_live_resume_row_opens_the_stop_confirm_and_y_cancels_on_the_wire() {
        // Wave 770: `X` in the journal stops a LIVE resumed task — the
        // waves-767/769 pain (a hanging resume was killed with kill -9
        // OUTSIDE the product). The guard drives the REAL journal handler:
        // X on the row a live task speaks through opens the confirm, esc
        // closes it cleanly, X → y sends TaskCancel to the wire, and the
        // ack speaks from the drain.
        crate::ui::direct_mode_tests::FAKE_WIRE_CANCELS
            .lock()
            .unwrap()
            .clear();
        let (mut ui, _cap) = ui_with_engine();
        ui.store
            .track_resume_task("local", "Echo w770-alive", "task-aaaaw770-rest-of-it")
            .unwrap();
        let short = drover_core::engine::short_id("task-aaaaw770-rest-of-it");
        let entries = vec![drover_core::board::JournalLine {
            t: 0,
            agent: Some("local".into()),
            line: format!("resumed \"Echo w770-alive\" on local → task {short}"),
        }];
        let open_journal = |ui: &mut Ui| {
            ui.modal = Some(Modal::Journal {
                entries: entries.clone(),
                query: crate::text_editor::TextEditor::default(),
                cursor: 0,
                can_stop: false,
                can_read: false,
                hx: 0,
            });
        };
        open_journal(&mut ui);
        crate::journal::journal_key(
            &mut ui,
            entries.clone(),
            crate::text_editor::TextEditor::default(),
            0,
            0,
            &key('X'),
        )
        .unwrap();
        let Some(Modal::Confirm {
            question,
            then_do,
            restore,
        }) = std::mem::take(&mut ui.modal)
        else {
            panic!("X on a live resume row must open the stop confirm");
        };
        assert!(
            question.contains("local") && question.contains(&short) && question.contains("w770"),
            "the confirm names the dialog, the host and the task: {question}"
        );
        // Esc is always a no (the key_close invariant) — and wave 800: the
        // question REPLACED the journal, so a no hands the JOURNAL back
        // (the reading surface never closes itself).
        confirm_key(
            &mut ui,
            *then_do,
            restore,
            &KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
        )
        .unwrap();
        assert!(
            matches!(ui.modal, Some(Modal::Journal { .. })),
            "a no hands the journal back, not a dead console"
        );
        // X again → y: the stop rides the wire detached (wave 745).
        open_journal(&mut ui);
        crate::journal::journal_key(
            &mut ui,
            entries,
            crate::text_editor::TextEditor::default(),
            0,
            0,
            &key('X'),
        )
        .unwrap();
        let Some(Modal::Confirm {
            then_do, restore, ..
        }) = std::mem::take(&mut ui.modal)
        else {
            panic!("the second X must open the stop confirm again");
        };
        confirm_key(&mut ui, *then_do, restore, &key('y')).unwrap();
        assert!(
            matches!(ui.modal, Some(Modal::Journal { .. })),
            "y answers and the journal comes back (wave 800)"
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while std::time::Instant::now() < deadline {
            let cancels = crate::ui::direct_mode_tests::FAKE_WIRE_CANCELS
                .lock()
                .unwrap();
            if cancels.contains(&"task-aaaaw770-rest-of-it".to_string()) {
                break;
            }
            drop(cancels);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let cancels = crate::ui::direct_mode_tests::FAKE_WIRE_CANCELS
            .lock()
            .unwrap();
        assert!(
            cancels.contains(&"task-aaaaw770-rest-of-it".to_string()),
            "y sent the TaskCancel to the wire: {cancels:?}"
        );
        drop(cancels);
        ui.drain_until_toast("stop sent");
    }

    #[test]
    fn x_on_a_non_resume_row_refuses_and_keeps_the_journal_open() {
        // The honest refusal: X is a stop, not a filter letter's twin — a
        // row no live resumed task speaks through stays put, the journal
        // is NOT closed (the invisible-modal class).
        let (mut ui, _cap) = ui_with_engine();
        let entries = vec![drover_core::board::JournalLine {
            t: 0,
            agent: Some("local".into()),
            line: "host joined".into(),
        }];
        ui.modal = Some(Modal::Journal {
            entries: entries.clone(),
            query: crate::text_editor::TextEditor::default(),
            cursor: 0,
            can_stop: false,
            can_read: false,
            hx: 0,
        });
        crate::journal::journal_key(
            &mut ui,
            entries,
            crate::text_editor::TextEditor::default(),
            0,
            0,
            &key('X'),
        )
        .unwrap();
        assert!(
            matches!(ui.modal, Some(Modal::Journal { .. })),
            "a refusal keeps the journal open"
        );
        assert!(
            ui.toasts.iter().any(|t| t.text().contains("not one")),
            "the refusal speaks: {:?}",
            ui.toasts.iter().map(|t| t.text()).collect::<Vec<_>>()
        );
    }

    /// The approve verdict's truth table (the shared words — the board's
    /// `y` and the detail's `y` can never drift): a release speaks the
    /// NAME, the refusal is the family's dead-end words, and a STORE
    /// ERROR speaks its own — never the refusal's words (the old detail
    /// lie), never a bare "approved" without the name (the old detail
    /// success).
    #[test]
    fn the_approve_verdict_speaks_all_three_legs() {
        assert_eq!(approve_words(&Ok(true), "w1125"), "approved w1125");
        assert_eq!(approve_words(&Ok(false), "w1125"), NOT_PARKED);
        assert_eq!(
            NOT_PARKED, "not parked at a gate",
            "one string, every surface"
        );
        let broken: anyhow::Result<bool> = Err(anyhow::anyhow!("file is not a database"));
        let words = approve_words(&broken, "w1125");
        assert!(
            words.starts_with("approve failed: "),
            "the error names itself: {words}"
        );
        assert!(
            words.contains("file is not a database"),
            "the store's own words ride: {words}"
        );
        assert!(
            !words.contains("not parked"),
            "an error never claims the refusal: {words}"
        );
        assert!(
            !words.contains("approved"),
            "an error never claims the release: {words}"
        );
        // The 1299 law at the verdict's mouth: a CHAINED store error
        // (context over the sqlite word) rides whole — the outer word
        // alone would leave the operator's WHY on the deeper level.
        let chained: anyhow::Result<bool> =
            Err(anyhow::anyhow!("file is not a database").context("approve workflow"));
        let chained_words = approve_words(&chained, "w1300");
        assert!(
            chained_words.contains("approve workflow: file is not a database"),
            "the whole chain rides the verdict: {chained_words}"
        );
    }
}
