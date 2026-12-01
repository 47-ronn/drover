//! The form modals' keys: ArmForm / ResumeForm / SearchForm / SendForm /
//! PaneForm / ModelForm / KeyForm — the field editors, the navigation,
//! and the submits. The P5 slices: the forms' interactivity lives apart
//! from the modal dispatch.

use crate::text_editor::TextEditor;
use crate::ui::{form3, shorten, toast, ArmFormData, Modal, Ui};
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drover_core::models::{self, AgentKind};
use drover_core::Workflow;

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

/// The arm form: the ten-field contract editor. Tab cycles, ctrl+n jumps
/// to the gate row, `p` opens the src picker, space toggles the
/// join/gate rows, Enter submits with the CLI-parity validation (the
/// max-iter/wake-in parse; the garbage stays in the form honestly).
pub(crate) fn arm_form_key(ui: &mut Ui, f: &mut ArmFormData, key: &KeyEvent) -> Result<()> {
    let code = key.code;
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let mut fld = f.field;
    let (mut nm, mut ds, mut pr, mut vf, mut vo, mut mi, mut wk, mut sr) = (
        std::mem::take(&mut f.name),
        std::mem::take(&mut f.dst),
        std::mem::take(&mut f.prompt),
        std::mem::take(&mut f.verify),
        std::mem::take(&mut f.verify_on),
        std::mem::take(&mut f.max_iter),
        std::mem::take(&mut f.wake_in),
        std::mem::take(&mut f.src),
    );
    let (mut ja, mut g) = (f.join_any, f.gate);
    // name · dst · prompt · verify · verify-on · max-iter · wake-in ·
    // src are TextEditors; join (7) and gate (9) toggle.
    let mut fields: [&mut TextEditor; 8] = [
        &mut nm, &mut ds, &mut pr, &mut vf, &mut vo, &mut mi, &mut wk, &mut sr,
    ];
    let n_fields = 10usize; // name · dst · prompt · verify · verify-on · max-iter · wake-in · join · src · gate
                            // ctrl+n: jump to the GATE row from anywhere — the submit-
                            // adjacent, always-actionable row. Wave 52's friction: counting
                            // Tabs across 9 fields.
    if ctrl && code == KeyCode::Char('n') {
        fld = 9;
    }
    match key.code {
        KeyCode::Down | KeyCode::Tab => fld = (fld + 1) % n_fields,
        KeyCode::Up | KeyCode::BackTab => fld = fld.saturating_sub(1),
        KeyCode::Char(' ') | KeyCode::Left | KeyCode::Right if fld == 7 => {
            ja = !ja;
        }
        KeyCode::Char(' ') if fld == 9 => {
            g = !g;
        }
        // P3 #10/37: the src row opens live tasks; Tab cycles hosts.
        KeyCode::Char('p') if fld == 8 => {
            let dst = ds.trim().to_string();
            if dst.is_empty() {
                toast(
                    ui,
                    "set dst first — pick sources from its tasks".into(),
                    true,
                );
            } else {
                crate::ui::open_src_picker(
                    ui,
                    ArmFormData {
                        field: fld,
                        name: nm,
                        dst: ds,
                        prompt: pr,
                        verify: vf,
                        verify_on: vo,
                        max_iter: mi,
                        wake_in: wk,
                        join_any: ja,
                        gate: g,
                        src: sr,
                    },
                    &dst,
                );
            }
            return Ok(());
        }
        KeyCode::Esc => {
            ui.modal = None;
            return Ok(());
        }
        KeyCode::Enter => {
            // CLI parity (`--max-iter`): the verify-loop budget;
            // empty = 1 (single pass). Garbage stays in the form.
            let mi_text = mi.to_string().trim().to_string();
            let max_iter = if mi_text.is_empty() {
                Some(1u32)
            } else {
                match mi_text.parse::<u32>() {
                    Ok(n) if n >= 1 => Some(n),
                    _ => {
                        toast(
                            ui,
                            "max iter: a number ≥ 1 (empty = single pass)".into(),
                            true,
                        );
                        return Ok(());
                    }
                }
            };
            // CLI parity (`--wake-in`): seconds until the deadline;
            // empty = no timer. Garbage stays in the form, honestly.
            let wake_secs = wk.to_string().trim().to_string();
            let wake_in = if wake_secs.is_empty() {
                Some(0u64)
            } else {
                match wake_secs.parse::<u64>() {
                    Ok(s) => Some(s),
                    Err(_) => {
                        toast(ui, "wake in: seconds (empty = no timer)".into(), true);
                        return Ok(());
                    }
                }
            };
            // submit — the src buffer becomes Workflow.sources.
            ui.modal = None;
            let src_text = sr.to_string();
            // P3 #10-dobor: don't drop malformed src tokens silently.
            let skipped = crate::src_picker::skipped_tokens(&src_text);
            let sources = crate::src_picker::parse_sources_text(&src_text);
            let wf = Workflow {
                id: uuid::Uuid::new_v4().to_string(),
                name: nm.trim().to_string(),
                sources,
                join: if ja {
                    drover_core::Join::Any
                } else {
                    drover_core::Join::All
                },
                dst_agent: ds.trim().to_string(),
                prompt: pr.trim().to_string(),
                verify: if vf.trim().is_empty() {
                    None
                } else {
                    Some(drover_core::VerifyStep {
                        // Empty verify-on = the dst host (the CLI's
                        // default too).
                        agent: if vo.trim().is_empty() {
                            ds.trim().to_string()
                        } else {
                            vo.trim().to_string()
                        },
                        command: vf.trim().to_string(),
                    })
                },
                max_iterations: max_iter.unwrap_or(1),
                require_gate: g,
                state: "armed".into(),
                iterations: 0,
                fired_task: None,
                note: None,
                created_at: drover_core::now_ms(),
                state_changed_at: drover_core::now_ms(),
                // The CLI's `--wake-in`: fire at now + seconds even
                // with the join unmet (0 → the next tick).
                wake_at: wake_in
                    .map(|s| drover_core::workflow::wake_deadline(drover_core::now_ms(), s)),
            };
            match ui.store.insert(&wf) {
                Ok(true) => {
                    toast(ui, format!("armed '{}'", wf.name), false);
                    if !skipped.is_empty() {
                        toast(
                            ui,
                            format!(
                                "skipped malformed sources: {} — use agent:task",
                                skipped.join(" ")
                            ),
                            true,
                        );
                    }
                    let _ = ui.wake.try_send(());
                }
                Ok(false) => toast(ui, "workflow id exists".into(), true),
                Err(e) => toast(ui, format!("arm: {e}"), true),
            }
            return Ok(());
        }
        KeyCode::Char(' ') => {
            // The join (7) and gate (9) rows have no editor: map
            // the field index onto the 8-slot editor array. The
            // unmapped rows (ctrl+n's gate jump) skip the editor
            // but still reconstruct below — the field change (the
            // jump itself) must survive the key.
            let ai = match fld {
                0..=6 => Some(fld),
                8 => Some(7),
                _ => None,
            };
            if let Some(ai) = ai {
                if let Some(b) = fields.get_mut(ai) {
                    b.insert(" ");
                }
            }
        }
        _ => {
            let ai = match fld {
                0..=6 => Some(fld),
                8 => Some(7),
                _ => None,
            };
            if let Some(ai) = ai {
                if let Some(b) = fields.get_mut(ai) {
                    b.handle_key(key);
                }
            }
        }
    }
    ui.modal = Some(Modal::ArmForm(ArmFormData {
        field: fld,
        name: nm,
        dst: ds,
        prompt: pr,
        verify: vf,
        verify_on: vo,
        max_iter: mi,
        wake_in: wk,
        join_any: ja,
        gate: g,
        src: sr,
    }));
    Ok(())
}

