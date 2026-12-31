//! P3 #10/37: the arm form's src row → live tasks on any command-capable
//! host (starts on dst, Tab cycles). `p` opens
//! the picker (`task_list` over the wire), ⏎ toggles, `g` merges into the
//! form, Esc returns unchanged. The form is CARRIED — a closed picker can
//! never eat keys (the invisible-modal bug class).

use super::*;

fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
    let mut k = KeyEvent::new(code, mods);
    k.kind = KeyEventKind::Press;
    k
}

fn arm_form(dst: &str) -> Modal {
    // The spine (name/prompt) is prefilled: these tests concern the
    // picker/verify/wake behaviors, and the form now refuses an empty
    // contract (the wave-143 spine guard) before any of that runs.
    Modal::ArmForm(ArmFormData {
        join_any: false,
        field: 8,
        name: TextEditor::new("wf-spine", true),
        dst: TextEditor::from(dst),
        prompt: TextEditor::new("p", true),
        verify: TextEditor::new("", true),
        verify_on: TextEditor::new("", true),
        max_iter: TextEditor::new("", true),
        wake_in: TextEditor::new("", true),
        gate: false,
        src: TextEditor::new("", true),
    })
}

/// `R` on an ENDED workflow pre-fills the arm form from its contract
/// (name, dst, prompt, verify, gate, sources as `agent:task`); `R` on an
/// ACTIVE workflow toasts and opens nothing. On the real handler.
#[test]
fn capital_r_rearms_an_ended_workflow_into_the_form() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let mut wf = drover_core::workflow::Workflow {
        id: "w-ended".into(),
        name: "nightly".into(),
        sources: vec![
            drover_core::SourceRef {
                agent: "local".into(),
                task: "t-1".into(),
            },
            drover_core::SourceRef {
                agent: "kkk".into(),
                task: "t-2".into(),
            },
        ],
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        prompt: "run the nightly".into(),
        verify: Some(drover_core::workflow::VerifyStep {
            agent: "local".into(),
            command: "cargo test".into(),
        }),
        max_iterations: 3,
        require_gate: true,
        state: "ended:exhausted".into(),
        iterations: 3,
        fired_task: None,
        note: None,
        created_at: 0,
        state_changed_at: 0,
        wake_at: None,
        fired_task_status: None,
    };
    {
        let mut b = ui.board.blocking_write();
        b.workflows = vec![wf.clone()];
    }
    let board = ui.board.blocking_read().clone();
    ui.view = View::Workflows;
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('R'), KeyModifiers::SHIFT),
    )
    .unwrap();
    match &ui.modal {
        Some(Modal::ArmForm(f)) => {
            assert_eq!(f.name.to_string(), "nightly");
            assert_eq!(f.dst.to_string(), "local");
            assert_eq!(f.prompt.to_string(), "run the nightly");
            assert_eq!(f.verify.to_string(), "cargo test");
            assert_eq!(f.verify_on.to_string(), "local", "the verify host carried");
            assert!(f.gate, "gate carried");
            assert_eq!(
                f.src.to_string(),
                "local:t-1 kkk:t-2",
                "sources as agent:task text"
            );
        }
        other => panic!("expected the pre-filled arm form, got {other:?}"),
    }
    // ctrl+n on a fully pre-filled form: every field is filled → the
    // GATE row in one press (wave 52's counting friction, closed).
    ui.detail = None;
    ui.modal = None;
    {
        let mut b = ui.board.blocking_write();
        b.workflows = vec![wf.clone()]; // ended:exhausted — re-armable
    }
    let board = ui.board.blocking_read().clone();
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('R'), KeyModifiers::SHIFT),
    )
    .unwrap();
    assert!(matches!(ui.modal, Some(Modal::ArmForm(_))), "R re-arms");
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('n'), KeyModifiers::CONTROL),
    )
    .unwrap();
    match &ui.modal {
        Some(Modal::ArmForm(f)) => assert_eq!(f.field, 9, "ctrl+n lands on the gate"),
        other => panic!("expected the form, got {other:?}"),
    }
    ui.modal = None; // the first phase left the form open — close it
    wf.state = "fired".into(); // an ACTIVE workflow must refuse re-arm
    {
        let mut b = ui.board.blocking_write();
        b.workflows = vec![wf];
    }
    let board = ui.board.blocking_read().clone();
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('R'), KeyModifiers::SHIFT),
    )
    .unwrap();
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("ended workflows only")),
        "an active workflow refuses re-arm: {:?}",
        ui.toasts
    );
    assert!(
        !matches!(ui.modal, Some(Modal::ArmForm(_))),
        "no form opened for an active workflow"
    );
}

#[test]
fn s_on_a_workflow_row_prefills_the_rows_dst_the_aim_is_only_the_fallback() {
    // The inbox's `s` prefills the selected envelope's host (wave 838):
    // the board's `s` must lead with its own row too — the workflow's
    // dst is the agent this row ran on. The aimed agent (the roster's
    // first host) is only the fallback when no row is selected.
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let wf = drover_core::workflow::Workflow {
        id: "w-s".into(),
        name: "nightly".into(),
        sources: Vec::new(),
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        prompt: "run the nightly".into(),
        verify: None,
        max_iterations: 1,
        require_gate: false,
        state: "ended:failed".into(),
        iterations: 1,
        fired_task: None,
        note: None,
        created_at: 0,
        state_changed_at: 0,
        wake_at: None,
        fired_task_status: None,
    };
    {
        let mut b = ui.board.blocking_write();
        b.workflows = vec![wf];
        b.agents = vec![crate::ui::direct_mode_tests::agent("kkk")]; // the aim — NOT the row's dst
    }
    let board = ui.board.blocking_read().clone();
    ui.view = View::Workflows;
    handle_key(&mut ui, &board, key(KeyCode::Char('s'), KeyModifiers::NONE)).unwrap();
    match &ui.modal {
        Some(Modal::SendForm { to, .. }) => {
            assert_eq!(
                to.to_string(),
                "local",
                "the row's dst leads the prefill (the aim is kkk)"
            );
        }
        other => panic!("expected the send form, got {other:?}"),
    }
    // No row (empty board): the aimed agent is the only word left.
    ui.modal = None;
    {
        let mut b = ui.board.blocking_write();
        b.workflows.clear();
    }
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, key(KeyCode::Char('s'), KeyModifiers::NONE)).unwrap();
    match &ui.modal {
        Some(Modal::SendForm { to, .. }) => {
            assert_eq!(to.to_string(), "kkk", "no row → the aimed agent");
        }
        other => panic!("expected the send form, got {other:?}"),
    }
}

#[test]
fn row_verbs_speak_when_their_row_is_missing() {
    // The 841 rule, row-verb edition: `y approve · x cancel · ⏎ details
    // · t transcript · R re-arm` are advertised by the footer, and on
    // an empty board (or a filter that hides every row) each used to
    // swallow silently. The words teach the affordance that fits the
    // situation: an empty board teaches `a` (the row-independent arm
    // verb), a hiding filter teaches esc — which clears it (the
    // board's own esc contract, BACKLOG #6).
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    {
        let mut b = ui.board.blocking_write();
        b.workflows.clear();
    }
    let board = ui.board.blocking_read().clone();
    ui.view = View::Workflows;
    for verb in ['y', 'x', 't', 'R'] {
        handle_key(
            &mut ui,
            &board,
            key(KeyCode::Char(verb), KeyModifiers::NONE),
        )
        .unwrap();
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text.contains(crate::workflows::BOARD_EMPTY_WORDS)),
            "{verb} on an empty board speaks the situation's words: {:?}",
            ui.toasts
        );
    }
    // ⏎ too — and no detail opens for a row that does not exist.
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains(crate::workflows::BOARD_EMPTY_WORDS)),
        "⏎ on an empty board speaks: {:?}",
        ui.toasts
    );
    assert!(ui.detail.is_none(), "no row — no detail");
    // The filter hides every row: the words name esc (which clears).
    let wf = drover_core::workflow::Workflow {
        id: "w-words".into(),
        name: "nightly".into(),
        sources: Vec::new(),
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        prompt: "run the nightly".into(),
        verify: None,
        max_iterations: 1,
        require_gate: false,
        state: "ended:failed".into(),
        iterations: 1,
        fired_task: None,
        note: None,
        created_at: 0,
        state_changed_at: 0,
        wake_at: None,
        fired_task_status: None,
    };
    {
        let mut b = ui.board.blocking_write();
        b.workflows = vec![wf];
    }
    // handle_key consults the board PARAMETER: re-read it, or the
    // filter phase presses keys against the empty snapshot (the words
    // would say "no workflows" while the filter is the real situation).
    let board = ui.board.blocking_read().clone();
    ui.toasts.clear();
    handle_key(&mut ui, &board, key(KeyCode::Char('/'), KeyModifiers::NONE)).unwrap();
    for c in ['z', 'z', 'z'] {
        handle_key(&mut ui, &board, key(KeyCode::Char(c), KeyModifiers::NONE)).unwrap();
    }
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    handle_key(&mut ui, &board, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
    assert!(
        ui.toasts.iter().any(|t| t
            .text
            .contains("the filter hides every row — esc clears it")),
        "x under a hiding filter teaches esc: {:?}",
        ui.toasts
    );
    assert!(
        !matches!(ui.modal, Some(Modal::Confirm { .. })),
        "no row — no cancel question"
    );
}

/// The filter bar's counter keeps its OWN gap (the live find): glued
/// to the query it read `w98· 0 of 0` — one word where the query ends
/// and the counter begins. The 795 family's suffix (`  ·  N of M`)
/// holds here too.
#[test]
fn the_board_filter_bar_keeps_the_counters_gap() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    ui.view = View::Workflows;
    ui.wf_filter.edit = crate::text_editor::TextEditor::new("w98", true);
    let board = ui.board.blocking_read().clone();
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 44)).unwrap();
    term.draw(|f| render(f, &board, &mut ui)).unwrap();
    let buf = term.backend().buffer();
    let frame: String = (0..44)
        .flat_map(|y| (0..150).map(move |x| buf[(x, y)].symbol()))
        .collect();
    assert!(
        frame.contains("w98  ·  0 of 0"),
        "the counter rides its gap: {frame}"
    );
    assert!(
        !frame.contains("w98·"),
        "no glue between the query and the counter:\n{frame}"
    );
}

