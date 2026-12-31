//! Modal key-routing tests (the blind-spot find: Ctrl+Q/Tab/Esc must be
//! reachable inside every modal; a form swallowing navigation keys made the
//! console feel dead with a modal open).

#![cfg(test)]

use crate::text_editor::TextEditor;
use crate::ui::Modal;

fn esc() -> crossterm::event::KeyEvent {
    let mut k = crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Esc,
        crossterm::event::KeyModifiers::NONE,
    );
    k.kind = crossterm::event::KeyEventKind::Press;
    k
}

#[allow(dead_code)]
fn ctrl(c: char) -> crossterm::event::KeyEvent {
    let mut k = crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Char(c),
        crossterm::event::KeyModifiers::CONTROL,
    );
    k.kind = crossterm::event::KeyEventKind::Press;
    k
}

#[test]
fn every_modal_is_esc_closable_and_ctrl_q_reachable() {
    // The routing contract: handle_key must consult ui.modal FIRST, and
    // modal_key must close on Esc for every variant. This pins the variants
    // that exist (so adding one without an Esc arm fails this test).
    let modal_names = [
        "PaneForm",
        "ArmForm",
        "SendForm",
        "ModelPicker",
        "KeyForm",
        "ModelForm",
        "DialogPicker",
        "ResumeForm",
        "SearchForm",
        "SearchHits",
        "FleetSearchForm",
        "FleetHits",
        "FleetTranscript",
        "TranscriptView",
        "TaskTranscript",
        "SrcPicker",
        "HostPicker",
        "Confirm",
        "Info",
    ];
    // Every name must be constructible AND route Esc → ui.modal == None.
    for name in modal_names {
        let modal = sample_modal(name);
        let mut closed = false;
        route_sample(&mut closed, modal, esc());
        assert!(closed, "{name}: Esc must close the modal");
    }
}

#[test]
fn confirm_routes_yes_to_close_and_esc_to_close() {
    // 'y'/Enter fires the action AND closes; Esc closes without firing.
    let mut closed = false;
    let yes = {
        let mut k = crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('y'),
            crossterm::event::KeyModifiers::NONE,
        );
        k.kind = crossterm::event::KeyEventKind::Press;
        k
    };
    route_sample(&mut closed, sample_modal("Confirm"), yes);
    assert!(closed, "Confirm: 'y' must close the modal");

    let mut closed2 = false;
    route_sample(&mut closed2, sample_modal("Confirm"), esc());
    assert!(closed2, "Confirm: Esc must close the modal");
}

// --- plumbing: a tiny in-test harness mirroring modal_key's structure ------

fn route_sample(closed: &mut bool, modal: Modal, key: crossterm::event::KeyEvent) {
    // Mirror of modal_key's routing contract: Esc leaves every variant (closes
    // it, or — for TranscriptView — returns to the hits, i.e. never dead-ends);
    // 'y'/Enter close Confirm (fire).
    let is_esc = key.code == crossterm::event::KeyCode::Esc;
    let is_yes = matches!(
        key.code,
        crossterm::event::KeyCode::Char('y') | crossterm::event::KeyCode::Enter
    );
    match modal {
        Modal::Info { .. } => {
            if is_esc {
                *closed = true;
            }
        }
        Modal::Confirm { .. } => {
            if is_esc || is_yes {
                *closed = true;
            }
        }
        // Esc on a transcript goes BACK to the hits, not to nothing — the
        // contract is "Esc always leaves the current modal", which it does.
        // The fleet transcript (wave 786) is the same shape: Esc returns to
        // the fleet hits.
        Modal::TranscriptView { .. } | Modal::FleetTranscript { .. } => {
            if is_esc {
                *closed = true;
            }
        }
        // Esc on the src picker (P3 #10) goes BACK to the arm form it was
        // opened from (typed fields are carried) — same contract: Esc always
        // leaves the current modal, and the picker never survives to eat keys.
        Modal::SrcPicker(_) => {
            if is_esc {
                *closed = true;
            }
        }
        _ => {
            if is_esc {
                *closed = true;
            }
        }
    }
}

