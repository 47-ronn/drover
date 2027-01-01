//! The F-family's word at the swallow (wave 1458, the live find): over an
//! AUTHORED modal F1/F3/F4 died in TOTAL silence — the header hints
//! "F1 help · F3 journal" on every view, the operator presses, the screen
//! answers nothing, and the hunt for the vanished key costs minutes (the
//! live session lost exactly that to an open dialogs picker). The 1311
//! law freed only the READING overlays; the authored family kept the
//! swallow BY DESIGN (a verb never destroys authored input) — but the
//! silence was the defect. These pins watch the word: the toast names
//! the surface and esc's way out, the swallow itself never moves.

use super::*;
use crate::ui::key_close_tests::{bare_ui, key};

/// The words fn is total and names the surface an operator reads (the
/// 914 dictionary — "the dialogs picker", not the trace's "dialogs").
#[test]
fn the_verb_waits_words_name_the_surface_the_operator_reads() {
    let picker = Modal::DialogPicker {
        agent: "local".into(),
        agent_id: "aid".into(),
        sessions: vec![],
        active: vec![],
        cursor: 0,
        query: crate::text_editor::TextEditor::new("", false),
        typing: false,
        win: 0,
    };
    assert_eq!(authored_surface_word(&picker), "the dialogs picker");

    let forms = [
        Modal::PaneForm {
            field: 0,
            agent: crate::text_editor::TextEditor::new("", true),
            name: crate::text_editor::TextEditor::new("", true),
            cwd: crate::text_editor::TextEditor::new("", true),
            cli_idx: 0,
            clis: vec![0],
            job: None,
        },
        Modal::ResumeForm {
            agent: "local".into(),
            agent_id: "aid".into(),
            provider: "opencode".into(),
            id: "ses_1".into(),
            title: "t".into(),
            prompt: crate::text_editor::TextEditor::new("", true),
        },
    ];
    assert_eq!(authored_surface_word(&forms[0]), "the pane form");
    assert_eq!(authored_surface_word(&forms[1]), "the resume form");

    let confirm = Modal::Confirm {
        question: "cancel workflow 'w1'?".into(),
        then_do: Box::new(Action::CancelWorkflow {
            id: "w1".into(),
            name: "w1".into(),
        }),
        restore: None,
    };
    assert_eq!(authored_surface_word(&confirm), "the question");
}

/// The contract, on the real dispatcher: F1 over an AUTHORED modal (the
/// dialogs picker) speaks — the toast names help and the way out — and
/// the picker STAYS (the swallow law: a verb never destroys authored
/// input; esc is the way out).
#[test]
fn f1_over_an_authored_modal_speaks_and_the_swallow_stands() {
    let mut ui = bare_ui();
    ui.view = View::Hosts;
    ui.modal = Some(Modal::DialogPicker {
        agent: "local".into(),
        agent_id: "aid".into(),
        sessions: vec![],
        active: vec![],
        cursor: 0,
        query: crate::text_editor::TextEditor::new("", false),
        typing: false,
        win: 0,
    });
    let before = ui.toasts.len();
    handle_key(
        &mut ui,
        &Board::default(),
        key(KeyCode::F(1), KeyModifiers::NONE),
    )
    .expect("F1 over the picker rides the swallow");

    let Some(Modal::DialogPicker { .. }) = ui.modal.as_ref() else {
        panic!("the swallow law stands: the picker is still open");
    };
    assert_eq!(
        ui.toasts.len(),
        before + 1,
        "one word per refused verb, not a flood"
    );
    let word = ui.toasts.last().expect("the toast").text.as_str();
    assert!(
        word.contains("help waits — esc leaves the dialogs picker first"),
        "the word names the verb, the surface and the way out: {word}"
    );
}

