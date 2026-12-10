//! Wave 868: the window a modal shows must follow what the POPUP
//! actually fits — `centered_abs`/`picker_popup` clamp on a short
//! terminal, and a window (or a page, or an End-clamp) computed from
//! a constant left the tail painted off-view: unreachable forever at
//! exactly the geometry with the least space.

use super::*;
use crossterm::event::{KeyCode, KeyModifiers};

fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
    let mut k = KeyEvent::new(code, mods);
    k.kind = KeyEventKind::Press;
    k
}

/// Draws ONLY the open modal (the pin's subject): the renderer
/// publishes the popup's inner height as a side effect — the fact the
/// keys must follow.
fn draw(ui: &mut Ui, w: u16, h: u16) -> String {
    let backend = ratatui::backend::TestBackend::new(w, h);
    let mut term = ratatui::Terminal::new(backend).unwrap();
    let mut modal = ui.modal.take().expect("the pin drives an open modal");
    term.draw(|f| {
        crate::ui::render_modal::render_modal(
            f,
            ratatui::layout::Rect::new(0, 0, w, h),
            ui,
            &mut modal,
        )
    })
    .unwrap();
    ui.modal = Some(modal);
    let buf = term.backend().buffer();
    (0..h)
        .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

/// THE help pin: on a short terminal the popup shrinks below the
/// INFO_VISIBLE const — G must still reach the help's LAST line (the
/// old const math stopped six rows short of the true end: the tail
/// of the keys table was painted off-view forever).
#[test]
fn the_help_tail_is_in_frame_at_g_on_a_short_terminal() {
    let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
    let b = ui.board.blocking_read().clone();
    handle_key(&mut ui, &b, key(KeyCode::F(1), KeyModifiers::NONE)).unwrap();
    assert!(matches!(ui.modal, Some(Modal::Info { .. })));
    draw(&mut ui, 60, 16); // the renderer publishes the popup's inner height
    assert_eq!(
        ui.modal_h, 12,
        "60×16 leaves a 12-row window, not the 18-row const"
    );
    handle_key(&mut ui, &b, key(KeyCode::Char('G'), KeyModifiers::NONE)).unwrap();
    let s = draw(&mut ui, 60, 16);
    // The popup is 58 wide (inner 56): the tail line CROPS there — its
    // head must be in frame, never wrapped away by a balloon.
    let tail = crate::help::HELP.lines().last().unwrap().to_string();
    let head: String = tail.chars().take(40).collect();
    assert!(
        s.contains(&head),
        "G lands the help's LAST line IN FRAME at 60×16 (tail: {tail:?})"
    );
}

/// THE src-picker pin: End + the keys line — a short terminal's
/// clamped popup hid the window tail AND the `esc cancel` line the
/// footer promises; the cursor walked rows nobody painted.
#[test]
fn the_src_picker_end_and_its_keys_line_stay_in_frame_on_a_short_terminal() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let form = crate::ui::ArmFormData {
        field: 8,
        name: crate::text_editor::TextEditor::new("", true),
        dst: crate::text_editor::TextEditor::new("local", true),
        prompt: crate::text_editor::TextEditor::new("", true),
        verify: crate::text_editor::TextEditor::new("", true),
        verify_on: crate::text_editor::TextEditor::new("", true),
        max_iter: crate::text_editor::TextEditor::new("", true),
        wake_in: crate::text_editor::TextEditor::new("", true),
        join_any: false,
        gate: false,
        src: crate::text_editor::TextEditor::new("", true),
    };
    let tasks: Vec<drover_core::remote_agents_shared::AutonomousTask> = (0..40)
        .map(|i| drover_core::remote_agents_shared::AutonomousTask {
            id: format!("t{i}"),
            initiator: None,
            prompt: format!("task number {i} of forty"),
            status: drover_core::remote_agents_shared::TaskStatus::Done,
            result: None,
            error: None,
            created_at: 1,
            started_at: None,
            finished_at: None,
            exit_code: None,
        })
        .collect();
    ui.modal = Some(Modal::SrcPicker(crate::ui::SrcPickerState {
        form,
        agent: "local".into(),
        hosts: vec!["local".into()],
        host_idx: 0,
        tasks,
        picked: vec![],
        cursor: 0,
        query: crate::text_editor::TextEditor::new("", true),
        win: 0,
        typing: false,
    }));
    draw(&mut ui, 60, 16);
    handle_key(
        &mut ui,
        &Board::default(),
        key(KeyCode::End, KeyModifiers::NONE),
    )
    .unwrap();
    let s = draw(&mut ui, 60, 16);
    assert!(
        s.contains("task number 39"),
        "End lands the LAST task IN FRAME at 60×16: {s}"
    );
    assert!(
        s.contains("esc cancel"),
        "the keys line stays above the fold: {s}"
    );
}

