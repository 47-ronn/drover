//! Wave 728: a paste is ONE delivery. With bracketed paste enabled the
//! chunk arrives as a single `Event::Paste` and lands whole where TYPING
//! lands — never as a burst of keys (a pasted newline used to fire the
//! compose line or submit a form halfway through; a pasted Tab/digit
//! switched views). Guards: the routing (compose / board filter /
//! direct / form fields / copy search) and the invariants (a paste
//! never closes a modal, refuses over the cap whole, says honestly
//! where it landed nowhere).

use super::*;
use crate::paste::paste_text;
use crate::ui::direct_mode_tests::ui_with_engine;

fn arm_form(field: usize) -> Modal {
    Modal::ArmForm(ArmFormData {
        field,
        name: TextEditor::new("w", true),
        dst: TextEditor::new("local", true),
        prompt: TextEditor::new("", true),
        verify: TextEditor::new("", true),
        verify_on: TextEditor::new("", true),
        max_iter: TextEditor::new("", true),
        wake_in: TextEditor::new("", true),
        join_any: false,
        src: TextEditor::new("", true),
        gate: false,
    })
}

#[test]
fn paste_into_compose_lands_whole_on_one_line_and_never_fires() {
    let (mut ui, cap) = ui_with_engine();
    paste_text(&mut ui, "echo one\ntwo\tthree\n2").unwrap();
    assert_eq!(
        ui.input.as_str(),
        "echo one two three 2",
        "folded to ONE line, whole"
    );
    assert!(ui.modal.is_none());
    assert!(
        matches!(cap.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)),
        "a paste never presses Enter on the compose line"
    );
}

#[test]
fn pasted_digits_and_tabs_carry_no_key_semantics_in_compose() {
    let (mut ui, _cap) = ui_with_engine();
    paste_text(&mut ui, "12\t3").unwrap();
    assert_eq!(ui.view, View::Screen, "a paste is text, not the view arm");
    assert_eq!(ui.input.as_str(), "12 3");
}

#[test]
fn paste_into_the_board_filter_lands_in_the_query() {
    let (mut ui, _cap) = ui_with_engine();
    ui.view = View::Workflows;
    ui.wf_filter.typing = true;
    paste_text(&mut ui, "w72\n6").unwrap();
    assert_eq!(ui.wf_filter.text(), "w72 6");
    assert!(ui.wf_filter.typing, "the filter stays open");
    assert_eq!(ui.view, View::Workflows, "no view jump mid-filter");
}

#[test]
fn paste_outside_typing_says_nowhere_and_never_jumps_views() {
    let (mut ui, _cap) = ui_with_engine();
    ui.view = View::Workflows;
    paste_text(&mut ui, "1").unwrap();
    assert_eq!(
        ui.view,
        View::Workflows,
        "a pasted `1` must not arm the view switch"
    );
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("nowhere to paste")),
        "honest feedback: {:?}",
        ui.toasts
    );
    ui.view = View::Hosts;
    paste_text(&mut ui, "d").unwrap();
    assert_eq!(ui.view, View::Hosts);
}

#[test]
fn direct_paste_is_one_atomic_pane_send() {
    let (mut ui, cap) = ui_with_engine();
    ui.direct = true;
    paste_text(&mut ui, "echo one\ntwo").unwrap();
    let (text, enter, keys) = cap.recv().unwrap();
    assert_eq!(
        text, "echo one\ntwo",
        "the chunk rides whole, newlines intact"
    );
    assert!(!enter, "a paste never presses Enter");
    assert!(keys.is_none());
    assert!(
        matches!(cap.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)),
        "ONE send, not a burst"
    );
}

#[test]
fn direct_paste_rides_after_the_typed_burst() {
    let (mut ui, cap) = ui_with_engine();
    ui.direct = true;
    ui.direct_buf = "typed ".into();
    paste_text(&mut ui, "pasted").unwrap();
    assert_eq!(cap.recv().unwrap().0, "typed ", "the burst flushes first");
    assert_eq!(cap.recv().unwrap().0, "pasted");
}