/// F3 and F4 ride the same word family (each names ITS surface): over
/// the inbox — an authored reader the 1311 law never freed — the journal
/// and settings wait for esc in words.
#[test]
fn f3_and_f4_over_the_inbox_speak_their_own_names() {
    let mut ui = bare_ui();
    ui.view = View::Workflows;
    ui.modal = Some(Modal::Inbox {
        mail: vec![],
        cursor: 0,
        query: crate::text_editor::TextEditor::default(),
        typing: false,
    });

    handle_key(
        &mut ui,
        &Board::default(),
        key(KeyCode::F(3), KeyModifiers::NONE),
    )
    .expect("F3 over the inbox speaks");
    let word = ui.toasts.last().expect("the F3 toast").text.as_str();
    assert!(
        word.contains("the journal waits — esc leaves the inbox first"),
        "F3's word names the journal and the inbox: {word}"
    );
    assert!(
        matches!(ui.modal.as_ref(), Some(Modal::Inbox { .. })),
        "the inbox survives the verb"
    );

    handle_key(
        &mut ui,
        &Board::default(),
        key(KeyCode::F(4), KeyModifiers::NONE),
    )
    .expect("F4 over the inbox speaks");
    let word = ui.toasts.last().expect("the F4 toast").text.as_str();
    assert!(
        word.contains("settings wait — esc leaves the inbox first"),
        "F4's word names settings and the inbox: {word}"
    );
}

/// The contrast pin (the 1311 law keeps its pass-through): F1 over the
/// help — a READING surface — toggles the help CLOSED and says NOTHING.
/// The word family must never double-speak where a pass-through exists.
#[test]
fn f1_over_a_reading_surface_still_passes_through_and_never_speaks() {
    let mut ui = bare_ui();
    ui.view = View::Workflows;
    ui.modal = Some(Modal::Info {
        title: " help ".into(),
        body: crate::help::HELP.into(),
        scroll: 0,
        filter: None,
        applied: String::new(),
    });
    let before = ui.toasts.len();
    handle_key(
        &mut ui,
        &Board::default(),
        key(KeyCode::F(1), KeyModifiers::NONE),
    )
    .expect("F1 over the help toggles");

    assert!(
        ui.modal.is_none(),
        "the reading pass-through: the same verb toggles its own surface closed"
    );
    assert_eq!(
        ui.toasts.len(),
        before,
        "the word family stays out of the reading law's way"
    );
}

/// The 1459 classifier: the fields OWN the answer. A typing filter edits
/// (false), an idle one ate (true); the transcript's open line edits, a
/// closed line ate; Confirm ANSWERS any other key (never silent); the
/// editors' kill-to-end chord is handled (false).
#[test]
fn the_ctrl_k_classifier_reads_the_fields_that_own_the_answer() {
    let mk_picker = |typing: bool| Modal::DialogPicker {
        agent: "local".into(),
        agent_id: "aid".into(),
        sessions: vec![],
        active: vec![],
        cursor: 0,
        query: crate::text_editor::TextEditor::new("", false),
        typing,
        win: 0,
    };
    assert!(
        !ctrl_k_silent(&mk_picker(true)),
        "a typing filter edits — the chord is kill-to-end"
    );
    assert!(
        ctrl_k_silent(&mk_picker(false)),
        "the idle picker list ate the chord"
    );

    let mk_inbox = |typing: bool| Modal::Inbox {
        mail: vec![],
        cursor: 0,
        query: crate::text_editor::TextEditor::default(),
        typing,
    };
    assert!(!ctrl_k_silent(&mk_inbox(true)));
    assert!(ctrl_k_silent(&mk_inbox(false)));

    let with_line = Modal::TaskTranscript {
        wf_name: "w1".into(),
        agent: "local".into(),
        task: None,
        scroll: 0,
        hx: 0,
        at_tail: true,
        verify: vec![],
        wf_id: None,
        verify_ts: 0,
        receipt: None,
        job: None,
        restore: None,
        filter: Some(crate::text_editor::TextEditor::new("", false)),
        applied: String::new(),
        history: vec![],
        hcur: 0,
    };
    assert!(
        !ctrl_k_silent(&with_line),
        "the transcript's open filter line edits"
    );
    // The same transcript with the line closed — the silent shape (an
    // enum variant has no struct-update syntax: name the fields).
    let closed = Modal::TaskTranscript {
        wf_name: "w1".into(),
        agent: "local".into(),
        task: None,
        scroll: 0,
        hx: 0,
        at_tail: true,
        verify: vec![],
        wf_id: None,
        verify_ts: 0,
        receipt: None,
        job: None,
        restore: None,
        filter: None,
        applied: String::new(),
        history: vec![],
        hcur: 0,
    };
    assert!(ctrl_k_silent(&closed), "the closed line ate the chord");

    let confirm = Modal::Confirm {
        question: "cancel workflow 'w1'?".into(),
        then_do: Box::new(Action::CancelWorkflow {
            id: "w1".into(),
            name: "w1".into(),
        }),
        restore: None,
    };
    assert!(
        !ctrl_k_silent(&confirm),
        "the question ANSWERS any other key — never silent"
    );

    assert!(
        !ctrl_k_silent(&Modal::PaneForm {
            field: 0,
            agent: crate::text_editor::TextEditor::new("", true),
            name: crate::text_editor::TextEditor::new("", true),
            cwd: crate::text_editor::TextEditor::new("", true),
            cli_idx: 0,
            clis: vec![0],
            job: None,
        }),
        "the form's ctrl+k is the kill-to-end chord"
    );
    assert!(
        ctrl_k_silent(&Modal::SearchHits {
            agent: "local".into(),
            hits: vec![],
            cursor: 0,
            win: 0,
        }),
        "the editor-less hits reader ate the chord"
    );
}