/// THE wave-874 render pin (BACKLOG #42): the confirm's height rides
/// the PAINT's wrap math — the journal's stop question with a wide
/// dialog title wraps into FOUR display rows at 60×16 and the y-hint
/// stays above the popup's own bottom border. The div-ceil estimate
/// sized the popup one row short and the hint clipped — the
/// invisible-y class on a decision surface.
#[test]
fn the_confirm_hint_survives_a_wide_word_question_at_60x16() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let name = "测试工作流名字很长".repeat(6); // 54 glyphs = 108 columns
    ui.modal = Some(Modal::Confirm {
        question: format!("stop the resumed \"{name}\" task abcd1234 on kkk?"),
        then_do: Box::new(Action::StopResumeTask {
            task: "task-aaaa874-rest-of-it".into(),
            host: "local".into(),
        }),
        restore: None,
    });
    let s = draw(&mut ui, 60, 16);
    assert!(
        s.contains("y yes · any other key no"),
        "the confirm's hint stays in frame over a wide-word question: {s}"
    );
    assert!(
        s.contains("stop the resumed"),
        "the question head is in frame: {s}"
    );
}

/// THE wave-873 render pin: wide-glyph labels used to paint 80-column
/// rows the window counted as one display row — at 60×16 each such row
/// wrapped to 2 and the fold ate the keys line (rows nobody counted).
/// The column cap keeps every task row ONE display row: End lands the
/// last task IN FRAME and `esc cancel` survives.
#[test]
fn cjk_task_labels_keep_the_window_honest_on_a_short_terminal() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let form = crate::ui::ArmFormData {
        field: 8,
        name: crate::text_editor::TextEditor::new("", true),
        dst: crate::text_editor::TextEditor::new("local", true),
        prompt: crate::text_editor::TextEditor::new("", true),
        verify: crate::text_editor::TextEditor::new("", true),
        verify_on: crate::text_editor::TextEditor::new("", true),
        max_iter: crate::text_editor::TextEditor::new("", true),
        wake_in: crate::text_editor::TextEditor::new("", true),
        join_any: false,
        gate: false,
        src: crate::text_editor::TextEditor::new("", true),
    };
    let tasks: Vec<drover_core::remote_agents_shared::AutonomousTask> = (0..40)
        .map(|i| drover_core::remote_agents_shared::AutonomousTask {
            id: format!("t{i}"),
            initiator: None,
            prompt: format!("测试任务{i} {}", "长".repeat(30)),
            status: drover_core::remote_agents_shared::TaskStatus::Done,
            result: None,
            error: None,
            created_at: 1,
            started_at: None,
            finished_at: None,
            exit_code: None,
        })
        .collect();
    ui.modal = Some(Modal::SrcPicker(crate::ui::SrcPickerState {
        form,
        agent: "local".into(),
        hosts: vec!["local".into()],
        host_idx: 0,
        tasks,
        picked: vec![],
        cursor: 0,
        query: crate::text_editor::TextEditor::new("", true),
        win: 0,
        typing: false,
    }));
    draw(&mut ui, 60, 16);
    handle_key(
        &mut ui,
        &Board::default(),
        key(KeyCode::End, KeyModifiers::NONE),
    )
    .unwrap();
    let s = draw(&mut ui, 60, 16);
    // TestBackend gives a wide glyph two buffer cells — the capture
    // interleaves spaces; strip them before matching the label head.
    let plain = s.replace(' ', "");
    // The label head AND its clipped body on the SAME display row —
    // a wrapped (multi-row) label puts the 长-run rows below the head
    // or clips them outright; neither reads as one honest row.
    assert!(
        plain.contains("测试任务39长"),
        "the last task's label rides ONE display row (head + column-capped tail): {s}"
    );
    // The keys line's own words — the header speaks `esc cancel` too,
    // but only the keys line says `merge into src`.
    assert!(
        s.contains("merge into src"),
        "the keys line stays in frame over CJK labels: {s}"
    );
}