#[test]
fn the_board_body_says_which_list_is_empty_under_a_hiding_filter() {
    // The render side of the row-missing words (live find, the 153/154
    // honesty class): with one workflow in the store and `zzz` typed,
    // the header said `filter · 0 of 1` while the body claimed
    // "no workflows — a to arm one" — rows existed, the filter hid
    // them. The body now says WHICH list is empty, in the same words
    // the row verbs speak (FILTER_HIDES_EVERY_ROW).
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let wf = drover_core::workflow::Workflow {
        id: "w-body".into(),
        name: "nightly".into(),
        sources: Vec::new(),
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        prompt: "run the nightly".into(),
        verify: None,
        max_iterations: 1,
        require_gate: false,
        state: "ended:failed".into(),
        iterations: 1,
        fired_task: None,
        note: None,
        created_at: 0,
        state_changed_at: 0,
        wake_at: None,
        fired_task_status: None,
    };
    {
        let mut b = ui.board.blocking_write();
        b.workflows = vec![wf];
    }
    let board = ui.board.blocking_read().clone();
    ui.view = View::Workflows;
    ui.wf_filter.edit = crate::text_editor::TextEditor::new("zzz", true);
    ui.wf_filter.typing = false; // merely applied — no caret glyph
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 44)).unwrap();
    term.draw(|f| render(f, &board, &mut ui)).unwrap();
    let buf = term.backend().buffer();
    let body: String = (0..44)
        .flat_map(|y| (0..150).map(move |x| buf[(x, y)].symbol()))
        .collect();
    assert!(
        body.contains(crate::workflows::FILTER_HIDES_EVERY_ROW),
        "the body names the hiding filter: {body}"
    );
    assert!(
        !body.contains("no workflows — a to arm one"),
        "a hiding filter is not an empty board"
    );
    // The truly empty board keeps its own words — the same dictionary the
    // row verbs' toasts speak (BOARD_EMPTY_WORDS, one sentence).
    {
        let mut b = ui.board.blocking_write();
        b.workflows.clear();
    }
    let board = ui.board.blocking_read().clone();
    ui.wf_filter = crate::wf_filter::WfFilter::default();
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 44)).unwrap();
    term.draw(|f| render(f, &board, &mut ui)).unwrap();
    let buf = term.backend().buffer();
    let body: String = (0..44)
        .flat_map(|y| (0..150).map(move |x| buf[(x, y)].symbol()))
        .collect();
    assert!(
        body.contains("no workflows — a to arm one"),
        "the empty board keeps its own words: {body}"
    );
}

#[test]
fn rearm_prefills_a_multiline_prompt_verbatim_the_form_shows_the_rows_it_arms() {
    // The 972 lesson, workflow hand: the contract's prompt rides
    // VERBATIM through R — a CLI-born multi-line prompt re-arms as
    // itself (the old form flattened it with note_oneline, silently
    // re-arming a different prompt). The renderer shows one row per
    // prompt line — the form shows the multi-line truth it arms.
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let wf = drover_core::workflow::Workflow {
        id: "w-ml".into(),
        name: "ml".into(),
        sources: vec![],
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        prompt: "first line\nsecond line".into(),
        verify: None,
        max_iterations: 1,
        require_gate: false,
        state: "ended:exhausted".into(),
        iterations: 1,
        fired_task: None,
        note: None,
        created_at: 0,
        state_changed_at: 0,
        wake_at: None,
        fired_task_status: None,
    };
    {
        let mut b = ui.board.blocking_write();
        b.workflows = vec![wf];
    }
    let board = ui.board.blocking_read().clone();
    ui.view = View::Workflows;
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('R'), KeyModifiers::SHIFT),
    )
    .unwrap();
    match &ui.modal {
        Some(Modal::ArmForm(f)) => {
            let p = f.prompt.to_string();
            assert_eq!(
                p, "first line\nsecond line",
                "the rows ride the hand — the contract re-arms as itself"
            );
            // The renderer shows the multi-line truth it arms: one
            // row per prompt line, words intact.
            let (_, rows, _) = crate::forms::arm_form_rows(f, &[], None);
            let painted: Vec<String> = rows
                .iter()
                .map(|l| {
                    l.spans
                        .iter()
                        .map(|s| s.content.clone())
                        .collect::<Vec<_>>()
                        .join("")
                })
                .collect();
            let prompt_rows: Vec<&String> = painted
                .iter()
                .filter(|r| r.contains("first line") || r.contains("second line"))
                .collect();
            assert_eq!(prompt_rows.len(), 2, "one row per prompt line: {painted:?}");
        }
        other => panic!("expected the arm form, got {other:?}"),
    }
}

fn picker(ui: &mut Ui) -> &SrcPickerState {
    match &ui.modal {
        Some(Modal::SrcPicker(p)) => p,
        other => panic!("expected SrcPicker, got {other:?}"),
    }
}

#[test]
fn p_on_src_field_opens_the_picker_for_the_dst_host() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let board = ui.board.blocking_read().clone();
    ui.modal = Some(arm_form("local"));
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('p'), KeyModifiers::CONTROL),
    )
    .unwrap();
    // The wire read is detached (wave 747): the answer lands in the drain.
    ui.drain_until(&|ui| matches!(ui.modal, Some(Modal::SrcPicker(_))));
    let p = picker(&mut ui);
    assert_eq!(p.agent, "local", "picker lists the dst host");
    assert_eq!(p.tasks.len(), 2, "task_list answers with the host's tasks");
    assert_eq!(p.tasks[0].id, "t-1");
    assert!(p.picked.is_empty());
    assert_eq!(p.cursor, 0);
    // The form is carried, typed fields survive the round trip.
    assert_eq!(p.form.dst.trim(), "local");
}

/// P3 #10-добор: Tab cycles the picker to the next command-capable host
/// and lists ITS tasks; picks made on other hosts survive the switch
/// (agent:task pairs, so cross-host picks never collide).
#[test]
fn tab_in_the_picker_cycles_hosts_and_keeps_picks() {
    use drover_core::remote_agents_shared::AgentInfo;
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    // The roster: kkk + local accept commands, drover is send-only.
    {
        let mut b = ui.board.blocking_write();
        let mk = |id: &str, name: &str, cmds: bool| AgentInfo {
            id: id.into(),
            name: name.into(),
            mode: drover_core::remote_agents_shared::AgentMode::Bypass,
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "h".into(),
            tags: Vec::new(),
            platform: Default::default(),
            version: "0.3.1".into(),
            autonomous: false,
            accepts_commands: cmds,
            connected_at: 0,
            connections: None,
            session_id: None,
            update_available: None,
        };
        b.agents = vec![
            mk("d1", "drover", false),
            mk("k1", "kkk", true),
            mk("l1", "local", true),
        ];
    }
    ui.modal = Some(arm_form("local"));
    let board = ui.board.blocking_read().clone();
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('p'), KeyModifiers::CONTROL),
    )
    .unwrap();
    ui.drain_until(&|ui| matches!(ui.modal, Some(Modal::SrcPicker(_))));
    {
        let p = picker(&mut ui);
        assert_eq!(p.agent, "local");
        assert_eq!(p.hosts, vec!["kkk", "local"], "send-only drover is out");
    }
    // Pick one local task, then Tab → kkk: picks survive, tasks refresh
    // (the Tab's wire read is detached — the drain lands it).
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    handle_key(&mut ui, &board, key(KeyCode::Tab, KeyModifiers::NONE)).unwrap();
    ui.drain_until(&|ui| matches!(&ui.modal, Some(Modal::SrcPicker(p)) if p.agent == "kkk"));
    let p = picker(&mut ui);
    assert_eq!(p.agent, "kkk", "Tab cycles to the next host");
    assert_eq!(p.host_idx, 0, "kkk is index 0 in the sorted list");
    assert_eq!(p.tasks.len(), 2, "kkk's tasks replaced local's list");
    assert_eq!(p.cursor, 0);
    assert_eq!(
        p.picked,
        vec![drover_core::SourceRef {
            agent: "local".into(),
            task: "t-1".into()
        }],
        "cross-host picks survive the switch"
    );
    // Tab again wraps back to local; g merges both into the form text.
    handle_key(&mut ui, &board, key(KeyCode::Tab, KeyModifiers::NONE)).unwrap();
    ui.drain_until(&|ui| matches!(&ui.modal, Some(Modal::SrcPicker(p)) if p.agent == "local"));
    assert_eq!(picker(&mut ui).agent, "local", "wrap-around");
    handle_key(&mut ui, &board, key(KeyCode::Char('g'), KeyModifiers::NONE)).unwrap();
    assert!(
        matches!(ui.modal, Some(Modal::ArmForm(_))),
        "g returns to the form"
    );
}

#[test]
fn p_on_src_without_dst_opens_on_the_first_command_capable_host() {
    // Wave 807: sources may live on ANY command-capable host (Tab
    // cycles them) — an empty dst no longer refuses the picker, it
    // simply starts on the fleet's first command-capable peer (the
    // header names it). The submit's spine check still refuses an
    // empty contract with words.
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    {
        let mut b = ui.board.blocking_write();
        b.agents = vec![super::direct_mode_tests::agent("local")];
    }
    let board = ui.board.blocking_read().clone();
    ui.modal = Some(arm_form(""));
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('p'), KeyModifiers::CONTROL),
    )
    .unwrap();
    // The wire read is detached: the answer lands in the drain.
    ui.drain_until(&|ui| matches!(ui.modal, Some(Modal::SrcPicker(_))));
    let p = picker(&mut ui);
    assert_eq!(
        p.agent, "local",
        "the picker started on the roster's first command-capable host"
    );
    assert_eq!(p.tasks.len(), 2, "its task list landed");
}

#[test]
fn p_in_other_fields_types_normally() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let board = ui.board.blocking_read().clone();
    let mut f = match arm_form("local") {
        Modal::ArmForm(f) => f,
        _ => unreachable!(),
    };
    f.field = 0; // name — `p` is a normal letter here
    ui.modal = Some(Modal::ArmForm(f));
    handle_key(&mut ui, &board, key(KeyCode::Char('p'), KeyModifiers::NONE)).unwrap();
    assert!(matches!(ui.modal, Some(Modal::ArmForm(_))));
    let Modal::ArmForm(f) = ui.modal.clone().unwrap() else {
        unreachable!()
    };
    assert_eq!(
        f.name.trim(),
        "p",
        "`p` in the name field must type, not pick"
    );
}