/// The start-a-pane form: the agent/name/cli fields; Enter starts the
/// pane on the host (PaneStart through the bounded cmd path).
pub(crate) fn pane_form_key(
    ui: &mut Ui,
    field: usize,
    agent: TextEditor,
    name: TextEditor,
    cli_idx: usize,
    key: &KeyEvent,
) -> Result<()> {
    let (mut f, mut a, mut n, mut ci) = (field, agent, name, cli_idx);
    let clis = crate::ui::detect_cli_templates(&drover_core::models::ReqCmd(&ui.req), a.trim());
    let mut fields: [&mut TextEditor; 2] = [&mut a, &mut n];
    let n_rows = 3usize; // agent, name, cli picker
    let mut action = None;
    match key.code {
        KeyCode::Down | KeyCode::Tab => f = (f + 1) % n_rows,
        KeyCode::Up | KeyCode::BackTab => f = f.saturating_sub(1),
        KeyCode::Left if f == 2 => {
            // previous offered CLI
            let pos = clis.iter().position(|&x| x == ci).unwrap_or(0);
            ci = clis[pos.saturating_sub(1)];
        }
        KeyCode::Right if f == 2 => {
            let pos = clis.iter().position(|&x| x == ci).unwrap_or(0);
            ci = *clis.get((pos + 1).min(clis.len() - 1)).unwrap_or(&0);
        }
        KeyCode::Char(' ') if f == 2 => {
            let pos = clis.iter().position(|&x| x == ci).unwrap_or(0);
            ci = *clis.get((pos + 1) % clis.len().max(1)).unwrap_or(&0);
        }
        KeyCode::Esc => {
            ui.modal = None;
        }
        KeyCode::Enter => {
            ui.modal = None;
            action = Some((a.trim().to_string(), n.trim().to_string(), ci));
        }
        _ => {
            if let Some(b) = fields.get_mut(f) {
                b.handle_key(key);
            }
        }
    }
    if let Some((agent_s, name_s, ci)) = action {
        // Default name = the CLI's name (typing one is optional).
        let name_s = if name_s.is_empty() {
            crate::ui::CLI_TEMPLATES
                .get(ci)
                .map(|(n, _)| n.to_string())
                .unwrap_or_else(|| "pane".into())
        } else {
            name_s
        };
        let command = crate::ui::CLI_TEMPLATES
            .get(ci)
            .map(|(_, c)| c.to_string())
            .unwrap_or_default();
        let cmd_opt = if command.is_empty() {
            None
        } else {
            Some(command)
        };
        match ui.cmd(
            &agent_s,
            drover_core::remote_agents_shared::Command::PaneStart {
                name: name_s.clone(),
                command: cmd_opt,
                cwd: None,
            },
        ) {
            Ok(_) => {
                toast(
                    ui,
                    format!(
                        "pane '{name_s}' ({}) on {agent_s}",
                        crate::ui::cli_label(ci)
                    ),
                    false,
                );
                ui.refresh_panes();
                ui.refresh_screen();
            }
            Err(e) => toast(ui, format!("start pane: {e}"), true),
        }
    } else if ui.modal.is_some() {
        ui.modal = Some(Modal::PaneForm {
            field: f,
            agent: a,
            name: n,
            cli_idx: ci,
        });
    }
    Ok(())
}