/// The chord's word on the real dispatcher: ctrl+k over the IDLE dialogs
/// picker names the palette and the way out — and the picker stands (the
/// swallow law).
#[test]
fn ctrl_k_over_an_idle_picker_names_the_palette_and_the_way_out() {
    let mut ui = bare_ui();
    ui.view = View::Hosts;
    ui.modal = Some(Modal::DialogPicker {
        agent: "local".into(),
        agent_id: "aid".into(),
        sessions: vec![],
        active: vec![],
        cursor: 0,
        query: crate::text_editor::TextEditor::new("", false),
        typing: false,
        win: 0,
    });
    let before = ui.toasts.len();
    handle_key(
        &mut ui,
        &Board::default(),
        key(KeyCode::Char('k'), KeyModifiers::CONTROL),
    )
    .expect("ctrl+k over the idle picker speaks");

    assert!(
        matches!(ui.modal.as_ref(), Some(Modal::DialogPicker { .. })),
        "the picker stands — the swallow law"
    );
    let word = ui.toasts.last().expect("the toast").text.as_str();
    assert!(
        word.contains("the palette waits — esc leaves the dialogs picker first"),
        "the word names the palette verb and the way out: {word}"
    );
    assert_eq!(ui.toasts.len(), before + 1, "one word per press");
}

/// Two negatives guard the word from lying: a TYPING picker edits the
/// chord (no word), and the SAME chord on [1] screen — the pane's
/// kill-chord world — never names the palette.
#[test]
fn the_ctrl_k_word_never_fires_where_the_chord_edits_or_belongs_to_the_pane() {
    // Typing picker: the editor ate the chord.
    let mut ui = bare_ui();
    ui.view = View::Hosts;
    ui.modal = Some(Modal::DialogPicker {
        agent: "local".into(),
        agent_id: "aid".into(),
        sessions: vec![],
        active: vec![],
        cursor: 0,
        query: crate::text_editor::TextEditor::new("query", false),
        typing: true,
        win: 0,
    });
    let before = ui.toasts.len();
    handle_key(
        &mut ui,
        &Board::default(),
        key(KeyCode::Char('k'), KeyModifiers::CONTROL),
    )
    .expect("ctrl+k rides the typing filter");
    assert_eq!(
        ui.toasts.len(),
        before,
        "the editor ate the chord — no word"
    );
    assert!(
        matches!(
            ui.modal.as_ref(),
            Some(Modal::DialogPicker { typing: true, .. })
        ),
        "the picker stays in its typing mode"
    );

    // [1] screen: ctrl+k is the pane's chord — the palette word would lie.
    let mut ui = bare_ui();
    ui.view = View::Screen;
    ui.modal = Some(Modal::DialogPicker {
        agent: "local".into(),
        agent_id: "aid".into(),
        sessions: vec![],
        active: vec![],
        cursor: 0,
        query: crate::text_editor::TextEditor::new("", false),
        typing: false,
        win: 0,
    });
    let before = ui.toasts.len();
    handle_key(
        &mut ui,
        &Board::default(),
        key(KeyCode::Char('k'), KeyModifiers::CONTROL),
    )
    .expect("ctrl+k on [1] stays the pane's chord world");
    assert_eq!(
        ui.toasts.len(),
        before,
        "the palette word never names a verb [1] does not advertise"
    );
}