#[test]
fn enter_toggles_and_g_merges_for_real() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let board = ui.board.blocking_read().clone();
    ui.modal = Some(arm_form("local"));
    // Open the picker, toggle two tasks (⏎ / ⏎ with j between).
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('p'), KeyModifiers::CONTROL),
    )
    .unwrap();
    ui.drain_until(&|ui| matches!(ui.modal, Some(Modal::SrcPicker(_))));
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    handle_key(&mut ui, &board, key(KeyCode::Char('j'), KeyModifiers::NONE)).unwrap();
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert_eq!(picker(&mut ui).picked.len(), 2, "two tasks toggled on");
    // `g` merges them into the form's src buffer, back on the form.
    handle_key(&mut ui, &board, key(KeyCode::Char('g'), KeyModifiers::NONE)).unwrap();
    let Modal::ArmForm(f) = ui.modal.clone().unwrap() else {
        panic!("`g` must return to the form, got {:?}", ui.modal)
    };
    assert_eq!(
        f.src.to_string(),
        "local:t-1 local:t-2",
        "`g` merges the picks into the form's src buffer"
    );
    assert_eq!(
        crate::src_picker::parse_sources_text(&f.src.to_string()),
        vec![
            drover_core::SourceRef {
                agent: "local".into(),
                task: "t-1".into()
            },
            drover_core::SourceRef {
                agent: "local".into(),
                task: "t-2".into()
            },
        ],
        "the src buffer parses into the submitted Workflow.sources"
    );
}

#[test]
fn toggling_the_same_task_twice_removes_it() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let board = ui.board.blocking_read().clone();
    ui.modal = Some(arm_form("local"));
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('p'), KeyModifiers::CONTROL),
    )
    .unwrap();
    ui.drain_until(&|ui| matches!(ui.modal, Some(Modal::SrcPicker(_))));
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(
        picker(&mut ui).picked.is_empty(),
        "⏎ twice on the same task must un-toggle it"
    );
}

#[test]
fn esc_on_src_picker_returns_to_the_arm_form() {
    // The guard for the invisible-modal class: Esc on the picker must put
    // the VISIBLE form back (typed fields intact), not drop to the board
    // and not leave a picker eating keys.
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let board = ui.board.blocking_read().clone();
    let mut f = match arm_form("") {
        Modal::ArmForm(f) => f,
        _ => unreachable!(),
    };
    f.field = 0;
    ui.modal = Some(Modal::ArmForm(f));
    for ch in ['h', 'e', 'l', 'l', 'o'] {
        handle_key(&mut ui, &board, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
    }
    // name → dst, type the host, then prompt → verify → verify-on →
    // max-iter → wake-in → join → src (7 more Tabs — verify-on,
    // max-iter, wake-in and join joined the form).
    handle_key(&mut ui, &board, key(KeyCode::Tab, KeyModifiers::NONE)).unwrap();
    for ch in ['l', 'o', 'c', 'a', 'l'] {
        handle_key(&mut ui, &board, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
    }
    for _ in 0..7 {
        handle_key(&mut ui, &board, key(KeyCode::Tab, KeyModifiers::NONE)).unwrap();
    }
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('p'), KeyModifiers::CONTROL),
    )
    .unwrap();
    ui.drain_until(&|ui| matches!(ui.modal, Some(Modal::SrcPicker(_))));
    assert!(
        matches!(ui.modal, Some(Modal::SrcPicker(_))),
        "picker must be open before Esc"
    );
    handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
    let Modal::ArmForm(back) = ui.modal.clone().unwrap() else {
        panic!("Esc must return to the form, got {:?}", ui.modal)
    };
    assert_eq!(back.name.trim(), "hello", "typed name survives the picker");
    assert_eq!(back.dst.trim(), "local", "typed dst survives the picker");
    assert!(
        back.src.to_string().is_empty(),
        "Esc cancels, does not merge into the src buffer"
    );
    // And the keyboard belongs to the form again — typing goes to name.
    assert_eq!(back.field, 8, "returns to the src row you left");
    handle_key(&mut ui, &board, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
    let Modal::ArmForm(after) = ui.modal.clone().unwrap() else {
        unreachable!()
    };
    assert_eq!(after.name.trim(), "hello", "keys are not eaten after Esc");
    assert!(
        matches!(ui.modal, Some(Modal::ArmForm(_))),
        "no invisible picker survives Esc"
    );
}

#[test]
fn typed_src_text_feeds_the_submitted_workflow_sources() {
    // P3 #10-dobor: the src row is free text now — type `agent:task`
    // pairs (the CLI's `--src a:t` form) and Enter arms with them.
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let board = ui.board.blocking_read().clone();
    let mut f = match arm_form("local") {
        Modal::ArmForm(f) => f,
        _ => unreachable!(),
    };
    f.field = 8; // the src row
    ui.modal = Some(Modal::ArmForm(f));
    for ch in "web-1:a1 web-2:a2".chars() {
        handle_key(&mut ui, &board, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
    }
    assert!(
        matches!(ui.modal, Some(Modal::ArmForm(_))),
        "typing stays in the form; src is typeable, not a dead row"
    );
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    let wfs = ui.store.list().unwrap();
    let wf = wfs
        .first()
        .unwrap_or_else(|| panic!("Enter must insert a workflow"));
    assert_eq!(
        wf.sources,
        vec![
            drover_core::SourceRef {
                agent: "web-1".into(),
                task: "a1".into()
            },
            drover_core::SourceRef {
                agent: "web-2".into(),
                task: "a2".into()
            },
        ],
        "typed --src text becomes the submitted Workflow.sources"
    );
    assert!(ui.modal.is_none(), "Enter submits the arm form");
}

/// CLI parity (`--wake-in`): a numeric wake-in lands in the stored
/// `wake_at` (now + seconds); garbage stays in the form with an honest
/// toast — the arm must not silently drop the timer.
/// A HUGE wake-in saturates: the deadline is "effectively never" —
/// the arm succeeds and the workflow does NOT fire instantly (the old
/// arithmetic wrapped into a past time).
#[test]
fn huge_wake_in_saturates_instead_of_firing_instantly() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let board = ui.board.blocking_read().clone();
    let mut f = match arm_form("local") {
        Modal::ArmForm(f) => f,
        _ => unreachable!(),
    };
    f.field = 6; // the wake-in row
    f.wake_in = TextEditor::from(u64::MAX.to_string().as_str());
    ui.modal = Some(Modal::ArmForm(f));
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    let wfs = ui.store.list().unwrap();
    let wf = wfs.first().unwrap_or_else(|| panic!("armed"));
    let wake_at = wf.wake_at.expect("the deadline recorded");
    // The store saturates u64 deadlines at i64::MAX (year 292M) —
    // "effectively never", NOT a wrapped past time.
    assert_eq!(wake_at, i64::MAX as u64, "saturated, not wrapped");
    assert!(
        wake_at > drover_core::now_ms(),
        "a future deadline, not a past one"
    );
}

#[test]
fn wake_in_becomes_wake_at_and_garbage_stays_in_the_form() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let board = ui.board.blocking_read().clone();
    let mut f = match arm_form("local") {
        Modal::ArmForm(f) => f,
        _ => unreachable!(),
    };
    f.field = 6; // the wake-in row
    ui.modal = Some(Modal::ArmForm(f));
    for ch in "120".chars() {
        handle_key(&mut ui, &board, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
    }
    let before = drover_core::now_ms();
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    let wfs = ui.store.list().unwrap();
    let wf = wfs
        .first()
        .unwrap_or_else(|| panic!("Enter must insert a workflow"));
    let wake_at = wf.wake_at.expect("the deadline recorded");
    assert!(
        wake_at >= before + 120_000 && wake_at <= before + 125_000,
        "wake_at = now + ~120s, got {wake_at} (before {before})"
    );
    // Garbage: the form stays open, the store untouched. (The row is
    // pre-filled directly — no field navigation to drift.)
    let mut f = match arm_form("local") {
        Modal::ArmForm(f) => f,
        _ => unreachable!(),
    };
    f.field = 6; // the wake-in row
    f.wake_in = TextEditor::from("soon");
    ui.modal = Some(Modal::ArmForm(f));
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(
        matches!(ui.modal, Some(Modal::ArmForm(_))),
        "garbage wake-in keeps the form open"
    );
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("wake in: seconds")),
        "says what the row wants: {:?}",
        ui.toasts
    );
    assert!(
        ui.store.list().unwrap().len() == 1,
        "the garbage arm was not inserted"
    );
}

/// CLI parity: the `verify on` row names the host the verify command
/// runs on (empty = dst — the CLI's `--verify-on` default). Enter
/// submits from any row; the stored contract must carry the host.
/// Wave 47's live trap closed: the workflow detail answers its verbs —
/// `y` approves the gate WITHOUT leaving the detail, `x` hands over to
/// the cancel confirm (the detail closes). Esc/⏎ still go back.
/// An accidental Enter in the message form must not queue garbage:
/// an empty payload would hand the agent an empty prompt (a wasted
/// run); an empty `to` would queue an undeliverable envelope. Both
/// toast honestly and the form STAYS (nothing queued).
#[test]
fn arm_form_refuses_empty_name_dst_prompt() {
    // Wave 143's live find: the store carried a NAMELESS parked
    // workflow — the arm form submitted an empty contract. The spine
    // (name/dst/prompt) is now refused per-field, SendForm's voice.
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let board = ui.board.blocking_read().clone();
    ui.view = View::Workflows;
    let empty = || ArmFormData {
        field: 0,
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
    };
    // Empty everything: the name fires first — and the caret JUMPS to
    // the name row (wave 808), even from the gate row (the ctrl+n
    // story: ⏎ on the gate refused about the NAME, blind).
    ui.modal = Some(Modal::ArmForm({
        let mut f = empty();
        f.field = 9; // standing on the gate row
        f
    }));
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("name is empty")),
        "the empty name is called out: {:?}",
        ui.toasts
    );
    assert!(
        matches!(ui.modal, Some(Modal::ArmForm { .. })),
        "the form stays"
    );
    let Some(Modal::ArmForm(f)) = &ui.modal else {
        unreachable!()
    };
    assert_eq!(f.field, 0, "the caret jumped to the name row that refused");
    // Name + dst but no prompt: the prompt fires — and the caret lands
    // on the prompt row.
    ui.toasts.clear();
    let mut f = empty();
    f.name = TextEditor::from("w");
    f.dst = TextEditor::from("local");
    f.field = 9;
    ui.modal = Some(Modal::ArmForm(f));
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("prompt is empty")),
        "the empty prompt is called out: {:?}",
        ui.toasts
    );
    let Some(Modal::ArmForm(f)) = &ui.modal else {
        unreachable!()
    };
    assert_eq!(f.field, 2, "the caret jumped to the prompt row");
    // CLI parity refusals lead too: garbage max-iter lands on its row,
    // garbage wake-in on its own.
    ui.toasts.clear();
    let mut f = empty();
    f.name = TextEditor::from("w");
    f.dst = TextEditor::from("local");
    f.prompt = TextEditor::from("p");
    f.max_iter = TextEditor::from("zero");
    f.field = 9;
    ui.modal = Some(Modal::ArmForm(f));
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("max iter:")),
        "the garbage max-iter is called out: {:?}",
        ui.toasts
    );
    let Some(Modal::ArmForm(f)) = &ui.modal else {
        unreachable!()
    };
    assert_eq!(f.field, 5, "the caret jumped to the max-iter row");
    ui.toasts.clear();
    let mut f = empty();
    f.name = TextEditor::from("w");
    f.dst = TextEditor::from("local");
    f.prompt = TextEditor::from("p");
    f.wake_in = TextEditor::from("soon");
    f.field = 9;
    ui.modal = Some(Modal::ArmForm(f));
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("wake in:")),
        "the garbage wake-in is called out: {:?}",
        ui.toasts
    );
    let Some(Modal::ArmForm(f)) = &ui.modal else {
        unreachable!()
    };
    assert_eq!(f.field, 6, "the caret jumped to the wake-in row");
    // The full spine submits: the form closes, the store takes the row.
    ui.toasts.clear();
    ui.modal = Some(Modal::ArmForm({
        let mut f = empty();
        f.name = TextEditor::from("arm-refusal-proof");
        f.dst = TextEditor::from("local");
        f.prompt = TextEditor::from("p");
        f
    }));
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(ui.modal.is_none(), "a full contract submits");
    assert!(
        ui.store
            .list()
            .unwrap()
            .iter()
            .any(|w| w.name == "arm-refusal-proof"),
        "the workflow landed in the store"
    );
}