/// Wave 745: order IS semantics, off-thread too. The typed burst must
/// land before the key that flushed it — one FIFO worker guarantees
/// delivery order equals press order even though neither send waited
/// for the other.
#[test]
fn the_typed_burst_lands_before_the_key_that_flushes_it() {
    let press = |code: KeyCode| {
        let mut k = KeyEvent::new(code, KeyModifiers::NONE);
        k.kind = KeyEventKind::Press;
        k
    };
    let (mut ui, cap) = ui_with_engine();
    let board = ui.board.blocking_read().clone();
    ui.direct = true;
    handle_key(&mut ui, &board, press(KeyCode::Char('l'))).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Char('s'))).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    let (text, enter, keys) = cap.recv().unwrap();
    assert_eq!(text, "ls", "the burst lands whole");
    assert!(!enter);
    let (_, _, keys2) = cap.recv().unwrap();
    assert_eq!(
        keys2.as_deref(),
        Some("Enter"),
        "the flushing key rides AFTER the text it flushes"
    );
    assert!(keys.is_none());
}

#[test]
fn paste_in_the_arm_form_prompt_keeps_its_rows_and_never_leaves_the_field() {
    let (mut ui, _cap) = ui_with_engine();
    ui.modal = Some(arm_form(2));
    paste_text(&mut ui, "deploy\nnow").unwrap();
    let Modal::ArmForm(f) = ui.modal.as_ref().unwrap() else {
        panic!("the form survives the paste");
    };
    // The prompt is the contract's multi-line field (the send form's
    // payload shape): the paste rides VERBATIM — its newlines are the
    // rows the form arms and the row-per-line render shows. The old fold
    // painted a pasted chunk as one concatenated line (the wave-1106
    // live find; the wave-730 lesson, live again one form over).
    assert_eq!(f.prompt.as_str(), "deploy\nnow");
    assert_eq!(
        f.name.as_str(),
        "w",
        "only the focused field took the paste"
    );
    assert_eq!(f.dst.as_str(), "local");
}

#[test]
fn paste_in_the_arm_form_one_line_fields_still_fold() {
    // verify is a command — one line by contract. Its paste folds, the
    // prompt's does not: the field's own contract decides.
    let (mut ui, _cap) = ui_with_engine();
    ui.modal = Some(arm_form(3));
    paste_text(&mut ui, "test -f a\nb").unwrap();
    let Modal::ArmForm(f) = ui.modal.as_ref().unwrap() else {
        panic!("the form survives the paste");
    };
    assert_eq!(f.verify.as_str(), "test -f a b", "one line, folded");
    assert_eq!(
        f.prompt.as_str(),
        "",
        "the fold never leaks into the prompt"
    );
}

#[test]
fn paste_on_a_toggle_row_of_the_arm_form_is_honest() {
    let (mut ui, _cap) = ui_with_engine();
    ui.modal = Some(arm_form(9)); // the gate row is a checkbox, no editor
    paste_text(&mut ui, "x").unwrap();
    let Modal::ArmForm(f) = ui.modal.as_ref().unwrap() else {
        panic!("the form survives the paste");
    };
    assert_eq!(f.prompt.as_str(), "", "a toggle row takes no text");
    assert!(ui
        .toasts
        .iter()
        .any(|t| t.text.contains("nowhere to paste")));
}

#[test]
fn paste_into_the_send_form_lands_in_its_focused_field() {
    let (mut ui, _cap) = ui_with_engine();
    ui.modal = Some(Modal::SendForm {
        field: 2,
        to: TextEditor::from("local"),
        topic: TextEditor::new("t", true),
        payload: TextEditor::new("", true),
        inbox_return: None,
    });
    paste_text(&mut ui, "line one\nline two").unwrap();
    let Modal::SendForm { payload, topic, .. } = ui.modal.as_ref().unwrap() else {
        panic!("the form survives the paste");
    };
    // The payload is a LETTER: the paste rides verbatim (the spine
    // carries multi-line payload; the wave-730 find was this fold).
    assert_eq!(payload.as_str(), "line one\nline two");
    assert_eq!(topic.as_str(), "t", "only the focused field took the paste");
}

#[test]
fn paste_into_the_send_form_still_folds_the_one_line_fields() {
    // to/topic ride single-line surfaces (the delivery header, the
    // inbox rows — the spine refuses a multi-line to): their fold is
    // the contract, only the payload's verbatim is new.
    let (mut ui, _cap) = ui_with_engine();
    ui.modal = Some(Modal::SendForm {
        field: 0,
        to: TextEditor::from("local"),
        topic: TextEditor::new("t", true),
        payload: TextEditor::new("", true),
        inbox_return: None,
    });
    paste_text(&mut ui, "vm\nextra").unwrap();
    let Modal::SendForm { to, payload, .. } = ui.modal.as_ref().unwrap() else {
        panic!("the form survives the paste");
    };
    assert_eq!(to.as_str(), "localvm extra", "the paste folds to ONE line");
    assert!(!to.as_str().contains('\n'));
    assert_eq!(
        payload.as_str(),
        "",
        "only the focused field took the paste"
    );
}