/// The 1460 view family on the real dispatcher: a digit over the IDLE
/// dialogs picker names ITS target view and the way out — and the picker
/// stands (the swallow law). Each digit names its own view (the total
/// names law).
#[test]
fn a_view_digit_over_an_idle_picker_names_its_view_and_the_way_out() {
    let mut ui = bare_ui();
    ui.view = View::Hosts;
    ui.modal = Some(Modal::DialogPicker {
        agent: "local".into(),
        agent_id: "aid".into(),
        sessions: vec![],
        active: vec![],
        cursor: 0,
        query: crate::text_editor::TextEditor::new("", false),
        typing: false,
        win: 0,
    });
    let before = ui.toasts.len();
    handle_key(
        &mut ui,
        &Board::default(),
        key(KeyCode::Char('2'), KeyModifiers::NONE),
    )
    .expect("the digit rides the swallow");

    assert!(
        matches!(ui.modal.as_ref(), Some(Modal::DialogPicker { .. })),
        "the picker stands — the swallow law"
    );
    let word = ui.toasts.last().expect("the toast").text.as_str();
    assert!(
        word.contains("view 2 waits — esc leaves the dialogs picker first"),
        "the word names the target view and the way out: {word}"
    );
    assert_eq!(ui.toasts.len(), before + 1, "one word per press");

    // The family's total names: 1 and 3 speak their own views.
    assert_eq!(super::view_waits_word('1'), "view 1 waits");
    assert_eq!(super::view_waits_word('3'), "view 3 waits");
}

/// Two negatives guard the digit's word from lying — the word borrows the
/// global arms' OWN gate: on [1] digits type into the compose line (the
/// agent's keyboard), and a typing board filter owns the keys (the 726
/// find).
#[test]
fn the_digit_word_never_fires_where_the_digit_would_type() {
    let mk = || Modal::DialogPicker {
        agent: "local".into(),
        agent_id: "aid".into(),
        sessions: vec![],
        active: vec![],
        cursor: 0,
        query: crate::text_editor::TextEditor::new("", false),
        typing: false,
        win: 0,
    };

    // [1] screen: the digit would land in the compose line.
    let mut ui = bare_ui();
    ui.view = View::Screen;
    ui.modal = Some(mk());
    let before = ui.toasts.len();
    handle_key(
        &mut ui,
        &Board::default(),
        key(KeyCode::Char('2'), KeyModifiers::NONE),
    )
    .expect("the digit on [1] stays the compose world");
    assert_eq!(
        ui.toasts.len(),
        before,
        "the view word never names a jump [1] does not advertise"
    );

    // A typing board filter owns the digits (the 726 find).
    let mut ui = bare_ui();
    ui.view = View::Workflows;
    ui.wf_filter.typing = true;
    ui.modal = Some(mk());
    let before = ui.toasts.len();
    handle_key(
        &mut ui,
        &Board::default(),
        key(KeyCode::Char('2'), KeyModifiers::NONE),
    )
    .expect("the digit rides the typing filter's world");
    assert_eq!(
        ui.toasts.len(),
        before,
        "the view word stays silent while the filter types"
    );
}