/// The page rides the visible window: at 60×16 the popup fits 7 task
/// rows, so one PgDn steps 7 — not the 18-row const (the old math
/// walked the cursor 11 rows past what anyone could see).
#[test]
fn paging_follows_the_visible_window_on_a_short_terminal() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let form = crate::ui::ArmFormData {
        field: 8,
        name: crate::text_editor::TextEditor::new("", true),
        dst: crate::text_editor::TextEditor::new("local", true),
        prompt: crate::text_editor::TextEditor::new("", true),
        verify: crate::text_editor::TextEditor::new("", true),
        verify_on: crate::text_editor::TextEditor::new("", true),
        max_iter: crate::text_editor::TextEditor::new("", true),
        wake_in: crate::text_editor::TextEditor::new("", true),
        join_any: false,
        gate: false,
        src: crate::text_editor::TextEditor::new("", true),
    };
    let tasks: Vec<drover_core::remote_agents_shared::AutonomousTask> = (0..40)
        .map(|i| drover_core::remote_agents_shared::AutonomousTask {
            id: format!("t{i}"),
            initiator: None,
            prompt: format!("task {i}"),
            status: drover_core::remote_agents_shared::TaskStatus::Done,
            result: None,
            error: None,
            created_at: 1,
            started_at: None,
            finished_at: None,
            exit_code: None,
        })
        .collect();
    ui.modal = Some(Modal::SrcPicker(crate::ui::SrcPickerState {
        form,
        agent: "local".into(),
        hosts: vec!["local".into()],
        host_idx: 0,
        tasks,
        picked: vec![],
        cursor: 0,
        win: 0,
        query: crate::text_editor::TextEditor::new("", true),
        typing: false,
    }));
    draw(&mut ui, 60, 16);
    handle_key(
        &mut ui,
        &Board::default(),
        key(KeyCode::PageDown, KeyModifiers::NONE),
    )
    .unwrap();
    match ui.modal {
        Some(Modal::SrcPicker(ref pp)) => {
            // 60×16: the wrapped chrome eats most of the popup — the
            // conservative budget paints 3 task rows, and one PgDn
            // steps exactly what was visible.
            assert_eq!(pp.cursor, 3, "one page = what the popup paints");
        }
        other => panic!("the picker stays, got {other:?}"),
    }
}

/// The standard geometry keeps the const window: the budget only
/// shrinks when the terminal genuinely cannot fit the full window.
#[test]
fn a_standard_terminal_keeps_the_full_window() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let form = crate::ui::ArmFormData {
        field: 8,
        name: crate::text_editor::TextEditor::new("", true),
        dst: crate::text_editor::TextEditor::new("local", true),
        prompt: crate::text_editor::TextEditor::new("", true),
        verify: crate::text_editor::TextEditor::new("", true),
        verify_on: crate::text_editor::TextEditor::new("", true),
        max_iter: crate::text_editor::TextEditor::new("", true),
        wake_in: crate::text_editor::TextEditor::new("", true),
        join_any: false,
        gate: false,
        src: crate::text_editor::TextEditor::new("", true),
    };
    let tasks: Vec<drover_core::remote_agents_shared::AutonomousTask> = (0..40)
        .map(|i| drover_core::remote_agents_shared::AutonomousTask {
            id: format!("t{i}"),
            initiator: None,
            prompt: format!("task {i}"),
            status: drover_core::remote_agents_shared::TaskStatus::Done,
            result: None,
            error: None,
            created_at: 1,
            started_at: None,
            finished_at: None,
            exit_code: None,
        })
        .collect();
    ui.modal = Some(Modal::SrcPicker(crate::ui::SrcPickerState {
        form,
        agent: "local".into(),
        hosts: vec!["local".into()],
        host_idx: 0,
        tasks,
        picked: vec![],
        win: 0,
        cursor: 0,
        query: crate::text_editor::TextEditor::new("", true),
        typing: false,
    }));
    draw(&mut ui, 150, 44);
    match ui.modal {
        Some(Modal::SrcPicker(ref pp)) => {
            assert_eq!(
                pp.win,
                crate::src_picker::TASKS_VISIBLE as u16,
                "the standard terminal paints the const window"
            );
        }
        other => panic!("the picker stays, got {other:?}"),
    }
}