#[test]
fn ctrl_j_breaks_a_line_inside_the_payload_only() {
    let (mut ui, _cap) = ui_with_engine();
    ui.modal = Some(Modal::SendForm {
        field: 2,
        to: TextEditor::from("local"),
        topic: TextEditor::new("t", true),
        payload: TextEditor::from("one"),
        inbox_return: None,
    });
    let b = ui.board.blocking_read().clone();
    handle_key(
        &mut ui,
        &b,
        KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL),
    )
    .unwrap();
    let Modal::SendForm { payload, .. } = ui.modal.as_ref().unwrap() else {
        panic!("the form survives the break");
    };
    assert_eq!(payload.as_str(), "one\n", "ctrl+j = a letter's newline");
    // The `to` field is one-line: ctrl+j is not a break there (the
    // editor drops it; the form rides intact).
    ui.modal = Some(Modal::SendForm {
        field: 0,
        to: TextEditor::from("local"),
        topic: TextEditor::new("t", true),
        payload: TextEditor::new("", true),
        inbox_return: None,
    });
    handle_key(
        &mut ui,
        &b,
        KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL),
    )
    .unwrap();
    let Modal::SendForm { to, .. } = ui.modal.as_ref().unwrap() else {
        panic!("the form survives");
    };
    assert_eq!(to.as_str(), "local", "no newline in the one-line field");
}

#[test]
fn the_submitted_letter_rides_the_store_verbatim() {
    // The whole path: the form's Enter queues the envelope — the
    // multi-line payload must reach the store exactly as written
    // (delivery embeds it in the prompt; a fold here would be a
    // silent meaning change).
    let (mut ui, _cap) = ui_with_engine();
    let mut payload = TextEditor::new("", false);
    payload.insert_verbatim("line one\nline two\nline three");
    ui.modal = Some(Modal::SendForm {
        field: 2,
        to: TextEditor::from("local"),
        topic: TextEditor::new("review", true),
        payload,
        inbox_return: None,
    });
    let b = ui.board.blocking_read().clone();
    handle_key(
        &mut ui,
        &b,
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
    )
    .unwrap();
    assert!(ui.modal.is_none(), "a valid submit closes the form");
    let envs = ui.store.envelopes().unwrap();
    let env = envs.iter().find(|e| e.payload.contains('\n')).unwrap();
    assert_eq!(env.payload, "line one\nline two\nline three");
    assert_eq!(env.to_agent, "local");
    assert_eq!(env.topic, "review");
}

#[test]
fn paste_never_closes_a_modal_without_a_text_field() {
    let (mut ui, _cap) = ui_with_engine();
    ui.modal = Some(Modal::Confirm {
        question: "kill pane?".into(),
        then_do: Box::new(Action::CancelWorkflow {
            id: "x".into(),
            name: "x".into(),
        }),
        restore: None,
    });
    paste_text(&mut ui, "y").unwrap();
    assert!(
        matches!(ui.modal, Some(Modal::Confirm { .. })),
        "a paste may never close (let alone recreate) a modal"
    );
    assert!(ui
        .toasts
        .iter()
        .any(|t| t.text.contains("nowhere to paste")));
}

