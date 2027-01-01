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
// The family moved to ui/verb_waits.rs (the 1467 file rule): the
// classifiers are its direct guests now — ui's re-export carries only
// the two names with non-test callers (modal_name, verb_waits_word).
use crate::ui::verb_waits::{
    authored_surface_word, ctrl_g_silent, ctrl_k_silent, ctrl_o_silent, qmark_silent, tab_silent,
    view_waits_word,
};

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
    assert_eq!(view_waits_word('1'), "view 1 waits");
    assert_eq!(view_waits_word('3'), "view 3 waits");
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

/// The 1461 M arm on the real dispatcher: `M` over the idle dialogs
/// picker names the inbox and the way out — and the picker stands (the
/// swallow law). No modal handler owns the letter, so the word is honest
/// wherever the global arm would act after esc.
#[test]
fn m_over_an_idle_picker_names_the_inbox_and_the_way_out() {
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
        key(KeyCode::Char('M'), KeyModifiers::NONE),
    )
    .expect("M over the idle picker speaks");

    assert!(
        matches!(ui.modal.as_ref(), Some(Modal::DialogPicker { .. })),
        "the picker stands — the swallow law"
    );
    let word = ui.toasts.last().expect("the toast").text.as_str();
    assert!(
        word.contains("the inbox waits — esc leaves the dialogs picker first"),
        "the word names the inbox verb and the way out: {word}"
    );
    assert_eq!(ui.toasts.len(), before + 1, "one word per press");
}

/// The 1461 chord, both faces: over a TYPING picker the vim-`g` arm is
/// gated off — the chord was eaten and now speaks; over an IDLE picker
/// the vim-`g` arm WALKS TO THE TOP (the arm matches by code, modifiers
/// blind) — an action, never silence, no word.
#[test]
fn the_navigator_chord_speaks_where_nothing_owns_it_and_stays_silent_where_vim_walks() {
    let mk = |typing: bool| Modal::DialogPicker {
        agent: "local".into(),
        agent_id: "aid".into(),
        sessions: vec![],
        active: vec![],
        cursor: 0,
        query: crate::text_editor::TextEditor::new("", false),
        typing,
        win: 0,
    };

    // Typing picker: eaten → the word.
    let mut ui = bare_ui();
    ui.view = View::Hosts;
    ui.modal = Some(mk(true));
    let before = ui.toasts.len();
    handle_key(
        &mut ui,
        &Board::default(),
        key(KeyCode::Char('g'), KeyModifiers::CONTROL),
    )
    .expect("ctrl+g over the typing picker speaks");
    assert!(
        matches!(
            ui.modal.as_ref(),
            Some(Modal::DialogPicker { typing: true, .. })
        ),
        "the typing mode stands — the swallow law"
    );
    let word = ui.toasts.last().expect("the toast").text.as_str();
    assert!(
        word.contains("the navigator waits — esc leaves the dialogs picker first"),
        "the word names the navigator verb and the way out: {word}"
    );
    assert_eq!(ui.toasts.len(), before + 1, "one word per press");

    // Idle picker: the vim arm ACTS (cursor to top) — no word.
    let mut ui = bare_ui();
    ui.view = View::Hosts;
    ui.modal = Some(Modal::DialogPicker {
        agent: "local".into(),
        agent_id: "aid".into(),
        sessions: vec![],
        active: vec![],
        cursor: 2,
        query: crate::text_editor::TextEditor::new("", false),
        typing: false,
        win: 0,
    });
    let before = ui.toasts.len();
    handle_key(
        &mut ui,
        &Board::default(),
        key(KeyCode::Char('g'), KeyModifiers::CONTROL),
    )
    .expect("ctrl+g rides the idle list's vim walk");
    let Some(Modal::DialogPicker { cursor, .. }) = ui.modal.as_ref() else {
        panic!("the picker is still open");
    };
    assert_eq!(*cursor, 0, "the vim walk acted: the cursor went to the top");
    assert_eq!(
        ui.toasts.len(),
        before,
        "an action needs no waits-word — the vim arm owns the chord"
    );
}