/// The model form (no live list on the host — free text): Enter writes
/// the model into the CLI's config, esc cancels, anything else types.
pub(crate) fn model_form_key(
    ui: &mut Ui,
    agent: String,
    kind: AgentKind,
    value: TextEditor,
    key: &KeyEvent,
) -> Result<()> {
    let mut v = value;
    match key.code {
        KeyCode::Esc => ui.modal = None,
        KeyCode::Enter => {
            ui.modal = None;
            let det = models::detect(&models::ReqCmd(&ui.req), &agent)
                .ok()
                .and_then(|l| l.into_iter().find(|d| d.kind == kind))
                .unwrap_or(models::Detected {
                    kind,
                    home: String::new(),
                });
            match models::set_model(&models::ReqCmd(&ui.req), &agent, &det, v.trim()) {
                Ok(()) => toast(ui, format!("{} model → {}", kind.as_str(), v.trim()), false),
                Err(e) => toast(ui, format!("set model: {e}"), true),
            }
        }
        _ => {
            v.handle_key(key);
            ui.modal = Some(Modal::ModelForm {
                agent,
                kind,
                value: v,
            });
        }
    }
    Ok(())
}

/// The api-key form: Enter writes the key for (agent, kind, provider) —
/// the toast shows the MASKED key, never the secret — esc cancels,
/// anything else types.
pub(crate) fn key_form_key(
    ui: &mut Ui,
    agent: String,
    kind: AgentKind,
    provider: String,
    value: TextEditor,
    key: &KeyEvent,
) -> Result<()> {
    let mut v = value;
    match key.code {
        KeyCode::Esc => ui.modal = None,
        KeyCode::Enter => {
            ui.modal = None;
            let det = models::detect(&models::ReqCmd(&ui.req), &agent)
                .ok()
                .and_then(|l| l.into_iter().find(|d| d.kind == kind))
                .unwrap_or(models::Detected {
                    kind,
                    home: String::new(),
                });
            match models::set_key(&models::ReqCmd(&ui.req), &agent, &det, v.trim(), &provider) {
                Ok(()) => toast(
                    ui,
                    format!(
                        "{} {} key → {}",
                        kind.as_str(),
                        provider,
                        models::mask_key(v.trim())
                    ),
                    false,
                ),
                Err(e) => toast(ui, format!("set key: {e}"), true),
            }
        }
        _ => {
            v.handle_key(key);
            ui.modal = Some(Modal::KeyForm {
                agent,
                kind,
                provider,
                value: v,
            });
        }
    }
    Ok(())
}