/// Waves 805/806: the three pickers' type-to-filter queries are real
/// editors — a paste lands AT THE CARET while typing, the cursor is
/// reseated onto the shown set (a pasted filter may hide the row the
/// cursor named), the surface never closes.
#[test]
fn paste_lands_at_the_caret_of_the_picker_filters() {
    let (mut ui, _cap) = ui_with_engine();
    use drover_core::remote_agents_shared::SessionMeta;
    // The dialogs picker, typing.
    let mk = |id: &str, title: &str| SessionMeta {
        provider: "opencode".into(),
        id: id.into(),
        title: title.into(),
        updated: 0,
        cwd: None,
        resumable: true,
    };
    ui.modal = Some(Modal::DialogPicker {
        query: TextEditor::new("", true),
        typing: true,
        agent: "local".into(),
        agent_id: "aid".into(),
        sessions: vec![mk("s1", "alpha dialog"), mk("s2", "beta dialog")],
        active: vec![],
        cursor: 0,
        win: 0,
    });
    paste_text(&mut ui, "al\npha").unwrap();
    match &ui.modal {
        Some(Modal::DialogPicker { query, typing, .. }) => {
            assert_eq!(query.as_str(), "al pha", "one line at the caret");
            assert!(typing, "the picker stays open mid-filter");
        }
        other => panic!("the dialogs picker stays, got {other:?}"),
    }
    // The model picker, typing.
    ui.modal = Some(Modal::ModelPicker(crate::model_picker::ModelPickerState {
        path: String::new(),
        query: TextEditor::new("", true),
        typing: true,
        win: 0,
        agent: "local".into(),
        kind: AgentKind::Opencode,
        models: vec!["opencode/alpha".into(), "opencode/beta".into()],
        current: None,
        cursor: 0,
        job: None,
    }));
    paste_text(&mut ui, "beta").unwrap();
    match &ui.modal {
        Some(Modal::ModelPicker(p)) => {
            assert_eq!(p.query.as_str(), "beta");
            assert!(p.typing, "the model picker stays open mid-filter");
        }
        other => panic!("the model picker stays, got {other:?}"),
    }
    // The src picker, typing — the pasted filter hides the row the
    // cursor named, so the cursor reseats onto the shown set.
    let mut form = match arm_form(0) {
        Modal::ArmForm(f) => f,
        _ => unreachable!(),
    };
    form.src = TextEditor::new("", true);
    ui.modal = Some(Modal::SrcPicker(SrcPickerState {
        form,
        agent: "local".into(),
        hosts: vec!["local".into()],
        host_idx: 0,
        tasks: vec![
            drover_core::remote_agents_shared::AutonomousTask {
                id: "t1".into(),
                initiator: None,
                prompt: "first task".into(),
                status: drover_core::remote_agents_shared::TaskStatus::Running,
                result: None,
                error: None,
                created_at: 1,
                started_at: None,
                finished_at: None,
                exit_code: None,
            },
            drover_core::remote_agents_shared::AutonomousTask {
                id: "t2".into(),
                initiator: None,
                prompt: "second task".into(),
                status: drover_core::remote_agents_shared::TaskStatus::Queued,
                result: None,
                error: None,
                created_at: 1,
                started_at: None,
                finished_at: None,
                exit_code: None,
            },
        ],
        picked: vec![],
        cursor: 0, // names "first task" — the paste hides it
        query: TextEditor::new("", true),
        typing: true,
        win: 0,
    }));
    paste_text(&mut ui, "second").unwrap();
    match &ui.modal {
        Some(Modal::SrcPicker(p)) => {
            assert_eq!(p.query.as_str(), "second");
            assert!(p.typing, "the src picker stays open mid-filter");
            assert_eq!(
                p.cursor, 1,
                "the cursor reseated onto the shown row, not hidden row 0"
            );
        }
        other => panic!("the src picker stays, got {other:?}"),
    }
    // The dst host picker (wave 809, the family's newest member),
    // typing — the pasted filter hides the row the cursor named.
    ui.modal = Some(Modal::HostPicker(crate::ui::HostPickerState {
        target: crate::ui::PickerTarget::Arm(crate::ui::ArmFormData {
            field: 1,
            name: TextEditor::new("", true),
            dst: TextEditor::new("", true),
            prompt: TextEditor::new("", true),
            verify: TextEditor::new("", true),
            verify_on: TextEditor::new("", true),
            max_iter: TextEditor::new("", true),
            wake_in: TextEditor::new("", true),
            join_any: false,
            gate: false,
            src: TextEditor::new("", true),
        }),
        hosts: vec!["kkk".into(), "local".into()],
        cursor: 0, // names "kkk" — the paste hides it
        query: TextEditor::new("", true),
        typing: true,
        win: 0,
    }));
    paste_text(&mut ui, "local").unwrap();
    match &ui.modal {
        Some(Modal::HostPicker(p)) => {
            assert_eq!(p.query.as_str(), "local", "one line at the caret");
            assert!(p.typing, "the host picker stays open mid-filter");
            assert_eq!(
                p.cursor, 1,
                "the cursor reseated onto the shown host, not hidden row 0"
            );
        }
        other => panic!("the host picker stays, got {other:?}"),
    }
}