/// The 1461 classifier: the chord's owners are the modifier-blind vim
/// arms. Idle lists act (false), typing lists eat (true); the transcript's
/// closed line walks, an open line eats; the navigator toggles itself;
/// the always-on readers own it; Confirm answers; the forms, the palette
/// and the reading family (no `g` arm) ate — the word fires there.
#[test]
fn the_ctrl_g_classifier_reads_the_vim_arms_that_own_the_chord() {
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
        !ctrl_g_silent(&mk_picker(false)),
        "the idle list's vim-`g` walks to the top — an action, no word"
    );
    assert!(
        ctrl_g_silent(&mk_picker(true)),
        "the typing list ate the chord — the word fires"
    );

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
        ctrl_g_silent(&with_line),
        "the transcript's open filter line ate the chord"
    );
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
    assert!(
        !ctrl_g_silent(&closed),
        "the closed line's vim-`g` walks to the top — no word"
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
        !ctrl_g_silent(&confirm),
        "the question ANSWERS any other key — never silent"
    );
    assert!(
        !ctrl_g_silent(&Modal::Navigator {
            query: crate::text_editor::TextEditor::new("", true),
            cursor: 0,
        }),
        "the navigator toggles ITSELF closed on the chord"
    );
    assert!(
        !ctrl_g_silent(&Modal::EnvelopeDetail {
            env: drover_core::envelope::Envelope {
                id: "e1".into(),
                to_agent: "local".into(),
                topic: "t".into(),
                payload: "p".into(),
                from: "me".into(),
                state: "queued".into(),
                task_id: None,
                reply: None,
                created_at: 1,
                delivered_at: None,
                delivery_note: None,
            },
            scroll: 0,
            hx: 0,
            row: 0,
            query: crate::text_editor::TextEditor::default(),
        }),
        "the detail's vim-`g` walks to the top — no word"
    );
    assert!(
        ctrl_g_silent(&Modal::PaneForm {
            field: 0,
            agent: crate::text_editor::TextEditor::new("", true),
            name: crate::text_editor::TextEditor::new("", true),
            cwd: crate::text_editor::TextEditor::new("", true),
            cli_idx: 0,
            clis: vec![0],
            job: None,
        }),
        "the form's editor passes the chord through — nothing owns it"
    );
    assert!(
        ctrl_g_silent(&Modal::Journal {
            entries: vec![],
            query: crate::text_editor::TextEditor::default(),
            cursor: 0,
            can_stop: false,
            can_read: false,
            hx: 0,
        }),
        "the journal has no `g` arm — the chord was eaten, the word fires"
    );
    assert!(
        ctrl_g_silent(&Modal::Palette {
            items: vec![],
            query: crate::text_editor::TextEditor::new("", true),
            cursor: 0,
        }),
        "the palette's filter editor ate the chord"
    );
    assert!(
        ctrl_g_silent(&Modal::TranscriptView {
            agent: "local".into(),
            hits: vec![],
            cursor: 0,
            messages: vec![],
        }),
        "the read-only view ate the chord"
    );
}

/// The 1462 chord on the real dispatcher: ctrl+o over the idle dialogs
/// picker — a surface where nothing owns it — names the jump back and the
/// way out, and the picker stands (the swallow law).
#[test]
fn ctrl_o_over_an_idle_picker_names_the_jump_back_and_the_way_out() {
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
        key(KeyCode::Char('o'), KeyModifiers::CONTROL),
    )
    .expect("ctrl+o over the idle picker speaks");

    assert!(
        matches!(ui.modal.as_ref(), Some(Modal::DialogPicker { .. })),
        "the picker stands — the swallow law"
    );
    let word = ui.toasts.last().expect("the toast").text.as_str();
    assert!(
        word.contains("the jump back waits — esc leaves the dialogs picker first"),
        "the word names the jump-back verb and the way out: {word}"
    );
    assert_eq!(ui.toasts.len(), before + 1, "one word per press");
}