/// The roster-provable impossibility, refused AT THE DOOR (the live
/// probe of the engine's forever-knock): a letter to a send-only
/// host can never be delivered — the form says the roster's words,
/// the caret leads back to `to`, NOTHING queues. A receiver queues
/// normally.
#[test]
fn send_form_refuses_a_send_only_target_before_the_store() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let board = ui.board.blocking_read().clone();
    ui.view = View::Workflows;
    {
        let mut closed = super::direct_mode_tests::agent("drover");
        closed.accepts_commands = false;
        let mut b = ui.board.blocking_write();
        b.agents = vec![super::direct_mode_tests::agent("local"), closed];
    }
    ui.modal = Some(Modal::SendForm {
        field: 2,
        to: TextEditor::from("drover"),
        topic: TextEditor::from("probe"),
        payload: TextEditor::from("withdraw me"),
        inbox_return: None,
    });
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("send-only (it runs nothing)")),
        "the roster's words call it out: {:?}",
        ui.toasts
    );
    assert!(
        matches!(ui.modal, Some(Modal::SendForm { .. })),
        "the form stays"
    );
    let Some(Modal::SendForm { field, .. }) = &ui.modal else {
        unreachable!()
    };
    assert_eq!(*field, 0, "the caret leads back to the `to` row");
    assert!(
        ui.store.envelopes().unwrap().is_empty(),
        "nothing queues — the letter can never be delivered"
    );
    // A receiver queues normally (the refusal is target-specific).
    ui.modal = Some(Modal::SendForm {
        field: 2,
        to: TextEditor::from("local"),
        topic: TextEditor::from("probe"),
        payload: TextEditor::from("reach me"),
        inbox_return: None,
    });
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(
        !matches!(ui.modal, Some(Modal::SendForm { .. })),
        "the letter went through"
    );
    assert_eq!(ui.store.envelopes().unwrap().len(), 1);
}

#[test]
fn send_form_refuses_empty_payload_and_empty_to() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let board = ui.board.blocking_read().clone();
    ui.view = View::Workflows;
    // Empty everything: the `to` fires first.
    ui.modal = Some(Modal::SendForm {
        field: 0,
        to: TextEditor::new("", true),
        topic: TextEditor::new("", true),
        payload: TextEditor::new("", true),
        inbox_return: None,
    });
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("to is empty")),
        "the empty `to` is called out: {:?}",
        ui.toasts
    );
    assert!(
        matches!(ui.modal, Some(Modal::SendForm { .. })),
        "the form stays"
    );
    // Wave 808: the refusal LEADS BY THE HAND — the caret lands on
    // the `to` row, not wherever the operator stood.
    let Some(Modal::SendForm { field, .. }) = &ui.modal else {
        unreachable!()
    };
    assert_eq!(*field, 0, "the caret jumped to the `to` row");
    assert!(ui.store.envelopes().unwrap().is_empty(), "nothing queued");
    // A `to` but an empty payload: the payload fires, still nothing.
    ui.modal = Some(Modal::SendForm {
        field: 2,
        to: TextEditor::from("local"),
        topic: TextEditor::new("", true),
        payload: TextEditor::new("", true),
        inbox_return: None,
    });
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("payload is empty")),
        "the empty payload is called out: {:?}",
        ui.toasts
    );
    assert!(
        matches!(ui.modal, Some(Modal::SendForm { .. })),
        "the form stays"
    );
    let Some(Modal::SendForm { field, .. }) = &ui.modal else {
        unreachable!()
    };
    assert_eq!(*field, 2, "the caret jumped to the payload row");
    assert!(ui.store.envelopes().unwrap().is_empty(), "nothing queued");
    // A real payload queues (the happy path is intact).
    ui.modal = Some(Modal::SendForm {
        field: 2,
        to: TextEditor::from("local"),
        topic: TextEditor::from("proof"),
        payload: TextEditor::from("reply INBOXPROOF"),
        inbox_return: None,
    });
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(
        ui.store.envelopes().unwrap().len() == 1,
        "the real message queued"
    );
}

/// The empty-submit refusal family CLOSES (wave 1011): resume (77), send
/// (816) and arm (808/958) already refuse an empty ⏎ with words and keep
/// the form. Four siblings still broke the contract — the two SEARCH forms
/// swallowed the Enter whole (TextEditor ate it, silence), and the two
/// WRITE forms closed and let the worker's boundary bail speak late. All
/// four now speak at the form: words + the form stays, nothing spawns.
#[test]
fn the_search_and_write_forms_refuse_an_empty_enter_like_the_family() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let board = ui.board.blocking_read().clone();
    ui.view = View::Hosts;
    // 1. The FLEET search (S): empty ⏎ — words + the form stays. A
    //    whitespace-only query is the same refusal (trim decides).
    ui.modal = Some(Modal::FleetSearchForm {
        query: TextEditor::new("", true),
    });
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("query is empty")),
        "the empty fleet query is called out: {:?}",
        ui.toasts
    );
    assert!(
        matches!(ui.modal, Some(Modal::FleetSearchForm { .. })),
        "the fleet form stays"
    );
    assert!(
        ui.fleet_search.is_none(),
        "no search went out — no pending ask"
    );
    ui.toasts.clear();
    ui.modal = Some(Modal::FleetSearchForm {
        query: TextEditor::from("   "),
    });
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("query is empty")),
        "the whitespace-only fleet query is the same refusal: {:?}",
        ui.toasts
    );
    // 2. The host's own search (/): the agent's name rides the words.
    ui.toasts.clear();
    ui.modal = Some(Modal::SearchForm {
        agent: "local".into(),
        query: TextEditor::new("", true),
    });
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(
        ui.toasts
            .iter()
            .any(|t| { t.text.contains("query is empty") && t.text.contains("local") }),
        "the empty host query names the host: {:?}",
        ui.toasts
    );
    assert!(
        matches!(ui.modal, Some(Modal::SearchForm { .. })),
        "the host search form stays"
    );
    // 3. The model form: the empty write refuses ON the form — no job, no
    //    late drain words (the core's boundary bail stays as the brace).
    ui.toasts.clear();
    ui.modal = Some(Modal::ModelForm {
        path: String::new(),
        agent: "local".into(),
        kind: drover_core::models::AgentKind::Opencode,
        value: TextEditor::new("", true),
    });
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("model is empty")),
        "the empty model is called out: {:?}",
        ui.toasts
    );
    assert!(
        matches!(ui.modal, Some(Modal::ModelForm { .. })),
        "the model form stays"
    );
    // 4. The key form: same words-shape — and the EMPTY SECRET never rides
    //    to the worker at all.
    ui.toasts.clear();
    ui.modal = Some(Modal::KeyForm {
        agent: "local".into(),
        kind: drover_core::models::AgentKind::Opencode,
        provider: "openrouter".into(),
        value: TextEditor::new("", true),
        path: "/home/kkk/.local/share/opencode/auth.json".into(),
    });
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("key is empty")),
        "the empty key is called out: {:?}",
        ui.toasts
    );
    assert!(
        matches!(ui.modal, Some(Modal::KeyForm { .. })),
        "the key form stays"
    );
    // The 1031 contract: the re-created form carries the WHERE — the
    // path survives the refusal's rebuild (every re-create must).
    match &ui.modal {
        Some(Modal::KeyForm { path, .. }) => {
            assert_eq!(
                path, "/home/kkk/.local/share/opencode/auth.json",
                "the writes-path rides the re-create"
            );
        }
        other => panic!("the key form stays, got {other:?}"),
    }
    // The non-empty ⏎ still submits everywhere (the family guards don't
    // pinch the honest path): a real fleet query over a drivable roster
    // opens the pending ask.
    ui.toasts.clear();
    use drover_core::remote_agents_shared::AgentInfo;
    {
        let mut b = ui.board.blocking_write();
        let mk = |id: &str, name: &str, cmds: bool| AgentInfo {
            id: id.into(),
            name: name.into(),
            mode: drover_core::remote_agents_shared::AgentMode::Bypass,
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "h".into(),
            tags: Vec::new(),
            platform: Default::default(),
            version: "0.3.1".into(),
            autonomous: false,
            accepts_commands: cmds,
            connected_at: 0,
            connections: None,
            session_id: None,
            update_available: None,
        };
        b.agents = vec![mk("l1", "local", true)];
    }
    let board = ui.board.blocking_read().clone();
    ui.modal = Some(Modal::FleetSearchForm {
        query: TextEditor::from("drover"),
    });
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(
        ui.fleet_search.is_some(),
        "a real query opens the fleet ask"
    );
}