/// Tab's word on the real dispatcher: over the idle dialogs picker — a
/// surface where no handler owns Tab — the header's own "tab views" verb
/// speaks and the picker stands.
#[test]
fn tab_over_an_idle_picker_names_the_views_and_the_way_out() {
    let mut ui = bare_ui();
    ui.view = View::Hosts;
    ui.modal = Some(Modal::DialogPicker {
        agent: "local".into(),
        agent_id: "aid".into(),
        sessions: vec![],
        active: vec![],
        cursor: 0,
        query: crate::text_editor::TextEditor::new("", false),
        typing: false,
        win: 0,
    });
    let before = ui.toasts.len();
    handle_key(
        &mut ui,
        &Board::default(),
        key(KeyCode::Tab, KeyModifiers::NONE),
    )
    .expect("Tab over the idle picker speaks");

    assert!(
        matches!(ui.modal.as_ref(), Some(Modal::DialogPicker { .. })),
        "the picker stands — the swallow law"
    );
    let word = ui.toasts.last().expect("the toast").text.as_str();
    assert!(
        word.contains("the views wait — esc leaves the dialogs picker first"),
        "the word names the view family and the way out: {word}"
    );
    assert_eq!(ui.toasts.len(), before + 1, "one word per press");
}

/// The 1460 classifier: Tab's lives are owned where they exist. A form's
/// Tab MOVES THE FIELD (false), an idle src picker's Tab CYCLES THE HOST
/// (false) while a typing one eats (true); Confirm answers any key
/// (false); the editor-less surfaces ate (true).
#[test]
fn the_tab_classifier_reads_the_handlers_that_own_the_key() {
    let mk_picker = |typing: bool| Modal::DialogPicker {
        agent: "local".into(),
        agent_id: "aid".into(),
        sessions: vec![],
        active: vec![],
        cursor: 0,
        query: crate::text_editor::TextEditor::new("", false),
        typing,
        win: 0,
    };
    assert!(
        tab_silent(&mk_picker(false)),
        "no dialogs handler owns Tab — the swallow is real"
    );

    assert!(
        !tab_silent(&Modal::PaneForm {
            field: 0,
            agent: crate::text_editor::TextEditor::new("", true),
            name: crate::text_editor::TextEditor::new("", true),
            cwd: crate::text_editor::TextEditor::new("", true),
            cli_idx: 0,
            clis: vec![0],
            job: None,
        }),
        "the form's Tab moves the field"
    );

    let mk_src = |typing: bool| {
        Modal::SrcPicker(SrcPickerState {
            form: ArmFormData {
                field: 8,
                name: crate::text_editor::TextEditor::new("", true),
                dst: crate::text_editor::TextEditor::from("local"),
                prompt: crate::text_editor::TextEditor::new("", true),
                verify: crate::text_editor::TextEditor::new("", true),
                verify_on: crate::text_editor::TextEditor::new("", true),
                max_iter: crate::text_editor::TextEditor::new("", true),
                wake_in: crate::text_editor::TextEditor::new("", true),
                join_any: false,
                gate: false,
                src: crate::text_editor::TextEditor::new("", true),
            },
            agent: "local".into(),
            hosts: vec![],
            host_idx: 0,
            tasks: vec![],
            picked: vec![],
            cursor: 0,
            query: crate::text_editor::TextEditor::new("", false),
            typing,
            win: 0,
        })
    };
    assert!(
        !tab_silent(&mk_src(false)),
        "the idle src picker's Tab cycles the host"
    );
    assert!(
        tab_silent(&mk_src(true)),
        "the typing src picker ate the Tab"
    );

    let confirm = Modal::Confirm {
        question: "cancel workflow 'w1'?".into(),
        then_do: Box::new(Action::CancelWorkflow {
            id: "w1".into(),
            name: "w1".into(),
        }),
        restore: None,
    };
    assert!(
        !tab_silent(&confirm),
        "the question ANSWERS any other key — never silent"
    );

    assert!(
        tab_silent(&Modal::SearchHits {
            agent: "local".into(),
            hits: vec![],
            cursor: 0,
            win: 0,
        }),
        "the editor-less hits reader ate the Tab"
    );
    assert!(
        tab_silent(&Modal::ModelForm {
            agent: "local".into(),
            kind: drover_core::AgentKind::Opencode,
            value: crate::text_editor::TextEditor::new("", true),
            path: String::new(),
        }),
        "the single-field model form's editor passes Tab through — nothing owns it"
    );
}