/// The bench `o` is modifier-blind: over the envelope detail the chord IS
/// the `o` door — it acts (aims the screen at the mail's host; with an
/// empty roster it refuses IN WORDS) and never says the waits-word. An
/// action speaks by acting.
#[test]
fn the_jump_back_word_never_fires_where_the_bench_o_owns_the_chord() {
    let mut ui = bare_ui();
    ui.view = View::Workflows;
    ui.modal = Some(Modal::EnvelopeDetail {
        env: drover_core::envelope::Envelope {
            id: "e1".into(),
            to_agent: "local".into(),
            topic: "t".into(),
            payload: "p".into(),
            from: "me".into(),
            state: "queued".into(),
            task_id: None,
            reply: None,
            created_at: 1,
            delivered_at: None,
            delivery_note: None,
        },
        scroll: 0,
        hx: 0,
        row: 0,
        query: crate::text_editor::TextEditor::default(),
    });
    let before = ui.toasts.len();
    handle_key(
        &mut ui,
        &Board::default(),
        key(KeyCode::Char('o'), KeyModifiers::CONTROL),
    )
    .expect("ctrl+o rides the detail's bench door");

    let word = ui.toasts.last().map(|t| t.text.as_str());
    let spoke_waits = word.is_some_and(|w| w.contains("the jump back waits"));
    let acted = ui.modal.is_none() || ui.view == View::Screen;
    assert!(
        !spoke_waits,
        "the bench door owns the chord — no waits-word: {word:?}"
    );
    assert!(
        acted || word.is_some(),
        "the door acted (the view moved / the modal closed) or refused in words"
    );
    let _ = before;
}

/// The 1462 classifier: the bench `o`'s owners. The detail and the hits
/// readers ACT (false), the idle inbox list acts while a typing one eats
/// (true); Confirm answers; every surface without an `o` arm ate — the
/// word fires there.
#[test]
fn the_ctrl_o_classifier_reads_the_bench_arms_that_own_the_chord() {
    let mk_inbox = |typing: bool| Modal::Inbox {
        mail: vec![],
        cursor: 0,
        query: crate::text_editor::TextEditor::default(),
        typing,
    };
    assert!(
        !ctrl_o_silent(&mk_inbox(false)),
        "the idle inbox's `o` jumps to the mail's screen — an action"
    );
    assert!(
        ctrl_o_silent(&mk_inbox(true)),
        "the typing inbox ate the chord"
    );
    assert!(
        !ctrl_o_silent(&Modal::EnvelopeDetail {
            env: drover_core::envelope::Envelope {
                id: "e1".into(),
                to_agent: "local".into(),
                topic: "t".into(),
                payload: "p".into(),
                from: "me".into(),
                state: "queued".into(),
                task_id: None,
                reply: None,
                created_at: 1,
                delivered_at: None,
                delivery_note: None,
            },
            scroll: 0,
            hx: 0,
            row: 0,
            query: crate::text_editor::TextEditor::default(),
        }),
        "the detail's bench door owns the chord"
    );
    assert!(
        !ctrl_o_silent(&Modal::SearchHits {
            agent: "local".into(),
            hits: vec![],
            cursor: 0,
            win: 0,
        }),
        "the hits' bench door owns the chord"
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
        !ctrl_o_silent(&confirm),
        "the question ANSWERS any other key — never silent"
    );

    assert!(
        ctrl_o_silent(&Modal::DialogPicker {
            agent: "local".into(),
            agent_id: "aid".into(),
            sessions: vec![],
            active: vec![],
            cursor: 0,
            query: crate::text_editor::TextEditor::new("", false),
            typing: false,
            win: 0,
        }),
        "no dialogs handler owns the chord — the word fires"
    );
    assert!(
        ctrl_o_silent(&Modal::Navigator {
            query: crate::text_editor::TextEditor::new("", true),
            cursor: 0,
        }),
        "the navigator's filter editor ate the chord"
    );
    assert!(
        ctrl_o_silent(&Modal::Journal {
            entries: vec![],
            query: crate::text_editor::TextEditor::default(),
            cursor: 0,
            can_stop: false,
            can_read: false,
            hx: 0,
        }),
        "the journal has no `o` arm — the chord was eaten"
    );
}