/// THE model-picker pin (wave 869, BACKLOG #40): on a short terminal
/// the clamped popup hid the window tail AND the hint line the footer
/// promised — the const-12 window kept painting rows nobody saw while
/// the cursor walked them. Now the painted budget is 2 rows at 60×16
/// and the honest `… 40 of 40` tail is IN FRAME at the far end.
#[test]
fn the_model_picker_tail_stays_in_frame_on_a_short_terminal() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let models: Vec<String> = (0..40).map(|i| format!("opencode/model-{i:02}")).collect();
    let mut p = crate::model_picker::ModelPickerState {
        path: String::new(),
        agent: "local".into(),
        kind: drover_core::models::AgentKind::Opencode,
        models: models.clone(),
        current: None,
        cursor: 0,
        job: None,
        query: crate::text_editor::TextEditor::new("", false),
        typing: false,
        win: 0,
    };
    p.cursor = 39; // the far end: the const window painted past the fold
    ui.modal = Some(Modal::ModelPicker(p));
    draw(&mut ui, 60, 16); // the renderer publishes the painted budget
    match &ui.modal {
        Some(Modal::ModelPicker(pp)) => {
            let want = crate::model_picker::rows_budget(16, 60) as u16;
            assert_eq!(
                pp.win, want,
                "the paint publishes the SHORT terminal's budget, not the const"
            );
            assert!(pp.win < 12, "60×16 shrinks below the const: {}", pp.win);
        }
        other => panic!("the picker stays, got {other:?}"),
    }
    let s = draw(&mut ui, 60, 16);
    assert!(
        s.contains("opencode/model-39"),
        "the LAST model is IN FRAME at 60×16: {s}"
    );
    assert!(
        s.contains("40 of 40"),
        "the honest tail is IN FRAME, not clipped by the const window: {s}"
    );
    assert!(
        s.contains("a letter jumps"),
        "the hint line stays above the fold: {s}"
    );
}

/// THE host-picker pin (wave 869, BACKLOG #40): the same const class
/// on the dst picker — at 60×16 the wrapped header ate the popup and
/// the const-14 window's tail rode below the fold.
#[test]
fn the_host_picker_tail_stays_in_frame_on_a_short_terminal() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let hosts: Vec<String> = (0..40).map(|i| format!("host-{i:02}")).collect();
    let p = crate::ui::HostPickerState {
        target: crate::ui::PickerTarget::Arm(crate::ui::ArmFormData {
            field: 1,
            name: crate::text_editor::TextEditor::new("", true),
            dst: crate::text_editor::TextEditor::new("", true),
            prompt: crate::text_editor::TextEditor::new("", true),
            verify: crate::text_editor::TextEditor::new("", true),
            verify_on: crate::text_editor::TextEditor::new("", true),
            max_iter: crate::text_editor::TextEditor::new("", true),
            wake_in: crate::text_editor::TextEditor::new("", true),
            join_any: false,
            gate: false,
            src: crate::text_editor::TextEditor::new("", true),
        }),
        hosts: hosts.clone(),
        cursor: 39, // the far end
        query: crate::text_editor::TextEditor::new("", true),
        typing: false,
        win: 0,
    };
    ui.modal = Some(Modal::HostPicker(p));
    draw(&mut ui, 60, 16);
    match &ui.modal {
        Some(Modal::HostPicker(pp)) => {
            let want = crate::host_picker::rows_budget(16, 60) as u16;
            assert_eq!(
                pp.win, want,
                "the paint publishes the SHORT terminal's budget, not the const"
            );
            assert!(pp.win < 14, "60×16 shrinks below the const: {}", pp.win);
        }
        other => panic!("the picker stays, got {other:?}"),
    }
    let s = draw(&mut ui, 60, 16);
    assert!(
        s.contains("host-39"),
        "the LAST host is IN FRAME at 60×16 (the const window painted past it): {s}"
    );
    assert!(
        s.contains("esc cancel"),
        "the header's words stay above the fold: {s}"
    );
    // Mid-list, the window's coverage is honest: 6 painted rows and a
    // tail naming exactly where the window stops.
    if let Some(Modal::HostPicker(mut pp)) = ui.modal.take() {
        pp.cursor = 0;
        ui.modal = Some(Modal::HostPicker(pp));
    }
    let s = draw(&mut ui, 60, 16);
    assert!(
        s.contains("6 of 40"),
        "the partial window names its coverage: {s}"
    );
    assert!(
        s.contains("host-05"),
        "the head window paints exactly the budget: {s}"
    );
    assert!(
        !s.contains("host-06"),
        "nothing beyond the painted budget: {s}"
    );
}