#[test]
fn the_workflow_detail_answers_y_and_x() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let wf = drover_core::workflow::Workflow {
        id: "w-detail".into(),
        name: "gated".into(),
        sources: Vec::new(),
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        prompt: "p".into(),
        verify: None,
        max_iterations: 1,
        require_gate: true,
        state: "needs_human:join met (1 source): approve to dispatch".into(),
        iterations: 0,
        fired_task: Some("t-9".into()),
        note: None,
        created_at: 0,
        state_changed_at: 0,
        wake_at: None,
        fired_task_status: None,
    };
    let _ = ui.store.insert(&wf); // approve transitions the STORED row
    {
        let mut b = ui.board.blocking_write();
        b.workflows = vec![wf.clone()];
    }
    let board = ui.board.blocking_read().clone();
    ui.view = View::Workflows;
    // ⏎ opens the detail of the selected row…
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(ui.detail.is_some(), "⏎ opens the detail");
    // …`y` approves it IN the detail (the old code swallowed the key).
    handle_key(&mut ui, &board, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
    let stored = ui
        .store
        .list()
        .unwrap()
        .into_iter()
        .next()
        .expect("the workflow recorded");
    assert_eq!(stored.state, "approved", "y approved from the detail");
    assert!(ui.toasts.iter().any(|t| t.text.contains("approved")));
    assert!(ui.detail.is_some(), "the detail stays open after y");
    // `x` opens the cancel confirm ON TOP of the detail (the 800 rule,
    // wave 860: the reading surface never closes itself — the old code
    // cleared `ui.detail` first and a declined `x` threw the reader on
    // the bare board).
    handle_key(&mut ui, &board, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
    assert!(
        ui.detail.is_some(),
        "x hands over to the confirm, detail up"
    );
    assert!(
        matches!(&ui.modal, Some(Modal::Confirm { question, .. }) if question.contains("gated")),
        "the cancel confirm carries the workflow name: {:?}",
        ui.modal
    );
    // `t` opens the fired task's transcript from the detail.
    ui.modal = None; // the x-phase's confirm is closed first
    ui.detail = Some(Detail::Workflow("w-detail".into()));
    handle_key(&mut ui, &board, key(KeyCode::Char('t'), KeyModifiers::NONE)).unwrap();
    assert!(
        matches!(&ui.modal, Some(Modal::TaskTranscript { .. })),
        "t opens the transcript from the detail: {:?}",
        ui.modal
    );
    ui.modal = None;
    // `R` on an ENDED detail re-arms (the form replaces the detail).
    {
        let mut b = ui.board.blocking_write();
        if let Some(w) = b.workflows.first_mut() {
            w.state = "ended:done".into();
        }
    }
    ui.detail = Some(Detail::Workflow("w-detail".into()));
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('R'), KeyModifiers::SHIFT),
    )
    .unwrap();
    assert!(
        matches!(ui.modal, Some(Modal::ArmForm(_))),
        "R re-arms from the detail: {:?}",
        ui.modal
    );
    assert!(
        ui.detail.is_some(),
        "the re-arm form rides on top; the contract survives (the 800 rule)"
    );
    // Esc/⏎ still go back.
    ui.modal = None;
    ui.detail = Some(Detail::Workflow("w-detail".into()));
    handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
    assert!(ui.detail.is_none(), "esc still backs out");
}

/// The board's last mile (wave 878): `n` walks the questions — from a
/// parked cursor the walk lands on the first NEEDS YOU row, a second
/// `n` moves to the next (wrap), and `y` approves EXACTLY the row the
/// walk landed on (real store — the approve transitions the stored
/// row). An empty walk speaks and leaves the cursor alone.
#[test]
fn n_walks_the_needs_you_rows_and_y_approves_the_landed_row() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let gated = |name: &str, ui: &mut Ui| {
        let w = drover_core::workflow::Workflow {
            id: format!("w-{name}"),
            name: name.into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: true,
            state: "needs_human:no sources — the join is vacuously met".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: 0,
            state_changed_at: 0,
            wake_at: None,
            fired_task_status: None,
        };
        let _ = ui.store.insert(&w); // the approve transitions the STORED row
        w
    };
    let (a, b) = (gated("one", &mut ui), gated("two", &mut ui));
    let ended = {
        let w = drover_core::workflow::Workflow {
            id: "w-old".into(),
            name: "old".into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: "ended:done".into(),
            iterations: 1,
            fired_task: None,
            note: None,
            created_at: 0,
            state_changed_at: 0,
            wake_at: None,
            fired_task_status: None,
        };
        let _ = ui.store.insert(&w);
        w
    };
    {
        let mut board = ui.board.blocking_write();
        board.workflows = vec![ended.clone(), a, b];
    }
    ui.view = View::Workflows;
    let board = ui.board.blocking_read().clone();
    // The cursor parks on the ENDED row (board order puts NEEDS YOU
    // first, so the ended row sorts last) via the real movement verb.
    let rows = crate::workflows::wf_rows(&board, &ui);
    assert_eq!(rows[rows.len() - 1].1, "ended", "the ended row sorts last");
    ui.record_wf_sel(&board, rows.len() - 1);
    // `n`: the walk wraps to the first question.
    handle_key(&mut ui, &board, key(KeyCode::Char('n'), KeyModifiers::NONE)).unwrap();
    assert_eq!(
        rows[ui.wf_idx].0.name, "one",
        "the walk landed on the first question"
    );
    // A second `n`: the NEXT question (a self-land would trap the loop).
    handle_key(&mut ui, &board, key(KeyCode::Char('n'), KeyModifiers::NONE)).unwrap();
    assert_eq!(
        rows[ui.wf_idx].0.name, "two",
        "the walk moved to the second question"
    );
    // `y` approves EXACTLY the row the walk landed on.
    handle_key(&mut ui, &board, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
    let stored = ui
        .store
        .list()
        .unwrap()
        .into_iter()
        .find(|w| w.name == "two")
        .expect("the walked-to workflow recorded");
    assert_eq!(stored.state, "approved", "y approved the landed row");
    assert!(ui.toasts.iter().any(|t| t.text.contains("approved two")));
    // The honest empty (the 841 rule): "two" is ANSWERED (the snapshot
    // holds it as fired), "one" still waits — the walk first LEAVES the
    // running row for the remaining question (its legitimate job), then
    // with the cursor ON the only question it speaks instead of moving.
    {
        let mut board = ui.board.blocking_write();
        board.workflows[2].state = "fired".into(); // "two" runs now
    }
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, key(KeyCode::Char('n'), KeyModifiers::NONE)).unwrap();
    let rows = crate::workflows::wf_rows(&board, &ui);
    assert_eq!(
        rows[ui.wf_idx].0.name, "one",
        "the walk left the answered row for the remaining question"
    );
    let before = ui.wf_idx;
    handle_key(&mut ui, &board, key(KeyCode::Char('n'), KeyModifiers::NONE)).unwrap();
    assert_eq!(ui.wf_idx, before, "no move without another question");
    assert!(
        ui.toasts.iter().any(|t| t
            .text
            .contains("the only needs-you row is under your cursor")),
        "the walk names the row it could not leave"
    );
}

/// The board's reverse door (wave 881): `J` on a workflow row opens the
/// F3 journal narrowed to THAT workflow's life — the filter is the row's
/// NAME (the currency the lifecycle lines speak), the cursor rides the
/// newest matching line, the footer's T hint asks the FILTERED first row
/// (a fired row advertises the transcript, an ended one does not), and
/// esc returns to the board with the cursor on the row that opened it.
/// On the real handler with a real store.
#[test]
fn j_opens_the_journal_narrowed_to_the_rows_workflow_and_esc_returns() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let wf = |name: &str, state: &str, fired: Option<&str>, ui: &mut Ui| {
        let w = drover_core::workflow::Workflow {
            id: format!("w-{name}"),
            name: name.into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: state.into(),
            iterations: 1,
            fired_task: fired.map(std::convert::Into::into),
            note: None,
            created_at: 0,
            state_changed_at: 0,
            wake_at: None,
            fired_task_status: None,
        };
        let _ = ui.store.insert(&w);
        w
    };
    let alpha = wf("alpha", "ended:done", None, &mut ui);
    let beta = wf(
        "beta",
        "fired",
        Some("2962c4a0-81c3-42ac-bdbf-7f3fcfcfe3e5"),
        &mut ui,
    );
    {
        let mut board = ui.board.blocking_write();
        board.workflows = vec![alpha.clone(), beta.clone()];
        board.journal = vec![
            drover_core::board::JournalLine {
                t: 6,
                agent: Some("local".into()),
                line: "workflow alpha ended done".into(),
            },
            drover_core::board::JournalLine {
                t: 5,
                agent: Some("local".into()),
                line: "workflow alpha fired · iter 1/1 → 6f771947 on local".into(),
            },
            drover_core::board::JournalLine {
                t: 4,
                agent: Some("local".into()),
                line: "workflow beta fired · iter 1/1 → 2962c4a0 on local".into(),
            },
            drover_core::board::JournalLine {
                t: 3,
                agent: Some("relay".into()),
                line: "connected · session 89e265f8".into(),
            },
        ];
    }
    ui.view = View::Workflows;
    let board = ui.board.blocking_read().clone();
    // The cursor parks on the ENDED row and J narrows to its life.
    let rows = crate::workflows::wf_rows(&board, &ui);
    let idx = rows
        .iter()
        .position(|(w, _)| w.name == "alpha")
        .expect("the ended row is on the board");
    ui.record_wf_sel(&board, idx);
    handle_key(&mut ui, &board, key(KeyCode::Char('J'), KeyModifiers::NONE)).unwrap();
    let Some(Modal::Journal {
        entries,
        query,
        cursor,
        can_read,
        ..
    }) = ui.modal.as_ref()
    else {
        panic!("J opened the journal, got {:?}", ui.modal.is_some());
    };
    assert_eq!(query.as_str(), "alpha", "the filter is the row's workflow");
    let vis = crate::journal::visible(entries, query.as_str());
    assert_eq!(vis.len(), 2, "only this workflow's lifecycle lines show");
    assert!(
        vis[0].line.contains("ended done"),
        "the newest line of the run sits under the cursor"
    );
    assert_eq!(*cursor, 0, "the cursor rides the newest matching line");
    assert!(!*can_read, "no task id8 in the lines — no T advertised");
    // esc returns to the board, the cursor kept the row that opened it.
    handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
    assert!(ui.modal.is_none(), "esc closed the journal");
    assert_eq!(ui.view, View::Workflows, "the board stayed under the modal");
    assert_eq!(ui.wf_idx, idx, "the cursor kept the row");
    // The FIRED row: the journal's first matching line carries the task's
    // id8 — the footer advertises the T transcript from the same door.
    let board = ui.board.blocking_read().clone();
    let rows = crate::workflows::wf_rows(&board, &ui);
    let idx = rows
        .iter()
        .position(|(w, _)| w.name == "beta")
        .expect("the fired row is on the board");
    ui.record_wf_sel(&board, idx);
    handle_key(&mut ui, &board, key(KeyCode::Char('J'), KeyModifiers::NONE)).unwrap();
    let Some(Modal::Journal { can_read, .. }) = ui.modal.as_ref() else {
        panic!("J opened the journal for the fired row");
    };
    assert!(*can_read, "the fired line's id8 advertises the transcript");
    // The honest empty (the 841 rule): no rows — no journal, words.
    let (mut empty, _cap2) = super::direct_mode_tests::ui_with_engine();
    let board = empty.board.blocking_read().clone();
    empty.view = View::Workflows;
    handle_key(
        &mut empty,
        &board,
        key(KeyCode::Char('J'), KeyModifiers::NONE),
    )
    .unwrap();
    assert!(empty.modal.is_none(), "no rows — no journal");
    assert!(
        empty.toasts.iter().any(|t| t.text.contains("no workflows")),
        "the empty board speaks"
    );
}