/// The answering surfaces (the 1463 debt fix): the settings and the diag
/// close on ANY key — their own contract — so the press is ANSWERED, and
/// a waits-word there lied twice (the surface closed on that very key and
/// the verb never acted). Tab/ctrl+g/ctrl+o over them: silence, and the
/// surface is gone.
#[test]
fn the_answering_surfaces_close_instead_of_waiting_and_never_speak() {
    // Tab over the settings: the surface closes, no word.
    let mut ui = bare_ui();
    ui.view = View::Hosts;
    ui.modal = Some(Modal::Settings);
    let before = ui.toasts.len();
    handle_key(
        &mut ui,
        &Board::default(),
        key(KeyCode::Tab, KeyModifiers::NONE),
    )
    .expect("Tab over the settings is answered by the close");
    assert!(
        ui.modal.is_none(),
        "the settings' own contract: any key closes"
    );
    assert_eq!(
        ui.toasts.len(),
        before,
        "an answered press needs no waits-word"
    );

    // ctrl+g over the settings: same answer.
    let mut ui = bare_ui();
    ui.view = View::Workflows;
    ui.modal = Some(Modal::Settings);
    let before = ui.toasts.len();
    handle_key(
        &mut ui,
        &Board::default(),
        key(KeyCode::Char('g'), KeyModifiers::CONTROL),
    )
    .expect("ctrl+g over the settings is answered by the close");
    assert!(ui.modal.is_none(), "the close answered the chord");
    assert_eq!(ui.toasts.len(), before, "no navigator word over an answer");

    // ctrl+o over the diag: same answer.
    let mut ui = bare_ui();
    ui.view = View::Hosts;
    ui.modal = Some(Modal::HostDiag {
        name: "local".into(),
        job: 0,
        res: None,
    });
    let before = ui.toasts.len();
    handle_key(
        &mut ui,
        &Board::default(),
        key(KeyCode::Char('o'), KeyModifiers::CONTROL),
    )
    .expect("ctrl+o over the diag is answered by the close");
    assert!(ui.modal.is_none(), "the close answered the chord");
    assert_eq!(ui.toasts.len(), before, "no jump-back word over an answer");
}

/// The info popup is field-owned for ctrl+g: a CLOSED line's vim-`g`
/// walks to the top (no word), an OPEN line's editor passes the chord
/// through and it is eaten (the word fires).
#[test]
fn the_info_popup_owns_ctrl_g_by_its_filter_line() {
    let mk = |filter: Option<crate::text_editor::TextEditor>| Modal::Info {
        title: " help ".into(),
        body: crate::help::HELP.into(),
        scroll: 0,
        filter,
        applied: String::new(),
    };

    // Closed line: the vim walk acts — no word.
    let mut ui = bare_ui();
    ui.view = View::Workflows;
    ui.modal = Some(mk(None));
    let before = ui.toasts.len();
    handle_key(
        &mut ui,
        &Board::default(),
        key(KeyCode::Char('g'), KeyModifiers::CONTROL),
    )
    .expect("ctrl+g rides the closed line's vim walk");
    assert!(
        matches!(ui.modal.as_ref(), Some(Modal::Info { .. })),
        "the help stays open"
    );
    assert_eq!(
        ui.toasts.len(),
        before,
        "the vim walk acted — no waits-word"
    );

    // Open line: the editor passed the chord through — eaten → the word.
    let mut ui = bare_ui();
    ui.view = View::Workflows;
    ui.modal = Some(mk(Some(crate::text_editor::TextEditor::new("", false))));
    let before = ui.toasts.len();
    handle_key(
        &mut ui,
        &Board::default(),
        key(KeyCode::Char('g'), KeyModifiers::CONTROL),
    )
    .expect("ctrl+g over the open line speaks");
    let word = ui.toasts.last().expect("the toast").text.as_str();
    assert!(
        word.contains("the navigator waits — esc leaves the reading surface first"),
        "the open line ate the chord — the word fires: {word}"
    );
    assert_eq!(ui.toasts.len(), before + 1, "one word per press");
}