/// The standard geometry keeps the const window for both new pickers:
/// the budget only shrinks when the terminal genuinely cannot fit.
#[test]
fn standard_terminals_keep_the_model_and_host_consts() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let models: Vec<String> = (0..40).map(|i| format!("opencode/model-{i:02}")).collect();
    ui.modal = Some(Modal::ModelPicker(crate::model_picker::ModelPickerState {
        path: String::new(),
        agent: "local".into(),
        kind: drover_core::models::AgentKind::Opencode,
        models: models.clone(),
        current: None,
        cursor: 0,
        job: None,
        query: crate::text_editor::TextEditor::new("", false),
        typing: false,
        win: 0,
    }));
    draw(&mut ui, 150, 44);
    match &ui.modal {
        Some(Modal::ModelPicker(pp)) => {
            assert_eq!(
                pp.win,
                crate::model_picker::MODELS_VISIBLE as u16,
                "the standard terminal paints the const window"
            );
        }
        other => panic!("the picker stays, got {other:?}"),
    }
    let hosts: Vec<String> = (0..40).map(|i| format!("host-{i:02}")).collect();
    ui.modal = Some(Modal::HostPicker(crate::ui::HostPickerState {
        target: crate::ui::PickerTarget::Arm(crate::ui::ArmFormData {
            field: 1,
            name: crate::text_editor::TextEditor::new("", true),
            dst: crate::text_editor::TextEditor::new("", true),
            prompt: crate::text_editor::TextEditor::new("", true),
            verify: crate::text_editor::TextEditor::new("", true),
            verify_on: crate::text_editor::TextEditor::new("", true),
            max_iter: crate::text_editor::TextEditor::new("", true),
            wake_in: crate::text_editor::TextEditor::new("", true),
            join_any: false,
            gate: false,
            src: crate::text_editor::TextEditor::new("", true),
        }),
        hosts,
        cursor: 0,
        query: crate::text_editor::TextEditor::new("", true),
        typing: false,
        win: 0,
    }));
    draw(&mut ui, 150, 44);
    match &ui.modal {
        Some(Modal::HostPicker(pp)) => {
            assert_eq!(
                pp.win,
                crate::host_picker::HOSTS_VISIBLE as u16,
                "the standard terminal paints the const window"
            );
        }
        other => panic!("the picker stays, got {other:?}"),
    }
}