/// The door rides the READING PLACE too (wave 882): `J` in the
/// full-screen contract opens the same narrowed journal, and esc
/// returns to the CONTRACT (a reading surface never closes itself —
/// the detail stays under the journal, the `t` transcript's own
/// layering). On the real handler with a real store.
#[test]
fn j_from_the_full_screen_contract_opens_the_workflows_journal() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let alpha = {
        let w = drover_core::workflow::Workflow {
            id: "w-alpha".into(),
            name: "alpha".into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: "ended:done".into(),
            iterations: 1,
            fired_task: None,
            note: None,
            created_at: 0,
            state_changed_at: 0,
            wake_at: None,
            fired_task_status: None,
        };
        let _ = ui.store.insert(&w);
        w
    };
    {
        let mut board = ui.board.blocking_write();
        board.workflows = vec![alpha.clone()];
        board.journal = vec![
            drover_core::board::JournalLine {
                t: 6,
                agent: Some("local".into()),
                line: "workflow alpha ended done".into(),
            },
            drover_core::board::JournalLine {
                t: 3,
                agent: Some("relay".into()),
                line: "connected · session 89e265f8".into(),
            },
        ];
    }
    ui.view = View::Workflows;
    ui.detail = Some(Detail::Workflow("w-alpha".into()));
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, key(KeyCode::Char('J'), KeyModifiers::NONE)).unwrap();
    let Some(Modal::Journal { entries, query, .. }) = ui.modal.as_ref() else {
        panic!("J from the contract opened the journal");
    };
    assert_eq!(
        query.as_str(),
        "alpha",
        "the filter is the contract's workflow"
    );
    let vis = crate::journal::visible(entries, query.as_str());
    assert_eq!(vis.len(), 1, "only this workflow's line shows");
    // esc peels the journal — the contract REMAINS (a reading surface
    // never closes itself; the `t` transcript layers the same way).
    handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
    assert!(ui.modal.is_none(), "esc closed the journal");
    assert!(
        matches!(ui.detail, Some(Detail::Workflow(ref i)) if i == "w-alpha"),
        "the contract stays under the journal"
    );
}

/// The inbox everywhere: `M` opens it from a HOSTS view (not just the
/// board), `/` starts the filter, letters narrow it live, Enter keeps,
/// Esc closes. On the real handler with two seeded envelopes.
#[test]
fn m_opens_the_inbox_from_hosts_and_typing_filters() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    // The mail truth is the STORE (the 963 rule on the read side):
    // the dispatch seeds it the way the world does.
    super::direct_mode_tests::seed_letter(&ui, "local", "proof", "the payload", Some("INBOXPROOF"));
    super::direct_mode_tests::seed_letter(&ui, "kkk", "handoff", "the payload", None);
    let board = ui.board.blocking_read().clone();
    ui.view = View::Hosts;
    handle_key(&mut ui, &board, key(KeyCode::Char('M'), KeyModifiers::NONE)).unwrap();
    let Some(Modal::Inbox { mail, cursor, .. }) = &ui.modal else {
        panic!("M opens the inbox from hosts: {:?}", ui.modal);
    };
    assert_eq!(mail.len(), 2);
    assert_eq!(*cursor, 0);
    // PgDn pages by INBOX_PAGE: cursor 0 → 1 (the second envelope).
    handle_key(&mut ui, &board, key(KeyCode::PageDown, KeyModifiers::NONE)).unwrap();
    match &ui.modal {
        Some(Modal::Inbox { cursor, .. }) => assert_eq!(*cursor, 1, "the page moved"),
        other => panic!("expected the inbox, got {other:?}"),
    }
    // `/` starts the filter; letters narrow it to the reply match (the
    // cursor clamps into the shrunken result set).
    handle_key(&mut ui, &board, key(KeyCode::Char('/'), KeyModifiers::NONE)).unwrap();
    for ch in "inboxproof".chars() {
        handle_key(&mut ui, &board, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
    }
    match &ui.modal {
        Some(Modal::Inbox {
            query,
            typing,
            cursor,
            ..
        }) => {
            assert_eq!(query.as_str(), "inboxproof");
            assert!(typing, "letters feed the filter");
            assert_eq!(*cursor, 0);
        }
        other => panic!("expected the inbox, got {other:?}"),
    }
    // Enter keeps the filter (typing off); Esc closes the inbox.
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    match &ui.modal {
        Some(Modal::Inbox { typing, .. }) => assert!(!typing, "Enter keeps"),
        other => panic!("expected the inbox, got {other:?}"),
    }
    // ⏎ on a row: the full-screen detail of THAT envelope…
    let cursor_before = match &ui.modal {
        Some(Modal::Inbox { cursor, .. }) => *cursor,
        other => panic!("expected the inbox, got {other:?}"),
    };
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    match &ui.modal {
        Some(Modal::EnvelopeDetail { env, scroll, .. }) => {
            assert_eq!(env.to_agent, "local");
            assert_eq!(env.reply.as_deref(), Some("INBOXPROOF"));
            assert_eq!(*scroll, 0, "opens at the top");
        }
        other => panic!("⏎ opens the detail, got {other:?}"),
    }
    // Esc returns to the INBOX (the mail list preserved, cursor kept).
    handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
    match &ui.modal {
        Some(Modal::Inbox { mail, cursor, .. }) => {
            assert_eq!(mail.len(), 2, "the inbox is back");
            assert_eq!(*cursor, cursor_before, "the cursor is kept");
        }
        other => panic!("esc returns to the inbox, got {other:?}"),
    }
    // j/k scrolls inside the detail; esc closes the inbox.
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    handle_key(&mut ui, &board, key(KeyCode::Char('j'), KeyModifiers::NONE)).unwrap();
    match &ui.modal {
        Some(Modal::EnvelopeDetail { scroll, .. }) => assert_eq!(*scroll, 1, "scrolls"),
        other => panic!("expected the detail, got {other:?}"),
    }
    handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
    handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
    assert!(ui.modal.is_none(), "esc closes the inbox");
}

/// Wave 797 (the list's wave-639 rule reaches the detail): a reply that
/// lands while the detail is open shows up on the next frame — and `y`
/// in the detail yanks what exists NOW, not the open-time snapshot.
/// The landing is the STORE's (the 963 rule on the read side, wave
/// 980): the companion writes the store, the open detail follows it
/// without waiting for the engine's publish tick.
#[test]
fn the_open_envelope_detail_follows_the_store_and_y_yanks_fresh() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let id = super::direct_mode_tests::seed_letter(&ui, "local", "wave797", "the payload", None);
    ui.store
        .set_envelope_delivered(&id, "task-797")
        .expect("delivered");
    let board = ui.board.blocking_read().clone();
    ui.view = View::Hosts;
    handle_key(&mut ui, &board, key(KeyCode::Char('M'), KeyModifiers::NONE)).unwrap();
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    match &ui.modal {
        Some(Modal::EnvelopeDetail { env, .. }) => {
            assert_eq!(env.reply, None, "opened before the reply");
        }
        other => panic!("the detail is open, got {other:?}"),
    }
    // The reply lands while you read — on the STORE (the companion's
    // own write; the board mirror may stay a tick behind).
    ui.store
        .set_envelope_replied(&id, "THE WAVE797 REPLY")
        .expect("replied");
    // One frame: the render pre-step refreshes the open detail from
    // the STORE (the snapshot is gone). The board may be a tick
    // behind — the read does not wait for the publish.
    let board = ui.board.blocking_read().clone();
    let backend = ratatui::backend::TestBackend::new(150, 44);
    let mut term = ratatui::Terminal::new(backend).unwrap();
    term.draw(|f| render(f, &board, &mut ui)).unwrap();
    let buf = term.backend().buffer();
    let frame: String = (0..44)
        .map(|y| (0..150).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        frame.contains("THE WAVE797 REPLY"),
        "the reply is in the open detail without esc+reopen:\n{frame}"
    );
    // `y` in the detail yanks the FRESH reply: 17 chars, not the
    // snapshot payload's 11 (the old code yanked what was there at
    // open — "the payload").
    handle_key(&mut ui, &board, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("copied 17 chars")),
        "the yank took the FRESH reply, not the snapshot: {:?}",
        ui.toasts.iter().map(|t| t.text.clone()).collect::<Vec<_>>()
    );
}

/// The detail serves the reader: `y` yanks the reply from WHERE you
/// read it (no esc detour to the list), and esc returns to the inbox
/// AT THE ROW the reader came from — not the top (the wave-67 claim
/// "cursor kept" was hardcoded 0; it is true for every row now).
#[test]
fn envelope_detail_yanks_and_esc_returns_to_the_row_you_came_from() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    // The store is the mail truth; the seeds ride its real arc and
    // the 5-ms pauses keep newest-first honest.
    let id_first = super::direct_mode_tests::seed_letter(
        &ui,
        "local",
        "first",
        "the payload",
        Some("REPLY ONE"),
    );
    super::direct_mode_tests::seed_letter(&ui, "kkk", "second", "the payload", Some("REPLY TWO"));
    let board = ui.board.blocking_read().clone();
    ui.view = View::Hosts;
    handle_key(&mut ui, &board, key(KeyCode::Char('M'), KeyModifiers::NONE)).unwrap();
    // Newest first: cursor 0 = "second". Move to the OLDER row (j)
    // and open ITS detail.
    handle_key(&mut ui, &board, key(KeyCode::Char('j'), KeyModifiers::NONE)).unwrap();
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    match &ui.modal {
        Some(Modal::EnvelopeDetail { env, .. }) => {
            assert_eq!(env.id, id_first, "the detail of the row under the cursor");
        }
        other => panic!("expected the detail, got {other:?}"),
    }
    // `y` yanks the reply from the detail (the toast is the receipt;
    // the OSC52 path is the list's, byte-proven in wave 35).
    handle_key(&mut ui, &board, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("copied") && t.text.contains("ctrl+v pastes")),
        "y yanks from the detail: {:?}",
        ui.toasts
    );
    // Esc returns to the inbox AT ROW 1 — the place, not the top.
    handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
    match &ui.modal {
        Some(Modal::Inbox { cursor, .. }) => {
            assert_eq!(*cursor, 1, "esc keeps the reader's place");
        }
        other => panic!("expected the inbox, got {other:?}"),
    }
    // ⏎ again: the same envelope's detail (the row under the cursor).
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    match &ui.modal {
        Some(Modal::EnvelopeDetail {
            env, row, query, ..
        }) => {
            assert_eq!(env.id, id_first);
            assert_eq!(*row, 1);
            assert!(query.is_empty(), "the filter rides along");
        }
        other => panic!("expected the detail, got {other:?}"),
    }
}