/// The 1464 arm on the real dispatcher: `?` over the idle dialogs picker
/// — a surface where the letter falls into `_ => {}` meat — speaks F1's
/// word (the same verb: help) and the picker stands (the swallow law).
#[test]
fn qmark_over_an_idle_picker_names_the_help_and_the_way_out() {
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
        key(KeyCode::Char('?'), KeyModifiers::NONE),
    )
    .expect("? over the idle picker speaks");

    assert!(
        matches!(ui.modal.as_ref(), Some(Modal::DialogPicker { .. })),
        "the picker stands — the swallow law"
    );
    let word = ui.toasts.last().expect("the toast").text.as_str();
    assert!(
        word.contains("help waits — esc leaves the dialogs picker first"),
        "the question speaks F1's word — the verb, the surface, the way out: {word}"
    );
    assert_eq!(ui.toasts.len(), before + 1, "one word per press");
}

/// The 1464 classifier: the letter's owners. Open lines TYPE it (the
/// filters, the forms' editors, the journal's type-to-filter from the
/// first keystroke — the naive ctrl_k-shaped copy would lie there), the
/// answering faces ANSWER it (the info's idle tail closes — the naive
/// field-shaped copy would lie there too), and only the editor-less
/// readers and idle `/` lists ate.
#[test]
fn the_qmark_classifier_reads_the_faces_that_own_the_letter() {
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
        qmark_silent(&mk_picker(false)),
        "the idle picker list ate the letter"
    );
    assert!(
        !qmark_silent(&mk_picker(true)),
        "a typing filter edits — the `?` types into the line"
    );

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
        !qmark_silent(&with_line),
        "the transcript's open filter line edits"
    );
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
    assert!(qmark_silent(&closed), "the closed line ate the letter");

    assert!(
        !qmark_silent(&Modal::Journal {
            entries: vec![],
            query: crate::text_editor::TextEditor::default(),
            cursor: 0,
            can_stop: false,
            can_read: false,
            hx: 0,
        }),
        "the journal's type-to-filter owns letters from the first keystroke — \
         the `?` types even into idle browse, never silent"
    );

    let mk_info = |filter: Option<crate::text_editor::TextEditor>| Modal::Info {
        title: " help ".into(),
        body: crate::help::HELP.into(),
        scroll: 0,
        filter,
        applied: String::new(),
    };
    assert!(
        !qmark_silent(&mk_info(None)),
        "the idle help's tail CLOSES the popup — an answered press, not meat"
    );
    assert!(
        !qmark_silent(&mk_info(Some(crate::text_editor::TextEditor::new(
            "", false
        )))),
        "the help's open line edits"
    );

    assert!(
        !qmark_silent(&Modal::PaneForm {
            field: 0,
            agent: crate::text_editor::TextEditor::new("", true),
            name: crate::text_editor::TextEditor::new("", true),
            cwd: crate::text_editor::TextEditor::new("", true),
            cli_idx: 0,
            clis: vec![0],
            job: None,
        }),
        "the form's editor types the letter"
    );
    assert!(
        qmark_silent(&Modal::SearchHits {
            agent: "local".into(),
            hits: vec![],
            cursor: 0,
            win: 0,
        }),
        "the editor-less hits reader ate the letter"
    );
    assert!(
        qmark_silent(&Modal::EnvelopeDetail {
            env: drover_core::envelope::Envelope {
                id: "e1".into(),
                to_agent: "local".into(),
                topic: "t".into(),
                payload: "p".into(),
                from: "me".into(),
                state: "queued".into(),
                task_id: None,
                reply: None,
                created_at: 1,
                delivered_at: None,
                delivery_note: None,
            },
            scroll: 0,
            hx: 0,
            row: 0,
            query: crate::text_editor::TextEditor::default(),
        }),
        "the detail is editor-less — the letter fell into its `_ => {{}}`"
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
        !qmark_silent(&confirm),
        "the question ANSWERS any other key — never silent"
    );
    assert!(
        !qmark_silent(&Modal::Settings),
        "the settings ANSWER by closing — never silent"
    );
    assert!(
        !qmark_silent(&Modal::HostDiag {
            name: "local".into(),
            job: 0,
            res: None,
        }),
        "the diag ANSWERS by closing — never silent"
    );
}