/// THE dialogs-picker pin (wave 870): the same const class on the
/// biggest list in the product — a 200-dialog host at 60×16 must keep
/// the far end and the `esc cancel` words IN FRAME, and the page must
/// ride the painted budget.
#[test]
fn the_dialogs_tail_and_its_words_stay_in_frame_on_a_short_terminal() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let sessions: Vec<drover_core::remote_agents_shared::SessionMeta> = (0..40)
        .map(|i| drover_core::remote_agents_shared::SessionMeta {
            provider: "opencode".into(),
            id: format!("s{i}"),
            title: format!("dialog {i:02}"),
            updated: 0,
            cwd: None,
            resumable: true,
        })
        .collect();
    let p = Modal::DialogPicker {
        agent: "local".into(),
        agent_id: "aid".into(),
        sessions,
        active: Vec::new(),
        cursor: 39, // the far end
        query: crate::text_editor::TextEditor::new("", false),
        typing: false,
        win: 0,
    };
    ui.modal = Some(p);
    draw(&mut ui, 60, 16); // the renderer publishes the painted budget
    match &ui.modal {
        Some(Modal::DialogPicker { win, .. }) => {
            let want = crate::dialogs::rows_budget(16, 60, "kkk") as u16;
            assert_eq!(*win, want, "the paint publishes the SHORT budget");
            assert!(*win < 14, "60×16 shrinks below the const: {win}");
        }
        other => panic!("the picker stays, got {other:?}"),
    }
    let b = ui.board.blocking_read().clone();
    handle_key(&mut ui, &b, key(KeyCode::Char('G'), KeyModifiers::NONE)).unwrap();
    let s = draw(&mut ui, 60, 16);
    assert!(
        s.contains("dialog 39"),
        "G lands the LAST dialog IN FRAME at 60×16: {s}"
    );
    assert!(
        s.contains("esc cancel"),
        "the header's words stay above the fold: {s}"
    );
    // Mid-list, the window's coverage is honest and IN FRAME: the
    // budget paints 6 rows and the tail names exactly where it stops.
    if let Some(Modal::DialogPicker { cursor, .. }) = ui.modal.as_mut() {
        *cursor = 0;
    }
    let s = draw(&mut ui, 60, 16);
    assert!(
        s.contains("6 of 40"),
        "the partial window names its coverage: {s}"
    );
    assert!(
        !s.contains("dialog 06"),
        "nothing beyond the painted budget: {s}"
    );
}

/// THE hits pin (wave 870): the percent-bucket popup at 60×16 is 6
/// inner rows and the wrapped header eats 3 — the const-12 window
/// painted past the fold forever. The fact window keeps the last hit
/// and the honest tail in frame.
#[test]
fn the_hits_tail_stays_in_frame_on_a_short_terminal() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let hits: Vec<drover_core::remote_agents_shared::SessionSearchHit> = (0..40)
        .map(|i| drover_core::remote_agents_shared::SessionSearchHit {
            provider: "opencode".into(),
            session_id: format!("s{i}"),
            title: format!("a very long dialog title about testing {i:02}"),
            role: "user".into(),
            snippet: format!("the snippet text rides near the shorten cap {i:02}"),
            ts: None,
            seq: 0,
            score: 1.0,
            match_count: 1,
            cwd: None,
        })
        .collect();
    ui.modal = Some(Modal::SearchHits {
        agent: "local".into(),
        hits: hits.clone(),
        cursor: 39, // the far end
        win: 0,
    });
    draw(&mut ui, 60, 16);
    match &ui.modal {
        Some(Modal::SearchHits { win, .. }) => {
            assert_eq!(
                *win, 4,
                "the fact budget at 60×16 (each hit row wraps ×2 at inner 58)"
            );
        }
        other => panic!("the picker stays, got {other:?}"),
    }
    let s = draw(&mut ui, 60, 16);
    assert!(
        s.contains("cap 39"),
        "the LAST hit is IN FRAME at 60×16: {s}"
    );
    assert!(s.contains("40 of 40"), "the honest tail is IN FRAME: {s}");
    assert!(
        s.contains("esc close"),
        "the header's words stay above the fold: {s}"
    );
}