/// The letter reads whole (the wave-865 family contract): ←/→ slice
/// the wide lines, esc keeps the reader's place, and a FRESH open
/// starts at the head — both windows reset, a stale window from the
/// last letter must not eat the next one's head (the 862 contract).
/// Driven through the REAL handle_key.
#[test]
fn left_right_slice_the_letter_and_a_fresh_open_starts_at_the_head() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    super::direct_mode_tests::seed_letter(&ui, "local", "w865", "the payload", Some("REPLY"));
    let board = ui.board.blocking_read().clone();
    ui.view = View::Hosts;
    handle_key(&mut ui, &board, key(KeyCode::Char('M'), KeyModifiers::NONE)).unwrap();
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(
        matches!(ui.modal, Some(Modal::EnvelopeDetail { .. })),
        "the detail opens: {:?}",
        ui.modal
    );
    // → ×3 slice the letter (← saturation is the render's clamp, the
    // pure layer's own pin).
    for _ in 0..3 {
        handle_key(&mut ui, &board, key(KeyCode::Right, KeyModifiers::NONE)).unwrap();
    }
    match &ui.modal {
        Some(Modal::EnvelopeDetail { hx, .. }) => assert_eq!(*hx, 3, "→ slices"),
        other => panic!("expected the detail, got {other:?}"),
    }
    // Esc returns to the inbox; a FRESH open starts at the head —
    // the stale slice from the last letter must not eat the next
    // one's head (the 862 reset contract).
    handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
    assert!(
        matches!(ui.modal, Some(Modal::Inbox { .. })),
        "esc returns to the inbox: {:?}",
        ui.modal
    );
    handle_key(&mut ui, &board, key(KeyCode::Char('M'), KeyModifiers::NONE)).unwrap();
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    match &ui.modal {
        Some(Modal::EnvelopeDetail { scroll, hx, .. }) => {
            assert_eq!(*scroll, 0, "a fresh read starts at the head");
            assert_eq!(*hx, 0, "a fresh read is unsliced");
        }
        other => panic!("expected the detail, got {other:?}"),
    }
}

/// The form marks THE FOCUSED ROW on every row kind. Label styling
/// alone lost the driver twice (wave 73: `wake in no timer …` looked
/// identical focused and not — the typing went into the wrong field;
/// and the gate row, where ctrl+n lands, had NO focus signal at all).
/// One cursor language: `▏` rides the focused row, placeholder or not.
#[test]
fn the_form_marks_the_focused_row_even_when_empty() {
    let e = TextEditor::new("", true);
    let focused = form_line("wake", &e, true);
    assert!(
        focused.spans.iter().any(|s| s.content == "▏"),
        "the focused row shows the cursor"
    );
    let idle = form_line("wake", &e, false);
    assert!(
        !idle.spans.iter().any(|s| s.content == "▏"),
        "an idle row does not"
    );
    // The inline rows (verify-on/max-iter/wake-in/join/gate) and src
    // share the same helper — one language for the whole form.
    assert_eq!(cursor_mark(true).content, "▏");
    assert_eq!(cursor_mark(false).content, "");
}

/// An empty resume prompt must not silently no-op: the confirm modal
/// eats Enter and the operator waits forever (the wave-68 class —
/// honest toasts, the form stays). Live find of the dialogs dogfood.
/// The picker's rows are distinguishable: the AGE rides between the
/// provider and the title (the wave-78 live find — 85 untitled
/// sessions rendered as 85 identical "(без названия)" rows, nothing
/// to pick by). The live mark and the card's age format are one
/// language.
#[test]
fn dialog_picker_rows_carry_the_age() {
    use drover_core::remote_agents_shared::SessionMeta;
    let now = drover_core::now_ms();
    let mk = |id: &str, updated: u64| SessionMeta {
        provider: "opencode".into(),
        id: id.into(),
        title: "(без названия)".into(),
        updated,
        cwd: Some("/tmp".into()),
        resumable: true,
    };
    let sessions = vec![mk("s-fresh", now - 60_000), mk("s-old", now - 3_600_000)];
    let active = vec!["s-fresh".to_string()];
    let rows = dialog_picker_rows(
        &sessions,
        &active,
        0,
        &crate::text_editor::TextEditor::new("", false),
        false,
        now,
        crate::dialogs::DIALOGS_VISIBLE,
        "kkk",
    );
    assert_eq!(rows.len(), 4, "header + filter + 2 sessions");
    let fresh = rows[2]
        .spans
        .iter()
        .map(|s| s.content.as_ref())
        .collect::<String>();
    let old = rows[3]
        .spans
        .iter()
        .map(|s| s.content.as_ref())
        .collect::<String>();
    assert!(fresh.contains(" ● "), "the live session is marked: {fresh}");
    assert!(fresh.contains("1m"), "the fresh age rides: {fresh}");
    assert!(old.contains("1h"), "the old age differs: {old}");
    // The peer's raw untitled marker rides the wire, but the DISPLAY
    // speaks the console's word (wave 918, display-edge
    // normalization): the fixture's "(без названия)" renders as
    // "untitled" — the row never shows the peer's Russian literal.
    assert!(fresh.contains("untitled"), "the title rides: {fresh}");
    assert!(
        !fresh.contains("(без названия)"),
        "the peer's marker is the display's, not ours: {fresh}"
    );
    assert!(!old.contains(" ● "), "a non-live row is unmarked: {old}");
    // The window: 20 sessions, cursor 10 → rows around the cursor.
    let many: Vec<SessionMeta> = (0..20).map(|i| mk(&format!("s-{i}"), now)).collect();
    let rows = dialog_picker_rows(
        &many,
        &[],
        10,
        &crate::text_editor::TextEditor::new("", false),
        false,
        now,
        crate::dialogs::DIALOGS_VISIBLE,
        "kkk",
    );
    assert_eq!(
        rows.len(),
        17,
        "header + filter + the 14-row window + the counter"
    );
    assert!(
        rows.last()
            .unwrap()
            .spans
            .iter()
            .any(|s| s.content.contains("… 17 of 20")),
        "the tail counter names the position"
    );
    // Wave 641 (live find, G exposed it): at the END of the list the
    // unclamped `start + height` overshot — "… 131 of 125". The tail
    // counts what the window actually covers.
    let rows = dialog_picker_rows(
        &many,
        &[],
        19,
        &crate::text_editor::TextEditor::new("", false),
        false,
        now,
        crate::dialogs::DIALOGS_VISIBLE,
        "kkk",
    );
    assert!(
        rows.last()
            .unwrap()
            .spans
            .iter()
            .any(|s| s.content.contains("… 20 of 20")),
        "the tail clamps at the end: {:?}",
        rows.last().unwrap()
    );
}

/// The empty set names its CAUSE (the 864 class — the src picker's
/// `(no tasks match "")` sibling): an idle filter over a host whose
/// scan found no dialogs says the HOST has none; a typed query that
/// matches nothing keeps the match words.
#[test]
fn an_empty_dialog_set_on_an_idle_filter_blames_the_host_not_a_filter() {
    use drover_core::remote_agents_shared::SessionMeta;
    let now = drover_core::now_ms();
    let mk = |id: &str| SessionMeta {
        provider: "opencode".into(),
        id: id.into(),
        title: format!("session {id}"),
        updated: now,
        cwd: None,
        resumable: true,
    };
    let flat = |rows: &[ratatui::text::Line<'static>]| -> String {
        rows.iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    // No sessions, no filter: the HOST is the cause.
    let rows = dialog_picker_rows(
        &[],
        &[],
        0,
        &crate::text_editor::TextEditor::new("", false),
        false,
        now,
        crate::dialogs::DIALOGS_VISIBLE,
        "kkk",
    );
    let s = flat(&rows);
    assert!(
        s.contains("(no dialogs on this host yet)"),
        "the host's own emptiness speaks: {s}"
    );
    assert!(
        !s.contains("no dialogs match"),
        "no filter — no match words: {s}"
    );
    // A typed miss keeps the match words.
    let rows = dialog_picker_rows(
        &[mk("s1")],
        &[],
        0,
        &crate::text_editor::TextEditor::new("zzz", false),
        false,
        now,
        crate::dialogs::DIALOGS_VISIBLE,
        "kkk",
    );
    let s = flat(&rows);
    assert!(
        s.contains("(no dialogs match \"zzz\")"),
        "a real filter miss speaks the match words: {s}"
    );
}

/// The help is longer than its modal: F1 opens it, j/End scroll the
/// body (the transcript's windowing), esc still closes for real. The
/// scroll clamps at the render (the tail is reachable, the head at 0).
/// `x` is the STOP half of `s`: a queued envelope can be withdrawn
/// (the delivery stops, the row shows ✗ NOW), a terminal row refuses
/// honestly. On the real handler with the real store.
#[test]
fn inbox_x_withdraws_queued_and_refuses_terminal() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    // The rows live in the STORE (the withdraw's UPDATE target); the
    // board mirrors them for the view.
    let queued = ui
        .store
        .queue_envelope("ghost", "t", "p", "me")
        .expect("queued");
    let replied = ui
        .store
        .queue_envelope("ghost", "t2", "p2", "me")
        .expect("queued");
    // The reply is REAL (the store row carries it — the board only
    // mirrors; the 963 press reads the store's verdict). The border
    // (964): the seed walks the real arc — delivered first.
    ui.store
        .set_envelope_delivered(&replied.id, "task-answered")
        .unwrap();
    ui.store
        .set_envelope_replied(&replied.id, "an answer")
        .unwrap();
    {
        let mut b = ui.board.blocking_write();
        let mut replied_view = replied.clone();
        replied_view.state = "replied".into();
        replied_view.reply = Some("an answer".into());
        b.envelopes = vec![replied_view, queued.clone()];
    }
    let board = ui.board.blocking_read().clone();
    ui.view = View::Hosts;
    handle_key(&mut ui, &board, key(KeyCode::Char('M'), KeyModifiers::NONE)).unwrap();
    // Newest first: cursor 0 = the replied one — x refuses it (the
    // verdict stands: the answer rode home, a withdraw here would
    // erase the ✓ into a lying ✗).
    handle_key(&mut ui, &board, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("already answered — nothing to withdraw")),
        "an answered letter refuses honestly: {:?}",
        ui.toasts
    );
    let still = ui.store.envelopes().unwrap();
    assert!(
        still.iter().all(|e| e.state != "failed"),
        "nothing was withdrawn"
    );
    // j to the queued row: x withdraws it (the store + the snapshot row).
    handle_key(&mut ui, &board, key(KeyCode::Char('j'), KeyModifiers::NONE)).unwrap();
    handle_key(&mut ui, &board, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("withdrawn — the delivery stops")),
        "the queued row withdraws: {:?}",
        ui.toasts
    );
    let all = ui.store.envelopes().unwrap();
    let withdrawn = all.iter().find(|e| e.id == queued.id).expect("the row");
    assert_eq!(withdrawn.state, "failed");
    assert_eq!(
        withdrawn.reply.as_deref(),
        Some("withdrawn by operator"),
        "the WHY rides in the row"
    );
    // The snapshot row shows ✗ NOW (the modal's mail was patched).
    match &ui.modal {
        Some(Modal::Inbox { mail, .. }) => {
            let row = mail.iter().find(|m| m.id == queued.id).expect("the row");
            assert_eq!(row.state, "failed", "the ✗ shows immediately");
        }
        other => panic!("expected the inbox, got {other:?}"),
    }
    // The DELIVERED row is withdrawn harder: the flip happens in the
    // store and the toast names the cancelled task (the wire TaskCancel
    // mechanics are the wave-97-proven path, fired via cmd_bg here).
    let delivered = ui
        .store
        .queue_envelope("local", "t3", "p3", "me")
        .expect("queued");
    ui.store
        .set_envelope_delivered(&delivered.id, "task-running-9")
        .unwrap();
    {
        let mut b = ui.board.blocking_write();
        let mut view = delivered.clone();
        view.state = "delivered".into();
        view.task_id = Some("task-running-9".into());
        view.created_at = delivered.created_at + 5_000; // newest-first puts it at 0
        b.envelopes.insert(0, view);
    }
    // Re-open with a FRESH snapshot: the open modal's mail predates
    // the insert.
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
    handle_key(&mut ui, &board, key(KeyCode::Char('M'), KeyModifiers::NONE)).unwrap();
    // The cursor sits at 0 — the delivered row (newest) is under it.
    handle_key(&mut ui, &board, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
    // The cancel DETACHES (wave 745): the store flip was immediate, the
    // outcome words speak from the drain — wait for them.
    ui.drain_until_toast("withdrawn — task task-run");
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("withdrawn — task task-run")),
        "the delivered withdraw names the task: {:?}",
        ui.toasts
    );
    let all = ui.store.envelopes().unwrap();
    let gone = all.iter().find(|e| e.id == delivered.id).expect("the row");
    assert_eq!(
        gone.state, "failed",
        "the delivered row flipped — reply collection stops"
    );
    // BOTH withdraws are remembered as local truth (wave 743): the
    // board is a tick-cadence snapshot, so the per-frame refresh must keep the
    // ✗ on these rows until the board confirms — not clobber them
    // back onto the screen.
    assert!(
        ui.locally_failed_mail.contains(&queued.id)
            && ui.locally_failed_mail.contains(&delivered.id),
        "both flips are locally held: {:?}",
        ui.locally_failed_mail
    );
}