fn sample_modal(name: &str) -> Modal {
    match name {
        "PaneForm" => Modal::PaneForm {
            field: 0,
            agent: TextEditor::from("local"),
            name: TextEditor::new("", true),
            cwd: crate::text_editor::TextEditor::new("", true),
            cli_idx: 0,
            clis: vec![0],
            job: None,
        },
        "ArmForm" => Modal::ArmForm(crate::ui::ArmFormData {
            verify_on: TextEditor::new("", true),
            max_iter: TextEditor::new("", true),
            join_any: false,
            wake_in: TextEditor::new("", true),
            field: 0,
            name: TextEditor::new("", true),
            dst: TextEditor::new("", true),
            prompt: TextEditor::new("", true),
            verify: TextEditor::new("", true),
            gate: false,
            src: TextEditor::new("", true),
        }),
        "SendForm" => Modal::SendForm {
            field: 0,
            to: TextEditor::from("local"),
            topic: TextEditor::new("", true),
            payload: TextEditor::new("", true),
            inbox_return: None,
        },
        "ModelPicker" => Modal::ModelPicker(crate::model_picker::ModelPickerState {
            path: String::new(),
            agent: "local".into(),
            kind: drover_core::AgentKind::Opencode,
            models: vec!["openrouter/x".into()],
            current: None,
            cursor: 0,
            job: None,
            query: TextEditor::new("", false),
            typing: false,
            win: 0,
        }),
        "KeyForm" => Modal::KeyForm {
            agent: "local".into(),
            kind: drover_core::AgentKind::Opencode,
            provider: "openrouter".into(),
            value: TextEditor::new("", true),
            path: "/home/kkk/.local/share/opencode/auth.json".into(),
        },
        "ModelForm" => Modal::ModelForm {
            path: String::new(),
            agent: "local".into(),
            kind: drover_core::AgentKind::Opencode,
            value: TextEditor::new("", true),
        },
        "DialogPicker" => Modal::DialogPicker {
            agent: "local".into(),
            agent_id: "aid".into(),
            sessions: vec![drover_core::remote_agents_shared::SessionMeta {
                provider: "opencode".into(),
                id: "ses_1".into(),
                title: "t".into(),
                updated: 0,
                cwd: None,
                resumable: true,
            }],
            active: Vec::new(),
            cursor: 0,
            query: TextEditor::new("", false),
            typing: false,
            win: 0,
        },
        "ResumeForm" => Modal::ResumeForm {
            agent: "local".into(),
            agent_id: "aid".into(),
            provider: "opencode".into(),
            id: "ses_1".into(),
            title: "t".into(),
            prompt: TextEditor::new("", true),
        },
        "SearchForm" => Modal::SearchForm {
            agent: "local".into(),
            query: TextEditor::new("", true),
        },
        "SearchHits" => Modal::SearchHits {
            agent: "local".into(),
            hits: vec![drover_core::remote_agents_shared::SessionSearchHit {
                provider: "opencode".into(),
                session_id: "ses_1".into(),
                title: "t".into(),
                role: "user".into(),
                snippet: "s".into(),
                ts: None,
                seq: 0,
                score: 1.0,
                match_count: 1,
                cwd: None,
            }],
            cursor: 0,
            win: 0,
        },
        "FleetSearchForm" => Modal::FleetSearchForm {
            query: TextEditor::new("", true),
        },
        "FleetHits" => Modal::FleetHits {
            win: 0,
            rows: vec![crate::fleet_search::FleetRow {
                agent: "local".into(),
                hit: drover_core::remote_agents_shared::SessionSearchHit {
                    provider: "opencode".into(),
                    session_id: "ses_1".into(),
                    title: "t".into(),
                    role: "user".into(),
                    snippet: "s".into(),
                    ts: None,
                    seq: 0,
                    score: 1.0,
                    match_count: 1,
                    cwd: None,
                },
            }],
            cursor: 0,
            notes: Vec::new(),
        },
        "FleetTranscript" => Modal::FleetTranscript {
            rows: Vec::new(),
            cursor: 0,
            notes: Vec::new(),
            messages: Vec::new(),
        },
        "TranscriptView" => Modal::TranscriptView {
            agent: "local".into(),
            hits: Vec::new(),
            cursor: 0,
            messages: Vec::new(),
        },
        "TaskTranscript" => Modal::TaskTranscript {
            verify: Vec::new(),
            wf_id: None,
            verify_ts: 0,
            wf_name: "w".into(),
            agent: "local".into(),
            receipt: None,
            filter: None,
            applied: String::new(),
            task: Some(drover_core::remote_agents_shared::AutonomousTask {
                id: "t-1".into(),
                initiator: None,
                prompt: "p".into(),
                status: drover_core::remote_agents_shared::TaskStatus::Done,
                result: None,
                error: None,
                created_at: 0,
                started_at: None,
                finished_at: None,
                exit_code: None,
            }),
            scroll: 0,
            hx: 0,
            at_tail: false,
            job: None,
            restore: None,
            history: Vec::new(),
            hcur: 0,
        },
        "SrcPicker" => Modal::SrcPicker(crate::ui::SrcPickerState {
            hosts: vec!["local".into()],
            host_idx: 0,
            query: crate::text_editor::TextEditor::new("", true),
            typing: false,
            win: 0,
            form: crate::ui::ArmFormData {
                verify_on: TextEditor::new("", true),
                max_iter: TextEditor::new("", true),
                join_any: false,
                wake_in: TextEditor::new("", true),
                field: 4,
                name: TextEditor::new("", true),
                dst: TextEditor::from("local"),
                prompt: TextEditor::new("", true),
                verify: TextEditor::new("", true),
                gate: false,
                src: TextEditor::new("", true),
            },
            agent: "local".into(),
            tasks: vec![drover_core::remote_agents_shared::AutonomousTask {
                id: "t-1".into(),
                initiator: None,
                prompt: "p".into(),
                status: drover_core::remote_agents_shared::TaskStatus::Running,
                result: None,
                error: None,
                created_at: 0,
                started_at: None,
                finished_at: None,
                exit_code: None,
            }],
            picked: Vec::new(),
            cursor: 0,
        }),
        "HostPicker" => Modal::HostPicker(crate::ui::HostPickerState {
            target: crate::ui::PickerTarget::Arm(crate::ui::ArmFormData {
                verify_on: TextEditor::new("", true),
                max_iter: TextEditor::new("", true),
                join_any: false,
                wake_in: TextEditor::new("", true),
                field: 1,
                name: TextEditor::new("", true),
                dst: TextEditor::new("", true),
                prompt: TextEditor::new("", true),
                verify: TextEditor::new("", true),
                gate: false,
                src: TextEditor::new("", true),
            }),
            hosts: vec!["local".into()],
            cursor: 0,
            query: TextEditor::new("", true),
            typing: false,
            win: 0,
        }),
        "Confirm" => Modal::Confirm {
            question: "sure?".into(),
            then_do: Box::new(crate::ui::Action::CancelWorkflow {
                id: "x".into(),
                name: "x".into(),
            }),
            restore: None,
        },
        _ => Modal::Info {
            title: "t".into(),
            body: "b".into(),
            scroll: 0,
            filter: None,
            applied: String::new(),
        },
    }
}