/// THE fleet-hits pin (wave 870): the failed hosts' notes ride below
/// the list — the window reserves their rows so the note AND the tail
/// stay in frame on a short terminal.
#[test]
fn the_fleet_hits_tail_and_notes_stay_in_frame_on_a_short_terminal() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let mk = |i: usize| crate::fleet_search::FleetRow {
        agent: "ra0".into(),
        hit: drover_core::remote_agents_shared::SessionSearchHit {
            provider: "opencode".into(),
            session_id: format!("s{i}"),
            title: format!("a very long dialog title about testing {i:02}"),
            role: "user".into(),
            snippet: format!("s{i:02} the quick fleet text"),
            ts: None,
            seq: 0,
            score: 1.0,
            match_count: 1,
            cwd: None,
        },
    };
    let rows: Vec<crate::fleet_search::FleetRow> = (0..40).map(mk).collect();
    ui.modal = Some(Modal::FleetHits {
        rows: rows.clone(),
        cursor: 39, // the far end
        notes: vec!["ra1: the host is slow".into()],
        win: 0,
    });
    draw(&mut ui, 60, 16);
    match &ui.modal {
        Some(Modal::FleetHits { win, .. }) => {
            assert_eq!(
                *win, 4,
                "the fact budget reserves the note's wrapped row at 60×16"
            );
        }
        other => panic!("the picker stays, got {other:?}"),
    }
    let s = draw(&mut ui, 60, 16);
    assert!(
        s.contains("s39"),
        "the LAST fleet hit is IN FRAME at 60×16: {s}"
    );
    assert!(s.contains("40 of 40"), "the honest tail is IN FRAME: {s}");
    assert!(
        s.contains("⚠ ra1"),
        "the failed host's note survives the fold: {s}"
    );
}

/// The standard geometry keeps the const windows for the whole
/// family: the budget only shrinks when the terminal genuinely
/// cannot fit.
#[test]
fn standard_terminals_keep_the_dialogs_and_hits_consts() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let sessions: Vec<drover_core::remote_agents_shared::SessionMeta> = (0..40)
        .map(|i| drover_core::remote_agents_shared::SessionMeta {
            provider: "opencode".into(),
            id: format!("s{i}"),
            title: format!("dialog {i:02}"),
            updated: 0,
            cwd: None,
            resumable: true,
        })
        .collect();
    ui.modal = Some(Modal::DialogPicker {
        agent: "local".into(),
        agent_id: "aid".into(),
        sessions,
        active: Vec::new(),
        cursor: 0,
        query: crate::text_editor::TextEditor::new("", false),
        typing: false,
        win: 0,
    });
    draw(&mut ui, 150, 44);
    match &ui.modal {
        Some(Modal::DialogPicker { win, .. }) => {
            assert_eq!(
                *win,
                crate::dialogs::DIALOGS_VISIBLE as u16,
                "the standard terminal paints the const window"
            );
        }
        other => panic!("the picker stays, got {other:?}"),
    }
    let hits: Vec<drover_core::remote_agents_shared::SessionSearchHit> = (0..40)
        .map(|i| drover_core::remote_agents_shared::SessionSearchHit {
            provider: "opencode".into(),
            session_id: format!("s{i}"),
            title: format!("a very long dialog title about testing {i:02}"),
            role: "user".into(),
            snippet: format!("the snippet text rides near the shorten cap {i:02}"),
            ts: None,
            seq: 0,
            score: 1.0,
            match_count: 1,
            cwd: None,
        })
        .collect();
    ui.modal = Some(Modal::SearchHits {
        agent: "local".into(),
        hits: hits.clone(),
        cursor: 0,
        win: 0,
    });
    draw(&mut ui, 150, 44);
    match &ui.modal {
        Some(Modal::SearchHits { win, .. }) => {
            assert_eq!(
                *win,
                crate::transcript::HITS_VISIBLE as u16,
                "the standard terminal paints the const window"
            );
        }
        other => panic!("the picker stays, got {other:?}"),
    }
    let rows: Vec<crate::fleet_search::FleetRow> = hits
        .into_iter()
        .map(|hit| crate::fleet_search::FleetRow {
            agent: "ra0".into(),
            hit,
        })
        .collect();
    ui.modal = Some(Modal::FleetHits {
        rows,
        cursor: 0,
        notes: Vec::new(),
        win: 0,
    });
    draw(&mut ui, 150, 44);
    match &ui.modal {
        Some(Modal::FleetHits { win, .. }) => {
            assert_eq!(
                *win,
                crate::fleet_search::FLEET_HITS_VISIBLE as u16,
                "the standard terminal paints the const window"
            );
        }
        other => panic!("the picker stays, got {other:?}"),
    }
}