#[test]
fn inbox_refresh_keeps_the_withdrawn_rows_failed_until_the_board_agrees() {
    // The 743 shape at the refresh layer: after `x`, the next frames
    // read a STALE board (tick-cadence snapshot) — the row keeps the operator's
    // ✗, and the local id is spent once the board catches up.
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let env = ui.store.queue_envelope("local", "t743", "p", "me").unwrap();
    ui.store
        .set_envelope_delivered(&env.id, "task-743")
        .unwrap();
    ui.locally_failed_mail.push(env.id.clone());
    // The board is stale (still delivered).
    {
        let mut b = ui.board.blocking_write();
        let mut view = env.clone();
        view.state = "delivered".into();
        view.task_id = Some("task-743".into());
        b.envelopes = vec![view];
    }
    // The open modal's mail is the operator's view: the ✗ just patched.
    let mut mail = vec![{
        let mut v = env.clone();
        v.state = "failed".into();
        v.reply = Some("withdrawn — the task cancelled on the host".into());
        v
    }];
    let mut cursor = 0;
    let query = String::new();
    let board = ui.board.blocking_read().clone();
    crate::inbox::refresh(
        &mut mail,
        &mut cursor,
        &query,
        &board.envelopes,
        &board.envelopes,
        &mut ui.locally_failed_mail,
    );
    assert_eq!(mail[0].state, "failed", "the ✗ survives the stale board");
    // The reply text rides the BOARD copy, not the local flip — it
    // arrives when the board catches up (the ✗ mark and the toast are
    // the immediate truth).
    assert!(!ui.locally_failed_mail.is_empty(), "not confirmed yet");
    // The board catches up: the flip comes from the board now.
    {
        let mut b = ui.board.blocking_write();
        let mut view = env.clone();
        view.state = "failed".into();
        view.reply = Some("withdrawn — the task cancelled on the host".into());
        b.envelopes = vec![view];
    }
    let board = ui.board.blocking_read().clone();
    crate::inbox::refresh(
        &mut mail,
        &mut cursor,
        &query,
        &board.envelopes,
        &board.envelopes,
        &mut ui.locally_failed_mail,
    );
    assert_eq!(mail[0].state, "failed");
    assert!(ui.locally_failed_mail.is_empty(), "the id is spent");
}

#[test]
fn the_help_scrolls_and_esc_still_closes() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, key(KeyCode::F(1), KeyModifiers::NONE)).unwrap();
    let Some(Modal::Info { scroll, body, .. }) = &ui.modal else {
        panic!("F1 opens the help: {:?}", ui.modal)
    };
    assert_eq!(*scroll, 0);
    let lines = body.lines().count();
    assert!(lines > 20, "the help is long enough to need scrolling");
    // The const-geometry unit: the renderer publishes the popup's
    // inner height each frame (wave 868) — seed the full window the
    // standard terminal gets: INFO_VISIBLE body rows + the footer row.
    ui.modal_h = (crate::help::INFO_VISIBLE + 1) as u16;
    handle_key(&mut ui, &board, key(KeyCode::Char('j'), KeyModifiers::NONE)).unwrap();
    match &ui.modal {
        Some(Modal::Info { scroll, .. }) => assert_eq!(*scroll, 1, "j scrolls"),
        other => panic!("expected the help, got {other:?}"),
    }
    handle_key(&mut ui, &board, key(KeyCode::End, KeyModifiers::NONE)).unwrap();
    match &ui.modal {
        Some(Modal::Info { scroll, body, .. }) => {
            let max = body.lines().count().saturating_sub(18);
            assert_eq!(*scroll, max, "End reaches the tail");
        }
        other => panic!("expected the help, got {other:?}"),
    }
    handle_key(&mut ui, &board, key(KeyCode::Char('g'), KeyModifiers::NONE)).unwrap();
    match &ui.modal {
        Some(Modal::Info { scroll, .. }) => assert_eq!(*scroll, 0, "g is the top"),
        other => panic!("expected the help, got {other:?}"),
    }
    handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
    assert!(ui.modal.is_none(), "Esc closes the scrolled help");
}

#[test]
fn resume_form_refuses_an_empty_prompt_honestly() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let board = ui.board.blocking_read().clone();
    ui.modal = Some(Modal::ResumeForm {
        agent: "local".into(),
        agent_id: "aid".into(),
        provider: "opencode".into(),
        id: "ses-1".into(),
        title: "untitled".into(),
        prompt: TextEditor::new("", true),
    });
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("prompt is empty")),
        "the empty prompt is called out: {:?}",
        ui.toasts
    );
    assert!(
        matches!(ui.modal, Some(Modal::ResumeForm { .. })),
        "the form stays"
    );
    // A typed prompt submits (the form closes — the resume goes out).
    if let Some(Modal::ResumeForm { prompt, .. }) = ui.modal.as_mut() {
        *prompt = TextEditor::from("reply with RESUMEPROOF");
    }
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(ui.modal.is_none(), "a real prompt submits");
}

#[test]
fn submit_carries_the_verify_host_into_the_contract() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let board = ui.board.blocking_read().clone();
    let mut f = match arm_form("local") {
        Modal::ArmForm(f) => f,
        _ => unreachable!(),
    };
    f.field = 3; // the verify row
    ui.modal = Some(Modal::ArmForm(f));
    for ch in "test -f /tmp/marker".chars() {
        handle_key(&mut ui, &board, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
    }
    handle_key(&mut ui, &board, key(KeyCode::Tab, KeyModifiers::NONE)).unwrap();
    for ch in "kkk".chars() {
        handle_key(&mut ui, &board, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
    }
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    let wfs = ui.store.list().unwrap();
    let wf = wfs
        .first()
        .unwrap_or_else(|| panic!("Enter must insert a workflow"));
    let verify = wf.verify.clone().expect("the verify step recorded");
    assert_eq!(verify.agent, "kkk", "the verify host came from the row");
    assert_eq!(verify.command, "test -f /tmp/marker");
    assert_eq!(wf.dst_agent, "local", "dst untouched by verify-on");
}

#[test]
fn submit_with_malformed_src_toasts_a_warning_and_drops_only_the_bad_tokens() {
    // P3 #10-dobor guard: typing `web-1:a1 foo g3` and Entering must not
    // arm with a silently-truncated source list — the malformed tokens are
    // reported in a toast, only the well-formed ones reach the workflow.
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let board = ui.board.blocking_read().clone();
    let mut f = match arm_form("local") {
        Modal::ArmForm(f) => f,
        _ => unreachable!(),
    };
    f.field = 8; // the src row
    ui.modal = Some(Modal::ArmForm(f));
    for ch in "web-1:a1 stale-ref g3".chars() {
        handle_key(&mut ui, &board, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
    }
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    let wfs = ui.store.list().unwrap();
    let wf = wfs
        .first()
        .unwrap_or_else(|| panic!("Enter must insert a workflow"));
    assert_eq!(
        wf.sources,
        vec![drover_core::SourceRef {
            agent: "web-1".into(),
            task: "a1".into()
        }],
        "only well-formed agent:task sources reach the workflow"
    );
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("skipped malformed sources") && t.text.contains("g3")),
        "the dropped tokens are reported in a warning toast, not silently"
    );
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("armed")),
        "the workflow still arms"
    );
    assert!(ui.modal.is_none(), "Enter submits, form closes");
}
