//! Wave 802: the OPEN dialogs picker follows the board — the render
//! pre-step refreshes it every frame from the scan cache, and the
//! cursor rides its session id (a fresh dialog lands at index 0 on a
//! newest-first list; a row cursor would move onto the stranger).
//! Pinned through a REAL frame render, the 797/798 way.

use super::*;
use crate::ui::direct_mode_tests::ui_with_engine;
use drover_core::remote_agents_shared::SessionMeta;

fn ses(id: &str) -> SessionMeta {
    SessionMeta {
        provider: "opencode".into(),
        id: id.into(),
        title: format!("dialog {id}"),
        updated: 0,
        cwd: None,
        resumable: true,
    }
}

fn frame(ui: &mut Ui) -> String {
    let board = ui.board.blocking_read().clone();
    let backend = ratatui::backend::TestBackend::new(150, 44);
    let mut term = ratatui::Terminal::new(backend).unwrap();
    term.draw(|f| render(f, &board, ui)).unwrap();
    let buf = term.backend().buffer();
    (0..44)
        .map(|y| (0..150).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn the_open_picker_carries_a_new_scan_in_one_frame_and_the_cursor_rides() {
    let (mut ui, _cap) = ui_with_engine();
    // The scan the picker was opened on.
    ui.board.blocking_write().sessions.insert(
        "aid".into(),
        drover_core::board::HostSessions {
            list: vec![ses("old")],
            active: vec![],
        },
    );
    ui.modal = Some(Modal::DialogPicker {
        query: crate::text_editor::TextEditor::new("", false),
        typing: false,
        agent: "local".into(),
        agent_id: "aid".into(),
        sessions: vec![ses("old")],
        active: vec![],
        cursor: 0,
        win: 0,
    });
    // A workflow fired while you browse; the board's scan cache gains
    // the dialog (newest-first: index 0) and marks it live.
    ui.board.blocking_write().sessions.insert(
        "aid".into(),
        drover_core::board::HostSessions {
            list: vec![ses("new"), ses("old")],
            active: vec!["new".into()],
        },
    );
    // ONE frame, NO keys: the fresh dialog is IN the still-open picker…
    let f = frame(&mut ui);
    assert!(
        f.contains("dialog new"),
        "the fresh dialog lands in the open picker:\n{f}"
    );
    assert!(f.contains("●"), "the live mark rides the same scan:\n{f}");
    // …and the cursor RODE its session (the modal holds the re-aimed
    // index; ⏎ would resume `old`, not what row 0 became).
    match &ui.modal {
        Some(Modal::DialogPicker {
            sessions, cursor, ..
        }) => {
            assert_eq!(sessions[*cursor].id, "old", "the cursor rides its session");
            assert_eq!(sessions.len(), 2, "the refreshed list is held by the modal");
        }
        other => panic!("the picker stays open, got {other:?}"),
    }
}

/// The dst HOST picker follows the fleet in ONE frame, no keys
/// (wave 810 — the 802 class's last member): a host joining under
/// the open picker lands in it and the cursor rides its host's
/// NAME past the join.
#[test]
fn the_host_picker_follows_the_board_in_one_frame_and_the_cursor_rides() {
    let (mut ui, _cap) = ui_with_engine();
    let agent = |id: &str, name: &str| drover_core::AgentInfo {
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
        accepts_commands: true,
        connected_at: 0,
        connections: None,
        session_id: None,
        update_available: None,
    };
    {
        let mut b = ui.board.blocking_write();
        b.agents = vec![agent("k1", "kkk"), agent("l1", "local")];
    }
    let form = crate::ui::ArmFormData {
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
    };
    ui.modal = Some(Modal::HostPicker(crate::ui::HostPickerState {
        target: crate::ui::PickerTarget::Arm(form),
        hosts: vec!["kkk".into(), "local".into()],
        cursor: 1, // "local"
        query: TextEditor::new("", true),
        typing: false,
        win: 0,
    }));
    // "aaa" sorts ABOVE the cursor's host and joins while you browse.
    {
        let mut b = ui.board.blocking_write();
        b.agents = vec![agent("a1", "aaa"), agent("k1", "kkk"), agent("l1", "local")];
    }
    // ONE frame, NO keys: the joined host is IN the still-open
    // picker…
    let f = frame(&mut ui);
    assert!(f.contains(" aaa "), "the joined host lands:\n{f}");
    // …and the cursor RODE its host (the modal holds the re-aimed
    // index; ⏎ would pick `local`, not what row 1 became).
    match &ui.modal {
        Some(Modal::HostPicker(p)) => {
            assert_eq!(p.hosts[p.cursor], "local", "the cursor rides its host");
            assert_eq!(p.hosts.len(), 3, "the refreshed list is held by the modal");
        }
        other => panic!("the picker stays open, got {other:?}"),
    }
}

#[test]
fn an_unknown_agent_never_empties_the_open_picker() {
    // The modal's agent_id is NOT in the board (pruned/left) — the
    // snapshot stays; the reading surface never empties itself.
    let (mut ui, _cap) = ui_with_engine();
    ui.modal = Some(Modal::DialogPicker {
        query: crate::text_editor::TextEditor::new("", false),
        typing: false,
        agent: "local".into(),
        agent_id: "gone".into(),
        sessions: vec![ses("old")],
        active: vec![],
        cursor: 0,
        win: 0,
    });
    let f = frame(&mut ui);
    assert!(
        f.contains("dialog old"),
        "the snapshot survives an unknown agent:\n{f}"
    );
}

/// Wave 1426 (the live walk's find): the peer's resume leg derives the
/// command from the dialog's PROVIDER and ignores the `--local-runner`
/// override this console pinned — the form says so, but ONLY for its
/// own companion (by id): a foreign host merely named "local" reads
/// clean. Pinned through a REAL frame render, both arms (geometry +
/// paint) consume the same note.
#[test]
fn the_resume_form_speaks_the_runner_override_only_for_its_own_companion() {
    let (mut ui, _cap) = ui_with_engine();
    ui.companion_runner = Some(("cid-live".into(), "/tmp/opencode/fake-bin/opencode".into()));
    ui.modal = Some(Modal::ResumeForm {
        agent: "local".into(),
        agent_id: "cid-live".into(),
        provider: "opencode".into(),
        id: "s1".into(),
        title: "the dialog".into(),
        prompt: crate::text_editor::TextEditor::new("", true),
    });
    let f = frame(&mut ui);
    assert!(f.contains("opencode's own CLI"), "what will run:\n{f}");
    assert!(
        f.contains("runner override"),
        "what the override covers:\n{f}"
    );
    // A foreign host merely named "local" inherits nothing.
    if let Some(Modal::ResumeForm { agent_id, .. }) = ui.modal.as_mut() {
        *agent_id = "stranger".into();
    }
    let f = frame(&mut ui);
    assert!(!f.contains("runner override"), "no inheritance:\n{f}");
    assert!(
        f.contains("resume this dialog"),
        "the form itself stays:\n{f}"
    );
}