/// The question word never lies: a typing picker's editor ATE the letter
/// (the query gains `?`, no word), on [1] screen the letter belongs to
/// the compose line, a typing board filter owns it, and the ANSWERING
/// faces — the idle help popup closing, the journal's filter receiving
/// the letter — must never hear a waits-word over their own answer (the
/// 1463 law's red guard: a naive `Info => true` would lie twice).
#[test]
fn the_qmark_word_never_fires_where_the_letter_types_or_answers() {
    let mk_picker = || Modal::DialogPicker {
        agent: "local".into(),
        agent_id: "aid".into(),
        sessions: vec![],
        active: vec![],
        cursor: 0,
        query: crate::text_editor::TextEditor::new("", false),
        typing: true,
        win: 0,
    };

    // Typing picker: the editor ate the letter — the query gains `?`.
    let mut ui = bare_ui();
    ui.view = View::Hosts;
    ui.modal = Some(mk_picker());
    let before = ui.toasts.len();
    handle_key(
        &mut ui,
        &Board::default(),
        key(KeyCode::Char('?'), KeyModifiers::NONE),
    )
    .expect("? rides the typing filter");
    assert_eq!(
        ui.toasts.len(),
        before,
        "the editor ate the letter — no word"
    );
    let Some(Modal::DialogPicker { query, .. }) = ui.modal.as_ref() else {
        panic!("the picker stays open");
    };
    assert_eq!(query.as_str(), "?", "the letter typed into the filter");

    // [1] screen: the letter would land in the compose line.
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
        key(KeyCode::Char('?'), KeyModifiers::NONE),
    )
    .expect("? on [1] stays the compose world");
    assert_eq!(
        ui.toasts.len(),
        before,
        "the help word never names a verb [1] does not advertise"
    );

    // A typing board filter owns the letter (the gate's own half).
    let mut ui = bare_ui();
    ui.view = View::Workflows;
    ui.wf_filter.typing = true;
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
        key(KeyCode::Char('?'), KeyModifiers::NONE),
    )
    .expect("? rides the typing filter's world");
    assert_eq!(ui.toasts.len(), before, "no word while the filter types");

    // The idle help popup: the `?` ANSWERS by closing — no word (a word
    // here would lie twice: the popup is gone on that very press).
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
        key(KeyCode::Char('?'), KeyModifiers::NONE),
    )
    .expect("? over the idle help is answered by the close");
    assert!(
        ui.modal.is_none(),
        "the help's own contract: a foreign idle key closes it"
    );
    assert_eq!(ui.toasts.len(), before, "an answered press needs no word");

    // The journal: the letter lands in the query (type-to-filter from
    // the first keystroke) — an action, no word.
    let mut ui = bare_ui();
    ui.view = View::Workflows;
    ui.modal = Some(Modal::Journal {
        entries: vec![],
        query: crate::text_editor::TextEditor::default(),
        cursor: 0,
        can_stop: false,
        can_read: false,
        hx: 0,
    });
    let before = ui.toasts.len();
    handle_key(
        &mut ui,
        &Board::default(),
        key(KeyCode::Char('?'), KeyModifiers::NONE),
    )
    .expect("? rides the journal's filter");
    let Some(Modal::Journal { query, .. }) = ui.modal.as_ref() else {
        panic!("the journal stays open");
    };
    assert_eq!(query.as_str(), "?", "the letter typed into the journal");
    assert_eq!(ui.toasts.len(), before, "an action needs no waits-word");
}