/// A paste on an IDLE picker filter (not typing) goes nowhere — the
/// surface and its query stay untouched, and the paste says so.
#[test]
fn paste_on_an_idle_picker_filter_says_nowhere() {
    let (mut ui, _cap) = ui_with_engine();
    use drover_core::remote_agents_shared::SessionMeta;
    ui.modal = Some(Modal::DialogPicker {
        query: TextEditor::new("", true),
        typing: false,
        agent: "local".into(),
        agent_id: "aid".into(),
        sessions: vec![SessionMeta {
            provider: "opencode".into(),
            id: "s1".into(),
            title: "alpha".into(),
            updated: 0,
            cwd: None,
            resumable: true,
        }],
        active: vec![],
        cursor: 0,
        win: 0,
    });
    paste_text(&mut ui, "junk").unwrap();
    let Some(Modal::DialogPicker { query, .. }) = &ui.modal else {
        panic!("the picker stays, got {:?}", ui.modal)
    };
    assert_eq!(query.as_str(), "", "an idle filter takes no paste");
    assert!(ui
        .toasts
        .iter()
        .any(|t| t.text.contains("nowhere to paste")));
    // Same contract for the src picker.
    ui.toasts.clear();
    let mut form = match arm_form(0) {
        Modal::ArmForm(f) => f,
        _ => unreachable!(),
    };
    form.src = TextEditor::new("", true);
    ui.modal = Some(Modal::SrcPicker(SrcPickerState {
        form,
        agent: "local".into(),
        hosts: vec!["local".into()],
        host_idx: 0,
        tasks: vec![],
        picked: vec![],
        cursor: 0,
        query: TextEditor::new("", true),
        typing: false,
        win: 0,
    }));
    paste_text(&mut ui, "junk").unwrap();
    let Some(Modal::SrcPicker(p)) = &ui.modal else {
        panic!("the picker stays, got {:?}", ui.modal)
    };
    assert_eq!(p.query.as_str(), "");
    assert!(ui
        .toasts
        .iter()
        .any(|t| t.text.contains("nowhere to paste")));
    // Same contract for the dst host picker (wave 809).
    ui.toasts.clear();
    ui.modal = Some(Modal::HostPicker(crate::ui::HostPickerState {
        target: crate::ui::PickerTarget::Arm(crate::ui::ArmFormData {
            field: 1,
            name: TextEditor::new("", true),
            dst: TextEditor::new("", true),
            prompt: TextEditor::new("", true),
            verify: TextEditor::new("", true),
            verify_on: TextEditor::new("", true),
            max_iter: TextEditor::new("", true),
            wake_in: TextEditor::new("", true),
            join_any: false,
            gate: false,
            src: TextEditor::new("", true),
        }),
        hosts: vec!["local".into()],
        cursor: 0,
        query: TextEditor::new("", true),
        typing: false,
        win: 0,
    }));
    paste_text(&mut ui, "junk").unwrap();
    let Some(Modal::HostPicker(p)) = &ui.modal else {
        panic!("the picker stays, got {:?}", ui.modal)
    };
    assert_eq!(p.query.as_str(), "");
    assert!(ui
        .toasts
        .iter()
        .any(|t| t.text.contains("nowhere to paste")));
}

#[test]
fn copy_paste_goes_to_the_search_prompt_only() {
    let (mut ui, _cap) = ui_with_engine();
    ui.copy = Some(crate::copy_mode::CopyState::default());
    ui.copy_search = Some("err".into());
    paste_text(&mut ui, "or\nfail").unwrap();
    assert_eq!(ui.copy_search.as_deref(), Some("error fail"));
    assert!(ui.copy.is_some(), "copy mode stays open");
    // No prompt open → honest, and copy mode stays intact.
    ui.copy_search = None;
    paste_text(&mut ui, "x").unwrap();
    assert!(ui.copy.is_some());
    assert!(ui
        .toasts
        .iter()
        .any(|t| t.text.contains("nowhere to paste")));
}

#[test]
fn paste_over_the_cap_is_refused_whole() {
    let (mut ui, cap) = ui_with_engine();
    let big = "x".repeat(crate::paste::PASTE_MAX + 1);
    paste_text(&mut ui, &big).unwrap();
    assert!(ui.input.as_str().is_empty(), "refused at the border, whole");
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("paste dropped")),
        "the refusal says so: {:?}",
        ui.toasts
    );
    assert!(matches!(
        cap.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Empty)
    ));
}
