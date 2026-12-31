//! The form modals' keys: `ArmForm` / `ResumeForm` / `SearchForm` / `SendForm` /
//! `PaneForm` / `ModelForm` / `KeyForm` — the field editors, the navigation,
//! and the submits. The P5 slices: the forms' interactivity lives apart
//! from the modal dispatch.

use crate::text_editor::{viewport_slice, TextEditor};
use crate::ui::{
    cli_label, cursor_mark, form3, form_line, shorten, toast, ArmFormData, JobDone, Modal, Ui,
    CLI_TEMPLATES, PAL,
};
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drover_core::models::{self, AgentKind};
use drover_core::Workflow;
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};

/// One roster-words row (wave 1042): the engine's early words ON the
/// surface itself — the arm form's fields (1042) and the workflow
/// detail's contract lines (1043) — in the toast's own peach, a
/// snapshot warning, not the red NEEDS YOU (the workflow arms, the wire
/// judges; the display is honest about which is which). One sentence,
/// wrapped by the carrier's own geometry (form_height / the exact-line
/// slice) when it outgrows the width.
pub(crate) fn words_row(w: &str) -> Line<'static> {
    Line::from(Span::styled(format!("  ⚠ {w}"), Style::new().fg(PAL.peach)))
}

/// The wake-in row's hint (wave 1026, the 884-family: the old words sold
/// "fire at the deadline even unmet" while the SAME form carries a gate
/// row — for a gated arm the deadline parks for approval instead, it
/// never fires; the invariant: the deadline escapes the join, never the
/// human). One const so the pin rides the words the renderer speaks.
pub(crate) const WAKE_HINT: &str =
    "  deadline frees the join; a gate holds past it (CLI --wake-in)";

/// The resume form: the prompt to continue with. Enter submits (an
/// empty prompt refuses honestly — the wave-77 contract).
#[allow(clippy::too_many_arguments)] // the modal's full state
pub(crate) fn resume_form_key(
    ui: &mut Ui,
    agent: String,
    agent_id: String,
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
            // Detached (wave 747): the ask spawns, the answer speaks from
            // the drain with these very words. The resume truth (wave
            // 1010) rides the roster before the wire: an autonomous-off
            // host refuses here, not after the round trip.
            if let Err(e) = ui.resume_check(&agent) {
                toast(ui, format!("resume: {e}"), true);
                return Ok(());
            }
            let cmd = drover_core::remote_agents_shared::Command::SessionResume {
                provider: provider.clone(),
                id: id.clone(),
                prompt: p.trim().to_string(),
            };
            let host = agent.clone();
            crate::ui::spawn_wire_job(ui, agent.as_str(), cmd, move |outcome| JobDone::Resumed {
                agent: host,
                title,
                outcome,
            });
        }
        _ => {
            p.handle_key(key);
            ui.modal = Some(Modal::ResumeForm {
                agent,
                agent_id,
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
        KeyCode::Esc => {
            // Canceling the form cancels the WAIT: the ask is spent for
            // this surface (its answer lands in the drain and is dropped
            // — the form is gone), so a same-query re-open must ask
            // fresh, not inherit a stale wait (wave 1313).
            ui.search_pending = None;
            ui.modal = None;
        }
        KeyCode::Enter if q.trim().is_empty() => {
            // The family's empty-submit refusal (see the fleet twin below):
            // the advertised ⏎ speaks and keeps the form — silence was the
            // TextEditor eating the Enter whole.
            toast(
                ui,
                format!("query is empty — what should {agent} search for?"),
                true,
            );
            ui.modal = Some(Modal::SearchForm { agent, query: q });
        }
        KeyCode::Enter if !q.trim().is_empty() => {
            // The fleet-search refusal (the live 1312 find, its 1313
            // sibling): a second ⏎ on the same ask re-fired the host's
            // BM25 — the form's silence read as a lost key. The repeat
            // speaks; a CHANGED query is a new question and fires.
            if ui
                .search_pending
                .as_ref()
                .is_some_and(|(a, pq)| *a == agent && *pq == q.trim())
            {
                toast(
                    ui,
                    format!("already searching {agent} — the hits land here"),
                    true,
                );
                ui.modal = Some(Modal::SearchForm { agent, query: q });
                return Ok(());
            }
            // The host's own BM25 index answers — ranked, snippeted.
            // Detached (wave 747): the form STAYS with the query on
            // screen; the hits replace it in the drain — same host, same
            // query only (an edited query means a newer search is due).
            if let Err(e) = ui.send_only_check(&agent) {
                toast(ui, format!("search: {e}"), true);
                return Ok(());
            }
            let query = q.trim().to_string();
            ui.search_pending = Some((agent.clone(), query.clone()));
            let cmd = drover_core::remote_agents_shared::Command::SessionSearch {
                query: query.clone(),
                providers: Vec::new(),
                limit: Some(30),
            };
            let host = agent.clone();
            crate::ui::spawn_wire_job(ui, agent.as_str(), cmd, move |outcome| {
                JobDone::Searched {
                    agent: host,
                    query,
                    outcome: outcome.map(|res| match res {
                        drover_core::remote_agents_shared::CommandResult::SessionSearch {
                            hits,
                        } => hits,
                        // A host that answers without a list searched nothing
                        // (the old `Ok(_) => Vec::new()` — "no hits").
                        _ => Vec::new(),
                    }),
                }
            });
        }
        _ => {
            q.handle_key(key);
            ui.modal = Some(Modal::SearchForm { agent, query: q });
        }
    }
    Ok(())
}

/// The message form: to/topic/payload; Enter submits with the honest
/// validation (an empty payload would waste the agent's run). The payload
/// is a LETTER: ctrl+j breaks a line inside it (Enter still sends), and
/// the paste router feeds it verbatim — the spine carries multi-line
/// payload (envelope.rs) and the inbox detail rows it, so the form is not
/// the one surface that silently folds it (the wave-730 live find).
pub(crate) fn send_form_key(
    ui: &mut Ui,
    field: usize,
    mut t: TextEditor,
    mut tp: TextEditor,
    mut pl: TextEditor,
    inbox_return: Option<crate::inbox::InboxReturn>,
    key: &KeyEvent,
) -> Result<()> {
    let mut f = field;

    // ctrl+j in the payload: a line break INSIDE the letter. Intercepted
    // before form3 (whose Enter = submit; ctrl+j is unhandled by the
    // single-line editor). Anywhere else ctrl+j stays what it was.
    if f == 2 && key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('j') {
        pl.insert_verbatim("\n");
        ui.modal = Some(Modal::SendForm {
            field: f,
            to: t,
            topic: tp,
            payload: pl,
            inbox_return,
        });
        return Ok(());
    }

    let mut fields: [&mut TextEditor; 3] = [&mut t, &mut tp, &mut pl];
    // Wave 953 (the 807 rule completed): the `to` row sees the fleet —
    // ctrl+p picks the receiver from the command-capable roster (a
    // send-only peer runs nothing, so it is not a receiver — the same rule
    // the submit's 808 refusal speaks). The 807 trade rode plain `p` and
    // traded away TYPING: a receiver named `peach` could never be typed —
    // the first `p` opened the picker, the rest of the name dropped, and
    // Enter picked the stale highlight (a silent wrong recipient, live
    // repro wave 1415). The chord moves to ctrl+p: `p` is a typing char
    // and always types (the replace_on_type law holds on every row), the
    // picker keeps a chord that can never collide with a name.
    if f == 0 && key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('p') {
        crate::host_picker::open_host_picker(
            ui,
            crate::ui::PickerTarget::Send {
                to: t,
                topic: tp,
                payload: pl,
                inbox_return,
            },
        );
        return Ok(());
    }
    match form3(&mut f, &mut fields[..], key) {
        None => {
            // Esc backs out of the form. From the board it lands on the
            // view; from the inbox it returns the READER to their row —
            // the detail's esc contract (#39: the surface that armed the
            // form is a reading surface; the filter and the place ride
            // along, the mail re-derives live — the door's board read
            // seeds this frame's paint, the render pre-step reads the
            // store truth before anything paints).
            match inbox_return {
                Some(back) => {
                    // The mail is the STORE truth (the 963 rule on the
                    // read side); the board is only the read-error
                    // fallback.
                    let mail = crate::inbox::store_mail(
                        ui.store.envelopes(),
                        &ui.board.blocking_read().envelopes,
                    );
                    // The reader's ENVELOPE decides where the cursor
                    // lands (the 639 identity on the return doors): a
                    // letter that landed while the form was open shifted
                    // every row; the saved row is only the fallback.
                    let visible = crate::inbox::inbox_filtered(&mail, back.query.as_str());
                    let cursor = crate::inbox::cursor_for_return(&visible, &back);
                    ui.modal = Some(Modal::Inbox {
                        mail,
                        cursor,
                        query: back.query,
                        typing: false,
                    });
                }
                None => ui.modal = None,
            }
        }
        Some(()) if key.code == KeyCode::Enter => {
            // An empty payload would hand the agent an empty prompt
            // (a wasted run); an empty `to` would queue an
            // undeliverable envelope. Honest toasts, the form stays —
            // and the refusal LEADS BY THE HAND (wave 808): the caret
            // lands on the row that refused.
            let mut refused: Option<usize> = None;
            if t.trim().is_empty() {
                toast(ui, "to is empty — who receives this?".into(), true);
                refused = Some(0);
            } else if pl.trim().is_empty() {
                toast(ui, "payload is empty — nothing to send".into(), true);
                refused = Some(2);
            }
            let send_only: Option<String> = (!t.trim().is_empty())
                .then(|| ui.board.blocking_read())
                .and_then(|b| {
                    b.agents
                        .iter()
                        .find(|a| !a.accepts_commands && (a.name == t.trim() || a.id == t.trim()))
                        .map(|a| a.name.clone())
                });
            if let Some(host) = send_only {
                // The roster-provable impossibility, refused at the door
                // (the resume/steer doors' rule): the letter would sit
                // queued forever and the engine would knock it every
                // cooldown. Honest words, the caret leads back to `to`.
                toast(
                    ui,
                    format!("{host} is send-only (it runs nothing) — pick a receiver"),
                    true,
                );
                refused = Some(0);
            }
            if let Some(idx) = refused {
                f = idx;
                ui.modal = Some(Modal::SendForm {
                    field: f,
                    to: t,
                    topic: tp,
                    payload: pl,
                    inbox_return,
                });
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
                    // The submit already consults the roster (the send-only
                    // refusal above) — the same snapshot answers the
                    // UNKNOWN receiver: no agent by this name means the
                    // letter can only wait for a host that may never join.
                    // A snapshot warning, not a refusal (the 1041 law: the
                    // room is live, the host may join; `x` is the deadline)
                    // — but the words ride the SUBMIT toast, not a later
                    // retry note the operator must go find (live find,
                    // wave 1416: a typo'd `to` toasted plain success and
                    // the only truth sat in the inbox's ◐ row).
                    let known = ui
                        .board
                        .blocking_read()
                        .agents
                        .iter()
                        .any(|a| a.name == env.to_agent || a.id == env.to_agent);
                    if known {
                        toast(ui, format!("message → {}", env.to_agent), false);
                    } else {
                        toast(
                            ui,
                            format!(
                                "message → {} — no agent named '{}' in the roster; \
                                 the letter waits for it (x withdraws)",
                                env.to_agent, env.to_agent
                            ),
                            true,
                        );
                    }
                    let _ = ui.wake.try_send(());
                }
                Err(e) => toast(ui, format!("send: {e:#}"), true),
            }
            // The submit's tail returns the READER to their row (#39,
            // the mirror of the 838 arm): the verdict is on the toast,
            // the inbox re-derives live — the just-queued letter is in
            // the STORE already; the door's board read seeds this
            // frame's paint and the render pre-step (store truth, the
            // 963 rule) lands the letter before anything paints.
            if let Some(back) = inbox_return {
                // The submit's tail returns the READER to their
                // ENVELOPE (#39, the 639 identity): the letter just
                // queued — and any that landed while the form was open —
                // shift the rows; the id resolves through the shift, the
                // saved row is only the fallback. The mail is the STORE
                // truth (the 963 rule on the read side): the just-queued
                // letter is here the moment it exists, not on the next
                // publish.
                let mail = crate::inbox::store_mail(
                    ui.store.envelopes(),
                    &ui.board.blocking_read().envelopes,
                );
                let visible = crate::inbox::inbox_filtered(&mail, back.query.as_str());
                let cursor = crate::inbox::cursor_for_return(&visible, &back);
                ui.modal = Some(Modal::Inbox {
                    mail,
                    cursor,
                    query: back.query,
                    typing: false,
                });
            }
        }
        Some(()) => {
            ui.modal = Some(Modal::SendForm {
                field: f,
                to: t,
                topic: tp,
                payload: pl,
                inbox_return,
            });
        }
    }
    Ok(())
}

/// The arm form: the ten-field contract editor. Tab cycles, ctrl+n jumps
/// to the gate row, ctrl+p opens the src picker (from the src row) and
/// the host picker (from the dst row), space toggles the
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
        // Wave 807: the dst row sees the fleet — ctrl+p picks the host the
        // workflow runs on (command-capable peers only; a send-only peer
        // runs nothing and is not a destination). Plain `p` types (wave
        // 1415: the 807 trade traded away typing — a host named `peach`
        // could never be typed, the first `p` opened the picker and the
        // name dropped); the pick rides ctrl+p on every pickable row.
        KeyCode::Char('p') if ctrl && fld == 1 => {
            crate::host_picker::open_host_picker(
                ui,
                crate::ui::PickerTarget::Arm(ArmFormData {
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
                }),
            );
            return Ok(());
        }
        // P3 #10/37: the src row opens live tasks; Tab cycles hosts.
        // Wave 807: no more "set dst first" refusal — sources may live on
        // ANY command-capable host (Tab cycles them), so with an empty dst
        // the picker simply starts on the first one (the header names it);
        // the submit's spine check still refuses an empty contract with
        // words. Wave 1415: the pick rides ctrl+p — plain `p` types (an
        // agent named `pilot` was untypable under the old steal).
        KeyCode::Char('p') if ctrl && fld == 8 => {
            let dst = ds.trim().to_string();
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
            return Ok(());
        }
        // ctrl+j in the prompt: a line break INSIDE the prompt (the send
        // form's payload shape). An ARM INSIDE the match — never an early
        // return: the old early return mutated the modal's CLONE (the one
        // `modal_key` passed in) and returned before the re-store below,
        // so the break landed on a corpse and the advertised
        // "ctrl+j newline" was dead live while the pure pin — which holds
        // its own `f` — stayed green (the wave-1106 live find; the send
        // form's twin always re-stored and worked).
        KeyCode::Char('j') if ctrl && fld == 2 => {
            pr.insert_verbatim("\n");
        }
        KeyCode::Esc => {
            // Canceling the form cancels the WAIT (the 1313 law): the ask
            // is spent for this surface (its answer lands in the drain and
            // is dropped — the form is gone), so a re-open must ask fresh,
            // not inherit a stale wait (wave 1314).
            ui.src_pending = None;
            ui.modal = None;
            return Ok(());
        }
        KeyCode::Enter => {
            // The contract's SPINE first: a nameless or destination-less
            // workflow is a zombie the operator can only cancel (wave 143's
            // live find — the store carried a nameless parked row born from
            // a blind submit on a tiny terminal). Per-field, SendForm's
            // voice; the garbage stays in the form, honestly — and the
            // refusal LEADS BY THE HAND (wave 808): the caret lands on the
            // row that refused, not wherever the operator happened to stand
            // (ctrl+n on the gate + ⏎ used to refuse about the NAME from
            // the gate row, blind). The tail re-put carries the field.
            let mut refused: Option<usize> = None;
            for (label, text, idx) in [
                ("name", nm.to_string(), 0usize),
                ("dst", ds.to_string(), 1usize),
                ("prompt", pr.to_string(), 2usize),
            ] {
                if text.trim().is_empty() {
                    toast(
                        ui,
                        format!("{label} is empty — the contract needs it"),
                        true,
                    );
                    refused = Some(idx);
                    break;
                }
            }
            // CLI/DSL parity (`--verify-on without --verify` — the CLI
            // bails, the loader calls the file broken): a verify HOST
            // without a verify COMMAND is an orphan. The old submit
            // dropped it silently and armed without verify while both
            // siblings refused in words — the row answered to nothing.
            if refused.is_none() && vf.trim().is_empty() && !vo.trim().is_empty() {
                toast(
                    ui,
                    "verify on without verify — drop it or add verify".into(),
                    true,
                );
                refused = Some(4);
            }
            // CLI parity (`--max-iter`): the verify-loop budget;
            // empty = 1 (single pass). Garbage stays in the form.
            let mut max_iter: Option<u32> = Some(1);
            if refused.is_none() {
                let mi_text = mi.to_string().trim().to_string();
                if mi_text.is_empty() {
                    max_iter = Some(1);
                } else {
                    match mi_text.parse::<u32>() {
                        Ok(n) if n >= 1 => max_iter = Some(n),
                        _ => {
                            toast(
                                ui,
                                "max iter: a number ≥ 1 (empty = single pass)".into(),
                                true,
                            );
                            refused = Some(5);
                        }
                    }
                }
            }
            // CLI parity (`--wake-in`): seconds until the deadline;
            // empty = NO TIMER (the field's own placeholder says `no
            // timer`, and the CLI maps an absent --wake-in to None).
            // The old `Some(0)` armed a deadline of NOW: with sources
            // pending the wake loophole fired the join on the next tick —
            // the sources' completions silently ignored while the form
            // promised the join held (wave 958 live find). An explicit
            // `0` stays the operator's word (deadline = now).
            let mut wake_in: Option<u64> = None;
            if refused.is_none() {
                let wake_secs = wk.to_string().trim().to_string();
                if wake_secs.is_empty() {
                    wake_in = None;
                } else if let Ok(s) = wake_secs.parse::<u64>() {
                    wake_in = Some(s);
                } else {
                    toast(ui, "wake in: seconds (empty = no timer)".into(), true);
                    refused = Some(6);
                }
            }
            if let Some(idx) = refused {
                // The form stays; the caret lands on the row that refused.
                fld = idx;
            } else {
                // submit — the src buffer becomes Workflow.sources.
                ui.modal = None;
                // Submitting ends the form's context AND its wait (the
                // 1313 law at submit, wave 1316): the in-flight task list
                // is moot for this surface, and its late answer must
                // never land on a FRESH form (a re-open asks fresh).
                ui.src_pending = None;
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
                    fired_task_status: None,
                };
                match ui.store.insert(&wf) {
                    Ok(true) => {
                        // The name-ambiguity snapshot (wave 1418, the 1416
                        // class): the natural RE-ARM carries the same name —
                        // the receipt says so when older rows ride it, or
                        // every later verb-by-name greets the operator with
                        // "2 workflows named" as news (the 909 contract's
                        // saying leg reaches the arm door). A snapshot word,
                        // not a refusal: twins are legal, the newest serves.
                        let named = ui
                            .store
                            .list()
                            .map(|rows| rows.iter().filter(|w| w.name == wf.name).count())
                            .unwrap_or(1);
                        if named > 1 {
                            toast(
                                ui,
                                format!(
                                    "armed '{}' ({named} workflows named '{}' — the newest chosen)",
                                    wf.name, wf.name
                                ),
                                false,
                            );
                        } else {
                            toast(ui, format!("armed '{}'", wf.name), false);
                        }
                        // The roster's EARLY words (wave 1041): a PROVEN
                        // send-only dst or verifier says so HERE — before
                        // the wire burns a follow-up on a contract that
                        // cannot complete (the 1005/1007 gates refuse at
                        // the boundary). A snapshot warning, not a
                        // refusal: the workflow armed, the wire stays the
                        // judge (the roster may change before fire/verify).
                        for words in drover_core::engine::arm_roster_words(
                            &ui.agents(),
                            &wf.dst_agent,
                            wf.verify.as_ref(),
                        ) {
                            toast(ui, words, true);
                        }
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
                    Err(e) => toast(ui, format!("arm: {e:#}"), true),
                }
                return Ok(());
            }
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
/// pane on the host (the ask spawns — wave 747). The CLI list is CARRIED
/// (wave 822): the ctrl+p form opens with shell offered and the host's
/// probe lands from a worker (`JobDone::Clis`) — the form's keys, the
/// picker row's ←/→/space included, wait on NO wire (the probe used to
/// re-run on every keypress, a reply bound each).
#[allow(clippy::too_many_arguments)]
pub(crate) fn pane_form_key(
    ui: &mut Ui,
    field: usize,
    agent: TextEditor,
    name: TextEditor,
    cwd: TextEditor,
    cli_idx: usize,
    clis: Vec<usize>,
    job: Option<u64>,
    key: &KeyEvent,
) -> Result<()> {
    let (mut f, mut a, mut n, mut d, mut ci) = (field, agent, name, cwd, cli_idx);
    let mut fields: [&mut TextEditor; 3] = [&mut a, &mut n, &mut d];
    let n_rows = 4usize; // agent, name, cwd, cli picker
    let mut action = None;
    match key.code {
        KeyCode::Down | KeyCode::Tab => f = (f + 1) % n_rows,
        KeyCode::Up | KeyCode::BackTab => f = f.saturating_sub(1),
        KeyCode::Left if f == 3 => {
            // previous offered CLI
            let pos = clis.iter().position(|&x| x == ci).unwrap_or(0);
            ci = clis[pos.saturating_sub(1)];
        }
        KeyCode::Right if f == 3 => {
            let pos = clis.iter().position(|&x| x == ci).unwrap_or(0);
            ci = *clis.get((pos + 1).min(clis.len() - 1)).unwrap_or(&0);
        }
        KeyCode::Char(' ') if f == 3 => {
            let pos = clis.iter().position(|&x| x == ci).unwrap_or(0);
            ci = *clis.get((pos + 1) % clis.len().max(1)).unwrap_or(&0);
        }
        KeyCode::Esc => {
            ui.modal = None;
        }
        KeyCode::Enter => {
            // The family's empty-submit refusal — the LAST form to learn
            // it (model/key/send/arm/resume and both searches refuse
            // first): an empty `on agent` is provable HERE, no wire truth
            // needed. The press refuses in the form — words, the caret
            // lands on the row that refused — and no PaneStart rides the
            // relay to come back as a 5-s toast over a CLOSED form with
            // the operator's rows already gone (the live 1108 ctrl+p
            // hunt started exactly here).
            if a.trim().is_empty() {
                toast(ui, "on agent is empty — who hosts the pane?".into(), true);
                ui.modal = Some(Modal::PaneForm {
                    field: 0,
                    agent: a,
                    name: n,
                    cwd: d,
                    cli_idx: ci,
                    clis,
                    job,
                });
                return Ok(());
            }
            ui.modal = None;
            action = Some((
                a.trim().to_string(),
                n.trim().to_string(),
                d.trim().to_string(),
                ci,
            ));
        }
        _ => {
            if let Some(b) = fields.get_mut(f) {
                b.handle_key(key);
            }
        }
    }
    if let Some((agent_s, name_s, cwd_s, ci)) = action {
        // Default name = the CLI's name (typing one is optional).
        let name_s = if name_s.is_empty() {
            crate::ui::CLI_TEMPLATES
                .get(ci)
                .map_or_else(|| "pane".into(), |(n, _)| (*n).to_string())
        } else {
            name_s
        };
        let command = crate::ui::CLI_TEMPLATES
            .get(ci)
            .map(|(_, c)| (*c).to_string())
            .unwrap_or_default();
        let cmd_opt = if command.is_empty() {
            None
        } else {
            Some(command)
        };
        // Detached (wave 747): the ask spawns, the form is already closed,
        // and the answer speaks from the drain with these very words. The
        // started pane is aimed at when a pane list lands it — the strip
        // learns off-thread (a detached PaneList for THAT host).
        if let Err(e) = ui.send_only_check(&agent_s) {
            toast(ui, format!("start pane: {e:#}"), true);
            return Ok(());
        }
        let cmd = drover_core::remote_agents_shared::Command::PaneStart {
            name: name_s.clone(),
            command: cmd_opt,
            // Wave 1152: the pane starts where the work is. Empty rides
            // as None — the agent's default (the wire's optional field,
            // honored host-side by `tmux new-window -c`).
            cwd: if cwd_s.is_empty() { None } else { Some(cwd_s) },
        };
        let (host, pane_name) = (agent_s.clone(), name_s.clone());
        crate::ui::spawn_wire_job(ui, agent_s.as_str(), cmd, move |outcome| {
            JobDone::PaneStarted {
                agent: host,
                name: pane_name,
                cli: ci,
                outcome,
            }
        });
    } else if ui.modal.is_some() {
        ui.modal = Some(Modal::PaneForm {
            field: f,
            agent: a,
            name: n,
            cwd: d,
            cli_idx: ci,
            clis,
            job,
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
    path: String,
    key: &KeyEvent,
) -> Result<()> {
    let mut v = value;
    match key.code {
        KeyCode::Esc => ui.modal = None,
        KeyCode::Enter => {
            if v.trim().is_empty() {
                // The family's empty-submit refusal: the form refuses HERE
                // — words + the form stays — instead of closing and letting
                // the worker's boundary bail speak late. The core's
                // `model must not be empty` stays as the boundary (belt and
                // braces); this press never spawns the job at all.
                toast(ui, "model is empty — nothing to write".into(), true);
                ui.modal = Some(Modal::ModelForm {
                    agent,
                    kind,
                    value: v,
                    path,
                });
                return Ok(());
            }
            // Wave 822: the write is a wire read+write (detect + set_model)
            // — it used to ride ON the ⏎, the console parked up to two
            // reply bounds before the toast. The press re-guards send-only
            // instantly, spawns the job, closes; the drain speaks the
            // verb's words (the 747 tail).
            if let Err(e) = ui.send_only_check(&agent) {
                toast(ui, format!("models: {e:#}"), true);
                return Ok(());
            }
            ui.modal = None;
            let (tx, req, aid, k, model) = (
                ui.job_tx.clone(),
                ui.req.clone(),
                agent.clone(),
                kind,
                v.trim().to_string(),
            );
            std::thread::spawn(move || {
                let cmd = models::ReqCmd(&req);
                let det = models::detect(&cmd, &aid)
                    .ok()
                    .and_then(|l| l.into_iter().find(|d| d.kind == kind))
                    .unwrap_or(models::Detected {
                        kind,
                        home: String::new(),
                        config_root: String::new(),
                        data_root: String::new(),
                    });
                let outcome =
                    models::set_model(&cmd, &aid, &det, &model).map_err(|e| format!("{e:#}"));
                let _ = tx.send(JobDone::ModelSet {
                    kind: k,
                    model,
                    outcome,
                });
            });
        }
        _ => {
            v.handle_key(key);
            ui.modal = Some(Modal::ModelForm {
                agent,
                kind,
                value: v,
                path,
            });
        }
    }
    Ok(())
}

/// The api-key form: Enter writes the key for (agent, kind, provider) —
/// the toast shows the MASKED key, never the secret — esc cancels,
/// anything else types. `path` is the file the write touches: the form
/// renders it (the 1031 contract — the frame names WHERE before ⏎) and
/// every re-create carries it.
pub(crate) fn key_form_key(
    ui: &mut Ui,
    agent: String,
    kind: AgentKind,
    provider: String,
    value: TextEditor,
    path: String,
    key: &KeyEvent,
) -> Result<()> {
    let mut v = value;
    match key.code {
        KeyCode::Esc => ui.modal = None,
        KeyCode::Enter => {
            if v.trim().is_empty() {
                // The family's empty-submit refusal (the model twin above):
                // words + the form stays, and the EMPTY SECRET never rides
                // to the worker at all. The core's `key must not be empty`
                // stays as the boundary.
                toast(ui, "key is empty — nothing to write".into(), true);
                ui.modal = Some(Modal::KeyForm {
                    agent,
                    kind,
                    provider,
                    value: v,
                    path,
                });
                return Ok(());
            }
            // Wave 822: the write is a wire read+write (detect + set_key)
            // — the press re-guards send-only instantly, spawns the job,
            // closes; the drain speaks the MASKED key — the secret never
            // leaves the worker (it rides neither the job payload nor any
            // surface).
            if let Err(e) = ui.send_only_check(&agent) {
                toast(ui, format!("keys: {e:#}"), true);
                return Ok(());
            }
            ui.modal = None;
            let (tx, req, aid, k, provider, secret) = (
                ui.job_tx.clone(),
                ui.req.clone(),
                agent.clone(),
                kind,
                provider,
                v.trim().to_string(),
            );
            std::thread::spawn(move || {
                let cmd = models::ReqCmd(&req);
                let det = models::detect(&cmd, &aid)
                    .ok()
                    .and_then(|l| l.into_iter().find(|d| d.kind == kind))
                    .unwrap_or(models::Detected {
                        kind,
                        home: String::new(),
                        config_root: String::new(),
                        data_root: String::new(),
                    });
                let masked = models::mask_key(&secret);
                let outcome = models::set_key(&cmd, &aid, &det, &secret, &provider)
                    .map_err(|e| format!("{e:#}"));
                let _ = tx.send(JobDone::KeySet {
                    kind: k,
                    provider,
                    masked,
                    outcome,
                });
            });
        }
        _ => {
            v.handle_key(key);
            ui.modal = Some(Modal::KeyForm {
                agent,
                kind,
                provider,
                value: v,
                path,
            });
        }
    }
    Ok(())
}

// === the forms' renders ====================================================

/// The pane form's rows: the two text fields, the cli picker (ALL templates
/// labeled, the current marked — the ←/→ picker cycles the DETECTED
/// subset, rendered dim if absent) and the hint.
pub(crate) fn pane_form_rows(
    field: usize,
    agent: &TextEditor,
    name: &TextEditor,
    cwd: &TextEditor,
    cli_idx: usize,
) -> (&'static str, Vec<Line<'static>>, usize) {
    let all: Vec<String> = CLI_TEMPLATES
        .iter()
        .enumerate()
        .map(|(i, (n, _))| {
            let mark = if i == cli_idx { "◀" } else { " " };
            format!("{mark}{n}")
        })
        .collect();
    (
        " start a pane (wrap an agent) ",
        vec![
            form_line("on agent", agent, field == 0),
            form_line("name", name, field == 1),
            form_line("in dir", cwd, field == 2),
            Line::from(vec![
                Span::styled(
                    format!("{:<10}", "cli"),
                    if field == 3 {
                        Style::new().fg(PAL.accent).bold()
                    } else {
                        Style::new().fg(PAL.subtext)
                    },
                ),
                Span::styled(cli_label(cli_idx), Style::new().fg(PAL.accent)),
                Span::styled(
                    format!("   {} ←/→ pick (detected on this host)", all.join(" ")),
                    Style::new().fg(PAL.subtext),
                ),
            ]),
            Line::from(""),
            Line::from(Span::styled(
                "tab next · ⏎ start · esc cancel · name optional (defaults to the cli) · in dir optional (empty = the agent's default)",
                Style::new().fg(PAL.subtext),
            )),
        ],
        field,
    )
}

/// The arm form's rows: nine fields (name, dst, prompt, verify, verify-on,
/// max-iter, wake-in, join, src, gate) with the focused one accented —
/// plus the roster's EARLY words on the fields themselves (wave 1042, the
/// 1041 door): the form HOLDS the roster, so a contract that cannot
/// complete says so WHILE you fill, not only on the submit toast. The
/// words are the engine's own (the per-field halves), one peach row under
/// the field they warn about; a snapshot warning — the workflow arms, the
/// wire judges. `focus` counts the inserted word rows (the fold window's
/// scroll_to is a row index — wave 141's law).
pub(crate) fn arm_form_rows(
    f: &ArmFormData,
    roster: &[drover_core::AgentInfo],
    src_pending: Option<&str>,
) -> (&'static str, Vec<Line<'static>>, usize) {
    let ArmFormData {
        field,
        name,
        dst,
        prompt,
        verify,
        verify_on,
        max_iter,
        wake_in,
        join_any,
        src,
        gate,
    } = f;
    let src_focused = *field == 8;
    let src_style = if src_focused {
        Style::new().fg(PAL.accent).bold()
    } else {
        Style::new().fg(PAL.subtext)
    };
    let (src_vis, _) = src.viewport(26);
    let src_line = Line::from(vec![
        Span::styled("src     ", src_style),
        Span::styled(
            if src_vis.is_empty() {
                "none".to_string()
            } else {
                src_vis
            },
            Style::new().fg(PAL.text),
        ),
        cursor_mark(src_focused),
        Span::styled(
            "  (ctrl+p pick · type agent:task)",
            Style::new().fg(PAL.subtext),
        ),
    ]);
    let dst_focused = *field == 1;
    let (dst_vis, _) = dst.viewport(20);
    let dst_line = Line::from(vec![
        Span::styled(
            "dst     ",
            if dst_focused {
                Style::new().fg(PAL.accent).bold()
            } else {
                Style::new().fg(PAL.subtext)
            },
        ),
        Span::styled(
            if dst.trim().is_empty() {
                "(none yet)".to_string()
            } else {
                dst_vis
            },
            if dst_focused {
                Style::new().fg(PAL.text)
            } else {
                Style::new().fg(PAL.subtext)
            },
        ),
        cursor_mark(dst_focused),
        Span::styled(
            "  (ctrl+p pick host · type the name)",
            Style::new().fg(PAL.subtext),
        ),
    ]);
    // The roster's EARLY words on the FIELDS (wave 1042 — the 1041 door):
    // the same detector the submit toasts ride (the per-field halves),
    // the same peach. The verify step is the one the submit would build
    // (empty verify = no step; empty verify-on = the dst), so the form's
    // word is the submit's word, judged on what is FILLED.
    let dst_words = drover_core::engine::dst_roster_words(roster, dst.trim());
    // The src ask's waiting word (wave 1314, the 1312/1313 sibling): while
    // the start host's `task_list` is working the form used to sit idle-
    // looking — the operator read the silence as a lost key and pressed
    // `p` again, re-firing the ask. The state says itself, and only while
    // THIS form's ask is the outstanding one: the pending host must be
    // the start THIS form's dst computes right now (an edited dst is
    // another question's form — its word is not mine).
    let waiting = match (
        src_pending,
        crate::src_picker::src_start_host(roster, dst.trim()),
    ) {
        (Some(p), Some(s)) => p == s,
        _ => false,
    };
    let verify_step = if verify.trim().is_empty() {
        None
    } else {
        Some(drover_core::VerifyStep {
            agent: if verify_on.trim().is_empty() {
                dst.trim().to_string()
            } else {
                verify_on.trim().to_string()
            },
            command: verify.trim().to_string(),
        })
    };
    let verify_words =
        drover_core::engine::verify_roster_words(roster, dst.trim(), verify_step.as_ref());
    // The prompt is the one multi-line field (the send form's payload
    // shape): ONE ROW PER PROMPT LINE — the form shows the multi-line
    // truth it arms. A re-arm (R) prefills the contract's prompt
    // verbatim, so a CLI-born `--prompt 'a\nb'` keeps its rows through
    // the hand; ctrl+j inserts a line break here like in the letter.
    // The fold window (`viewport_slice`) keeps the cursor's line
    // visible; the other lines ride whole.
    let prompt_lines = payload_lines(prompt.as_str(), prompt.cursor());
    let mut rows = vec![form_line("name", name, *field == 0), dst_line];
    // The dst word sits UNDER its field (wave 1042): the marker rides
    // with the row it warns about, before any submit.
    if let Some(w) = &dst_words {
        rows.push(words_row(w));
    }
    // The prompt rows start after the inserted word row(s): the focus
    // math follows the RENDERED rows (the send form's law).
    let prompt_base = 2 + usize::from(dst_words.is_some());
    let mut focus = if *field == 2 {
        prompt_base
    } else {
        (*field).min(2)
    };
    for (i, (text, cur)) in prompt_lines.iter().enumerate() {
        let focused_line = *field == 2 && cur.is_some();
        let style = if focused_line {
            Style::new().fg(PAL.accent).bold()
        } else {
            Style::new().fg(PAL.subtext)
        };
        let label = if i == 0 { "prompt" } else { "" };
        let vis = match cur {
            Some(c) => viewport_slice(text, *c, 34).0,
            None => text.clone(),
        };
        if focused_line {
            focus = prompt_base + i;
        }
        rows.push(Line::from(vec![
            Span::styled(format!("{label:<10}"), style),
            Span::styled(vis, Style::new().fg(PAL.text)),
            cursor_mark(focused_line),
        ]));
    }
    let after_prompt = prompt_base + prompt_lines.len();
    // Fields after the prompt map onto the rendered rows: each prompt
    // line is a row, so verify..gate shift by the line count (the send
    // form's focus math). Fields PAST verify-on shift once more when the
    // verify word speaks (its row sits under the verify-on row).
    if *field >= 3 {
        focus = after_prompt + (*field - 3)
            + usize::from(*field >= 5 && verify_words.is_some())
            // The gate row shifts once under the waiting word (it sits
            // between the src and gate rows, the 1042 words-under-field
            // law).
            + usize::from(*field >= 9 && waiting);
    }
    rows.push(form_line("verify", verify, *field == 3));
    rows.push(Line::from(vec![
        Span::styled(
            format!("{:<10}", "verify on"),
            if *field == 4 {
                Style::new().fg(PAL.accent).bold()
            } else {
                Style::new().fg(PAL.subtext)
            },
        ),
        Span::styled(
            if verify_on.to_string().trim().is_empty() {
                "dst (default)".to_string()
            } else {
                verify_on.to_string()
            },
            Style::new().fg(PAL.text),
        ),
        cursor_mark(*field == 4),
        Span::styled(
            "  host the verify command runs on",
            Style::new().fg(PAL.subtext),
        ),
    ]));
    // The verify word sits under ITS field (wave 1042) — and only when
    // the dst did not speak: the fire refusal moots every later step
    // (the half's own rule, the composer's else-grammar).
    if let Some(w) = &verify_words {
        rows.push(words_row(w));
    }
    rows.push(Line::from(vec![
        Span::styled(
            format!("{:<10}", "max iter"),
            if *field == 5 {
                Style::new().fg(PAL.accent).bold()
            } else {
                Style::new().fg(PAL.subtext)
            },
        ),
        Span::styled(
            if max_iter.to_string().trim().is_empty() {
                "1 (single pass)".to_string()
            } else {
                max_iter.to_string().trim().to_string()
            },
            Style::new().fg(PAL.text),
        ),
        cursor_mark(*field == 5),
        Span::styled(
            "  verify-fail loop budget (CLI --max-iter)",
            Style::new().fg(PAL.subtext),
        ),
    ]));
    rows.push(Line::from(vec![
        Span::styled(
            format!("{:<10}", "wake in"),
            if *field == 6 {
                Style::new().fg(PAL.accent).bold()
            } else {
                Style::new().fg(PAL.subtext)
            },
        ),
        Span::styled(
            // The field paints WHAT YOU TYPED — verbatim, no unit suffix.
            // The old `format!("{}s", …)` glued a seconds-`s` onto ANY
            // content, so `q` read as `qs` and the caret rode after the
            // phantom letter: the display lied about the editor's own
            // value (the 153/154 honesty class; the sibling max-iter row
            // never decorated). The unit lives in the words that speak
            // the semantics — the refusal's "wake in: seconds" toast and
            // the CLI flag — not in the painted value.
            if wake_in.to_string().trim().is_empty() {
                "no timer".to_string()
            } else {
                wake_in.to_string()
            },
            Style::new().fg(PAL.text),
        ),
        cursor_mark(*field == 6),
        Span::styled(WAKE_HINT, Style::new().fg(PAL.subtext)),
    ]));
    rows.push(Line::from(vec![
        Span::styled(
            format!("{:<10}", "join"),
            if *field == 7 {
                Style::new().fg(PAL.accent).bold()
            } else {
                Style::new().fg(PAL.subtext)
            },
        ),
        Span::styled(
            if *join_any {
                "any — fire when the FIRST source completes"
            } else {
                "all — fire when EVERY source completes"
            },
            if *join_any {
                Style::new().fg(PAL.accent)
            } else {
                Style::new().fg(PAL.text)
            },
        ),
        cursor_mark(*field == 7),
        Span::styled(
            "  over the sources (space/←→ toggle)",
            Style::new().fg(PAL.subtext),
        ),
    ]));
    rows.push(src_line);
    // The waiting word rides UNDER its field (the 1042 law): one row,
    // only while this form's ask is the outstanding one — the clean
    // geometry when idle (the conditional-word pins hold it).
    if waiting {
        let host = src_pending.expect("waiting implies a pending host");
        rows.push(Line::from(Span::styled(
            format!("fetching tasks on {host} · the picker replaces this form"),
            Style::new().fg(PAL.accent),
        )));
    }
    rows.push(Line::from(vec![
        Span::styled(
            "gate    ",
            if *field == 9 {
                Style::new().fg(PAL.accent).bold()
            } else {
                Style::new().fg(PAL.subtext)
            },
        ),
        Span::styled(
            if *gate {
                "YES — parked for a human"
            } else {
                "no"
            },
            if *gate {
                Style::new().fg(PAL.accent)
            } else {
                Style::new().fg(PAL.text)
            },
        ),
        cursor_mark(*field == 9),
        Span::styled(
            "   (space toggles · ctrl+n jumps here)",
            Style::new().fg(PAL.subtext),
        ),
    ]));
    rows.push(Line::from(""));
    rows.push(Line::from(Span::styled(
        "tab next · ⏎ arm · ctrl+j newline · esc cancel",
        Style::new().fg(PAL.subtext),
    )));
    (" arm a workflow ", rows, focus)
}

/// One payload LINE for the form: (line text, line-local cursor when the
/// cursor lives on this line). The split is on `\n` — `insert_verbatim`
/// normalizes the `\r` family on the way in, so stored text never carries
/// a bare `\r`. Empty text = one empty line (the blank field must render).
pub(crate) fn payload_lines(text: &str, cursor: usize) -> Vec<(String, Option<usize>)> {
    let mut out: Vec<(String, Option<usize>)> = Vec::new();
    let mut base = 0usize;
    let mut rest = text;
    loop {
        match rest.find('\n') {
            Some(off) => {
                let end = base + off;
                let local = (cursor >= base && cursor <= end).then(|| cursor - base);
                out.push((rest[..off].to_string(), local));
                base = end + 1;
                rest = &rest[off + 1..];
            }
            None => {
                let end = base + rest.len();
                let local = (cursor >= base && cursor <= end).then(|| cursor - base);
                out.push((rest.to_string(), local));
                break;
            }
        }
    }
    out
}

/// The send form's rows: to/topic single-line, then the payload as ONE ROW
/// PER LETTER LINE — the form shows the multi-line truth it now writes
/// (the fold window keeps the cursor's line visible, `form_height` sizes
/// by the wrap math). The cursor's line windows line-locally (herdr's
/// viewport follow); the other lines ride whole.
pub(crate) fn send_form_rows(
    field: usize,
    to: &TextEditor,
    topic: &TextEditor,
    payload: &TextEditor,
) -> (&'static str, Vec<Line<'static>>, usize) {
    let lines = payload_lines(payload.as_str(), payload.cursor());
    // The `to` row hand-built (the dst row's 807 shape): the row carries
    // its own hint — ctrl+p picks the receiver from the fleet (wave 953;
    // the chord moved off plain `p` in wave 1415 — p types).
    let to_line = Line::from(vec![
        Span::styled(
            "to        ",
            if field == 0 {
                Style::new().fg(PAL.accent).bold()
            } else {
                Style::new().fg(PAL.subtext)
            },
        ),
        Span::styled(
            if to.trim().is_empty() {
                "(none yet)".to_string()
            } else {
                to.viewport(34).0
            },
            if field == 0 {
                Style::new().fg(PAL.text)
            } else {
                Style::new().fg(PAL.subtext)
            },
        ),
        cursor_mark(field == 0),
        Span::styled(
            "  (ctrl+p pick receiver · type the name)",
            Style::new().fg(PAL.subtext),
        ),
    ]);
    let mut rows = vec![to_line, form_line("topic", topic, field == 1)];
    let mut focus = field.min(1);
    for (i, (text, cur)) in lines.iter().enumerate() {
        let focused_line = field == 2 && cur.is_some();
        let style = if focused_line {
            Style::new().fg(PAL.accent).bold()
        } else {
            Style::new().fg(PAL.subtext)
        };
        let label = if i == 0 { "payload" } else { "" };
        let vis = match cur {
            Some(c) => viewport_slice(text, *c, 34).0,
            None => text.clone(),
        };
        if focused_line {
            focus = 2 + i;
        }
        rows.push(Line::from(vec![
            Span::styled(format!("{label:<10}"), style),
            Span::styled(vis, Style::new().fg(PAL.text)),
            cursor_mark(focused_line),
        ]));
    }
    rows.push(Line::from(""));
    rows.push(Line::from(Span::styled(
        "tab next · ⏎ send · ctrl+j newline · esc cancel",
        Style::new().fg(PAL.subtext),
    )));
    (" message a working agent ", rows, focus)
}

/// The model form's rows (no live list — free text): the kind header, the
/// WHERE line (the 1031 contract, when the kind keeps a model file) and
/// the focused editor.
pub(crate) fn model_form_rows(
    kind: &AgentKind,
    value: &TextEditor,
    path: &str,
) -> (&'static str, Vec<Line<'static>>, usize) {
    let mut rows = vec![Line::from(format!("{} model — ⏎ writes:", kind.as_str()))];
    // The WHERE line (the 1031 contract, the key form's twin): the frame
    // said only "writes the config" while the companion's isolated config
    // vs a shared data root is exactly the difference the operator needs
    // to see before ⏎.
    if !path.is_empty() {
        rows.push(Line::from(Span::styled(
            format!("writes → {path}"),
            Style::new().fg(PAL.subtext),
        )));
    }
    rows.push(Line::from(""));
    rows.push(form_line("", value, true));
    rows.push(Line::from(""));
    rows.push(Line::from(Span::styled(
        "esc cancel",
        Style::new().fg(PAL.subtext),
    )));
    let editor_row = if path.is_empty() { 2 } else { 3 }; // the editor row (the path line shifts it)
    (" set model ", rows, editor_row)
}

/// The api-key form's rows: the provider header, the focused editor and
/// the masked-storage hint.
///
/// The editor row renders BULLETS, one per character (wave 804): the hint
/// below it says "the key never renders in full" and used to LIE — the
/// raw text rode `form_line` and the whole secret sat on screen (and in
/// any capture) while typing. `mask_key`'s head+tail is a collapse-mask
/// for toasts/cards; a live editor needs a length-preserving mask so the
/// caret rides its real position. The chars never render; only their
/// count does.
pub(crate) fn key_form_rows(
    agent: &str,
    kind: &AgentKind,
    provider: &str,
    value: &TextEditor,
    path: &str,
) -> (&'static str, Vec<Line<'static>>, usize) {
    (
        " set api key ",
        vec![
            // The host's word rides the row (the 914 dictionary): the form
            // says WHOSE key it writes — a bare `opencode · provider …`
            // named nobody, and on a same-named fleet nobody is a lie.
            Line::from(format!(
                "{} on {agent} · provider {} — ⏎ writes:",
                kind.as_str(),
                provider
            )),
            // The file the write touches (wave 1031, the live find): the
            // frame said only "writes:" while the write landed in the
            // operator's own auth.json — the local companion shares
            // XDG_DATA_HOME with the operator by design (the
            // login-survival invariant). WHERE is part of the contract.
            Line::from(Span::styled(
                format!("writes → {path}"),
                Style::new().fg(PAL.subtext),
            )),
            Line::from(Span::styled(
                "providers on this host: openrouter / anthropic / … (auth.json slots)",
                Style::new().fg(PAL.subtext),
            )),
            Line::from(""),
            secret_line("", value, true),
            Line::from(Span::styled(
                "   (shown masked: the key never renders in full)",
                Style::new().fg(PAL.subtext),
            )),
            Line::from(""),
            Line::from(Span::styled("esc cancel", Style::new().fg(PAL.subtext))),
        ],
        4, // the editor row (the writes-path line shifted it down)
    )
}

/// The key editor's row: the viewport's characters replaced one-for-one
/// with bullets — length-preserving (the caret rides its real position),
/// secret-free (no character of the value ever reaches the frame).
pub(crate) fn secret_line(label: &str, value: &TextEditor, focused: bool) -> Line<'static> {
    let style = if focused {
        Style::new().fg(PAL.accent).bold()
    } else {
        Style::new().fg(PAL.subtext)
    };
    let (vis, _) = value.viewport(34);
    let masked: String = vis.chars().map(|_| '•').collect();
    Line::from(vec![
        Span::styled(format!("{label:<10}"), style),
        Span::styled(masked, Style::new().fg(PAL.text)),
        cursor_mark(focused),
    ])
}

/// The resume door's runner truth (the live-walk find, wave 1426): the
/// peer's resume leg derives the command from the dialog's PROVIDER
/// (`resume_runner` in remote-agent) and ignores the `[autonomous] runner`
/// this console pinned in the companion's config — an operator who
/// sandboxed dispatched tasks with `--local-runner` still runs the host's
/// real CLI from a resume. When the form's host IS this console's
/// companion (the pinned id — a foreign host merely named "local" inherits
/// nothing, the 909 law) and an override is set, the door says so BEFORE
/// the operator spends a token: two subtext rows, what will run and what
/// the override actually covers. `None` = no companion, no override, or a
/// foreign host — no surprise, no word (the conditional-word law).
pub(crate) fn resume_runner_note(
    companion: &Option<(String, String)>,
    agent_id: &str,
    provider: &str,
) -> Option<(String, String)> {
    let (cid, _) = companion.as_ref()?;
    if cid != agent_id {
        return None;
    }
    Some((
        format!("the resume runs {provider}'s own CLI —"),
        "this console's runner override covers autonomous tasks only".into(),
    ))
}

/// The resume form's rows: the dialog title, the focused prompt editor
/// and the resume hint. `runner_note` is the companion truth (see
/// [`resume_runner_note`]) — `None` keeps the clean geometry.
pub(crate) fn resume_form_rows(
    agent: &str,
    title: &str,
    prompt: &TextEditor,
    runner_note: Option<&(String, String)>,
) -> (&'static str, Vec<Line<'static>>, usize) {
    let mut rows = vec![
        Line::from(Span::styled(
            "continue in place, with full context:",
            Style::new().fg(PAL.subtext),
        )),
        Line::from(Span::styled(
            format!("  {}", shorten(crate::dialogs::display_title(title), 60)),
            Style::new().fg(PAL.text),
        )),
        Line::from(""),
        form_line("prompt", prompt, true),
    ];
    if let Some((runs, covers)) = runner_note {
        rows.push(Line::from(""));
        rows.push(Line::from(Span::styled(
            runs.clone(),
            Style::new().fg(PAL.accent),
        )));
        rows.push(Line::from(Span::styled(
            covers.clone(),
            Style::new().fg(PAL.subtext),
        )));
    }
    rows.push(Line::from(""));
    rows.push(Line::from(Span::styled(
        // The host's word, not a bare "the host" (the 914 dictionary):
        // the resume dispatches to a NAMED host — on a same-named
        // fleet the id-word is the honest one.
        format!("⏎ resumes on {agent} · esc cancel"),
        Style::new().fg(PAL.subtext),
    )));
    (
        " resume this dialog ",
        rows,
        3, // the editor row
    )
}

/// The search form's rows: the BM25 header and the focused query editor.
/// The host's word rides the header line (the 914 dictionary) — "the host"
/// named nobody; on a same-named fleet nobody is a lie.
pub(crate) fn search_form_rows(
    agent: &str,
    query: &TextEditor,
    pending: Option<&(String, String)>,
) -> (&'static str, Vec<Line<'static>>, usize) {
    // The waiting word (wave 1313, the 1312 sibling): the form used to
    // sit silent while the host's BM25 answered — the operator read the
    // silence as a lost keypress and re-fired the ask. It says itself,
    // and only while THIS form's ask is the outstanding one (the
    // conditional-word law — the clean geometry when idle).
    let waiting = pending.is_some_and(|(a, q)| a == agent && q == query.as_str());
    let mut rows = vec![
        Line::from(Span::styled(
            format!("BM25 over every dialog {agent} ever ran (its own index):"),
            Style::new().fg(PAL.subtext),
        )),
        Line::from(""),
        form_line("query", query, true),
    ];
    if waiting {
        rows.push(Line::from(Span::styled(
            format!("searching {agent} · the hits replace this form"),
            Style::new().fg(PAL.accent),
        )));
    }
    rows.push(Line::from(""));
    rows.push(Line::from(Span::styled(
        "⏎ searches · esc cancel",
        Style::new().fg(PAL.subtext),
    )));
    (
        " search history ",
        rows,
        // The editor row: +1 while the waiting word rides above it.
        usize::from(waiting) + 2,
    )
}

/// The FLEET search form's rows (wave 786): the same single editor — one
/// query, every drivable host's index.
pub(crate) fn fleet_search_form_rows(
    query: &TextEditor,
    pending: Option<&crate::ui::FleetPending>,
) -> (&'static str, Vec<Line<'static>>, usize) {
    let mut rows = vec![
        Line::from(Span::styled(
            "one query, every drivable host's own BM25 index:",
            Style::new().fg(PAL.subtext),
        )),
        Line::from(""),
        form_line("query", query, true),
    ];
    // The 747 contract gets a voice (the live 1312 find): while the
    // fan-out runs the form used to sit idle-looking — the operator read
    // the silence as a lost keypress and pressed ⏎ again, re-firing the
    // whole ask and throwing away the answers collected so far. The
    // state says itself: ONE row, only while answers are outstanding
    // (the clean geometry the conditional-word pins hold — settings'
    // BROKEN/STORE law).
    if let Some(p) = pending {
        if !p.ready() {
            rows.push(Line::from(Span::styled(
                format!(
                    "searching · {} of {} hosts answered · hits replace this form",
                    p.answers.len(),
                    p.asked.len()
                ),
                Style::new().fg(PAL.accent),
            )));
        }
    }
    rows.push(Line::from(""));
    rows.push(Line::from(Span::styled(
        "⏎ searches the fleet · esc cancel",
        Style::new().fg(PAL.subtext),
    )));
    (
        " search the whole fleet's history ",
        rows,
        2, // the editor row
    )
}

/// The fleet search form's keys: letters feed the query; Enter fans ONE
/// search out to every drivable host (detached — the form stays with the
/// query on screen, wave-747 contract; the merged hits replace it in the
/// drain). esc cancels.
pub(crate) fn fleet_search_form_key(ui: &mut Ui, mut q: TextEditor, key: &KeyEvent) -> Result<()> {
    match key.code {
        KeyCode::Esc => {
            ui.modal = None;
            ui.fleet_search = None;
        }
        KeyCode::Enter if q.trim().is_empty() => {
            // The family's empty-submit refusal (the 77/816 shape — resume
            // "prompt is empty", send "to is empty"): the advertised ⏎
            // never swallows — it speaks the words and KEEPS the form.
            toast(
                ui,
                "query is empty — what should the fleet search for?".into(),
                true,
            );
            ui.modal = Some(Modal::FleetSearchForm { query: q });
        }
        KeyCode::Enter if !q.trim().is_empty() => {
            // The fleet is already on it (the live 1312 find): a second
            // ⏎ on the same query used to re-fire the whole fan-out and
            // reset the pending — duplicate BM25 asks on every remote
            // host while the form's silence looked like a lost key. The
            // repeat speaks instead of re-asking; a CHANGED query is a
            // new question and fires (the drain drops the old pieces).
            if let Some(p) = ui.fleet_search.as_ref() {
                if p.query == q.trim() && !p.ready() {
                    toast(
                        ui,
                        format!(
                            "already searching — {} of {} hosts answered; the hits land here",
                            p.answers.len(),
                            p.asked.len()
                        ),
                        true,
                    );
                    ui.modal = Some(Modal::FleetSearchForm { query: q });
                    return Ok(());
                }
            }
            // One ask per DRIVABLE host, in roster order (the merge's
            // presentation order). A send-only peer keeps no index and is
            // skipped by the same accepts_commands truth every fleet verb
            // speaks — never asked, never missed.
            let asked: Vec<String> = ui
                .agents()
                .iter()
                .filter(|a| a.accepts_commands)
                .map(|a| a.name.clone())
                .collect();
            if asked.is_empty() {
                toast(ui, "no drivable hosts to search".into(), true);
                ui.modal = Some(Modal::FleetSearchForm { query: q });
                return Ok(());
            }
            let query = q.trim().to_string();
            ui.fleet_search = Some(crate::ui::FleetPending {
                query: query.clone(),
                asked: asked.clone(),
                answers: Vec::new(),
            });
            for agent in asked {
                let cmd = drover_core::remote_agents_shared::Command::SessionSearch {
                    query: query.clone(),
                    providers: Vec::new(),
                    limit: Some(30),
                };
                let host = agent.clone();
                let q2 = query.clone();
                crate::ui::spawn_wire_job(ui, &agent, cmd, move |outcome| {
                    crate::ui::JobDone::FleetPiece {
                        agent: host,
                        query: q2,
                        outcome: outcome.map(|res| match res {
                            drover_core::remote_agents_shared::CommandResult::SessionSearch {
                                hits,
                            } => hits,
                            // A host that answers without a list searched
                            // nothing (the per-host wrap's same honesty).
                            _ => Vec::new(),
                        }),
                    }
                });
            }
            // The form STAYS with the query on screen; the merged hits
            // replace it in the drain (wave-747 contract, fleet edition).
            ui.modal = Some(Modal::FleetSearchForm { query: q });
        }
        _ => {
            q.handle_key(key);
            ui.modal = Some(Modal::FleetSearchForm { query: q });
        }
    }
    Ok(())
}

// === the fold: windowing around the focused line (BACKLOG #18) ============

/// One line's DISPLAY height: the EXACT number of rows ratatui's
/// `Wrap` paints at `inner_w` (the widths-only WordWrapper port from
/// wave 873). Single source of truth for both the fold window and the
/// content-sized popup heights. The old div-ceil-by-width estimate
/// under-counted greedy word boundaries — a short prefix before a word
/// wider than the row holds its row alone (the live toast clipped its
/// fourth row on exactly this lie), and a popup sized by the estimate
/// sank its keys line below its own bottom border. The popup heights
/// ride the paint's own math now.
pub(crate) fn wrap_rows(line: &Line<'_>, inner_w: usize) -> usize {
    let flat = line
        .spans
        .iter()
        .map(|s| s.content.as_ref())
        .collect::<String>();
    crate::ui::wrapped_rows(&flat, inner_w)
}

/// A fixed-content popup's height for its OWN rows: every display row the
/// content wraps into, plus the two border rows — clamped to the area (the
/// wave-86 lesson, completed for the forms: a static height starves the
/// tail and the fold then hides real fields — the gate row of a gated
/// re-arm was invisible at the STANDARD 150×44). The pickers ride the same
/// math (`picker_popup` in ui.rs). On a terminal too short for the
/// content the fold (BACKLOG #18) keeps the focus visible.
pub(crate) fn form_height(rows: &[Line<'_>], inner_w: usize, area_h: u16) -> u16 {
    let needed: usize = rows.iter().map(|l| wrap_rows(l, inner_w)).sum();
    (needed as u16)
        .saturating_add(2)
        .min(area_h.saturating_sub(2))
        .max(4)
}

/// Window the rows around the FOCUSED line (BACKLOG #18): on a short
/// terminal the focus must stay visible, not sink below the fold. The
/// window is LAYOUT-AWARE: every line's display height is its wrap math
/// (`ceil(width / inner_width)`, min 1) — the rows are packed BACKWARD
/// from the focus until the budget is spent, then the rest goes forward.
/// `None` focus (pickers, info — they window themselves) passes through.
pub(crate) fn form_window<'a>(
    lines: Vec<Line<'a>>,
    scroll_to: Option<usize>,
    avail_rows: usize,
    inner_width: usize,
) -> Vec<Line<'a>> {
    let Some(focus) = scroll_to else {
        return lines;
    };
    if avail_rows == 0 || lines.is_empty() {
        return lines;
    }
    let rows_of = |l: &Line<'a>| -> usize { wrap_rows(l, inner_width) };
    let focus = focus.min(lines.len() - 1);
    // The focus row itself, then as many preceding as still fit.
    let mut used = rows_of(&lines[focus]);
    let mut first = focus;
    while first > 0 {
        let r = rows_of(&lines[first - 1]);
        if used + r > avail_rows {
            break;
        }
        used += r;
        first -= 1;
    }
    // The remaining budget goes to the lines AFTER the focus.
    let mut last = focus;
    while last + 1 < lines.len() {
        let r = rows_of(&lines[last + 1]);
        if used + r > avail_rows {
            break;
        }
        used += r;
        last += 1;
    }
    lines[first..=last].to_vec()
}

/// The form's VERBS line stays painted even when the fold window yields
/// content rows (the 647 rule on forms, wave 941's live find: at 60×16
/// the arm form cut `tab next · ⏎ arm · esc cancel` while the footer
/// below advertised a different esc — the way out was wordless). The
/// last row of every form is its verbs line; the window budgets for its
/// WRAPPED height and the line rides back on the tail when the fold cut
/// it. Everything fitting changes nothing; pickers (no focus) pass
/// through untouched.
pub(crate) fn windowed_with_verbs<'a>(
    lines: Vec<Line<'a>>,
    scroll_to: Option<usize>,
    avail_rows: usize,
    inner_width: usize,
) -> Vec<Line<'a>> {
    if scroll_to.is_none() || lines.is_empty() || avail_rows == 0 {
        return form_window(lines, scroll_to, avail_rows, inner_width);
    }
    let total = lines.len();
    let keys = lines.last().cloned();
    let keys_rows = keys
        .as_ref()
        .map(|l| wrap_rows(l, inner_width))
        .unwrap_or(1)
        .max(1);
    let mut windowed = form_window(
        lines,
        scroll_to,
        avail_rows.saturating_sub(keys_rows),
        inner_width,
    );
    if windowed.len() < total {
        if let Some(k) = keys {
            windowed.push(k);
        }
    }
    windowed
}

#[cfg(test)]
mod rows_tests {
    use super::*;

    fn spine(name: &str) -> ArmFormData {
        ArmFormData {
            field: 0,
            name: TextEditor::new(name, true),
            dst: TextEditor::new("local", true),
            prompt: TextEditor::new("p", true),
            verify: TextEditor::new("", true),
            verify_on: TextEditor::new("", true),
            max_iter: TextEditor::new("", true),
            wake_in: TextEditor::new("", true),
            join_any: false,
            gate: false,
            src: TextEditor::new("", true),
        }
    }

    /// Wave 1415 (the 807 trade's correction on the arm form): plain `p`
    /// is a letter on the dst/src rows — the old steal made a host named
    /// `peach` untypable (the first `p` opened the picker, the name
    /// dropped, Enter picked the stale highlight); ctrl+p opens the
    /// pickers.
    #[test]
    fn the_arm_form_p_types_and_ctrl_p_picks() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        {
            let capable = crate::ui::direct_mode_tests::agent("local");
            ui.board.blocking_write().agents = vec![capable];
        }
        // The dst row (field 1): plain `p` REPLACES the prefill (the
        // replace_on_type law holds where the old world picked instead).
        // The form's truth is ui.modal — arm_form_key re-stores there,
        // not into the passed struct (the taken editors ride the modal).
        let mut f = spine("w1415p");
        f.field = 1;
        arm_form_key(
            &mut ui,
            &mut f,
            &KeyEvent::new(KeyCode::Char('p'), KeyModifiers::NONE),
        )
        .expect("key");
        let mut f = match ui.modal.take() {
            Some(Modal::ArmForm(f)) => f,
            other => panic!("the form stays, got {other:?}"),
        };
        assert_eq!(f.dst.as_str(), "p", "the letter lands on the dst row");
        // ctrl+p on the dst row: the host picker opens over the live form.
        arm_form_key(
            &mut ui,
            &mut f,
            &KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL),
        )
        .expect("key");
        assert!(
            matches!(ui.modal, Some(Modal::HostPicker(_))),
            "ctrl+p picks the host, got {:?}",
            ui.modal
        );
        // The src row (field 8): plain `p` is a letter there too.
        ui.modal = None;
        let mut f = spine("w1415s");
        f.field = 8;
        arm_form_key(
            &mut ui,
            &mut f,
            &KeyEvent::new(KeyCode::Char('p'), KeyModifiers::NONE),
        )
        .expect("key");
        let f = match ui.modal.take() {
            Some(Modal::ArmForm(f)) => f,
            other => panic!("the form stays, got {other:?}"),
        };
        assert_eq!(f.src.as_str(), "p", "the letter lands on the src row");
        assert!(
            ui.src_pending.is_none() && ui.toasts.is_empty(),
            "a typed letter asks no host: {:?}",
            ui.toasts
        );
    }

    /// Wave 1041: the roster's EARLY words ride the arm receipt — a
    /// PROVEN send-only verifier says so AT the submit (before a
    /// follow-up burns on a contract that cannot complete; the live
    /// find spent a whole task learning what the roster knew), and the
    /// workflow STILL arms — a snapshot warning, not a refusal: the
    /// wire stays the judge. A capable roster arms silent.
    #[test]
    fn the_arm_receipt_carries_the_rosters_send_only_words() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        {
            let mut silent = crate::ui::direct_mode_tests::agent("gatekeeper");
            silent.accepts_commands = false;
            let capable = crate::ui::direct_mode_tests::agent("companion");
            ui.board.blocking_write().agents = vec![silent, capable];
        }
        let mut f = spine("w1041v");
        f.dst = TextEditor::new("companion", true);
        f.verify = TextEditor::new("echo ok", true);
        f.verify_on = TextEditor::new("gatekeeper", true);
        arm_form_key(
            &mut ui,
            &mut f,
            &KeyEvent::new(KeyCode::Enter, KeyModifiers::empty()),
        )
        .expect("submit");
        assert!(
            ui.toasts.iter().any(|t| {
                t.text().contains("gatekeeper is send-only")
                    && t.text().contains("the verify will refuse there")
            }),
            "the receipt carries the roster's words: {:?}",
            ui.toasts.iter().map(|t| t.text()).collect::<Vec<_>>()
        );
        // The warning is not a refusal: the row stands with its contract.
        let wf = ui
            .store
            .list()
            .expect("rows")
            .into_iter()
            .find(|w| w.name == "w1041v")
            .expect("the workflow armed anyway");
        assert_eq!(
            wf.verify.as_ref().map(|v| v.agent.as_str()),
            Some("gatekeeper"),
            "the wire judges at the verify, the arm keeps the word"
        );

        // A healthy contract on a capable roster: no lecture.
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.board.blocking_write().agents = vec![crate::ui::direct_mode_tests::agent("companion")];
        let mut f = spine("w1041c");
        f.dst = TextEditor::new("companion", true);
        f.verify = TextEditor::new("echo ok", true);
        f.verify_on = TextEditor::new("companion", true);
        arm_form_key(
            &mut ui,
            &mut f,
            &KeyEvent::new(KeyCode::Enter, KeyModifiers::empty()),
        )
        .expect("submit");
        assert!(
            ui.toasts.iter().all(|t| !t.text().contains("send-only")),
            "no words on a healthy contract: {:?}",
            ui.toasts.iter().map(|t| t.text()).collect::<Vec<_>>()
        );
    }

    /// Wave 1042 (the 1041 door): the roster's word rides the FIELD while
    /// you fill, not only the submit toast. The form holds the roster — a
    /// proven send-only dst grows a peach words row UNDER the dst row (the
    /// engine's own sentence, the toast's own carrier); a capable roster
    /// stays silent. A warning snapshot, not a refusal: the form still arms.
    #[test]
    fn the_arm_form_says_the_rosters_word_on_the_dst_field_while_filling() {
        let mut silent = crate::ui::direct_mode_tests::agent("gatekeeper");
        silent.accepts_commands = false;
        let capable = crate::ui::direct_mode_tests::agent("companion");
        let roster = vec![silent, capable.clone()];
        let capable_roster = vec![capable];

        let mut f = spine("w1042");
        f.field = 1; // standing on the dst row: the cursor bar rides it
        f.dst = TextEditor::new("gatekeeper", true);
        let (_, rows, focus) = arm_form_rows(&f, &roster, None);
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
        assert_eq!(
            painted[1],
            "dst     gatekeeper▏  (ctrl+p pick host · type the name)"
        );
        assert_eq!(focus, 1, "the dst row's focus survives the word row below");
        assert!(
            painted[2].contains("⚠")
                && painted[2].contains("gatekeeper is send-only (it runs nothing)")
                && painted[2].contains("the fire will refuse there"),
            "the word sits under the dst row: {}",
            painted[2]
        );
        // The word is a row of its own: the fields below shift by ONE
        // (word row at 2, prompt at 3, verify at 4) and the focus math
        // follows the rendered rows (field 3 = verify).
        assert!(painted[3].starts_with("prompt"), "{}", painted[3]);
        assert!(painted[4].starts_with("verify"), "{}", painted[4]);
        f.field = 3;
        let (_, _, focus) = arm_form_rows(&f, &roster, None);
        assert_eq!(focus, 4, "the verify row's focus counts the word row");

        // The same contract on a capable roster: silent, byte-stable.
        let (_, rows, focus) = arm_form_rows(&f, &capable_roster, None);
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
        assert!(
            painted.iter().all(|r| !r.contains("send-only")),
            "capable roster speaks nothing: {painted:?}"
        );
        assert_eq!(
            focus, 3,
            "no word row — field 3 lands on the verify row (index 3)"
        );
    }

    /// The verify word rides the VERIFY-ON field (the 1041 door named it):
    /// a proven send-only verifier on a capable dst grows its peach row
    /// under verify-on; fields past it shift once more, and the fold
    /// window's scroll_to (a ROW index — wave 141's law) still lands on
    /// the focused field.
    #[test]
    fn the_verify_word_rides_the_verify_on_row_and_the_focus_survives_the_rows() {
        let mut silent = crate::ui::direct_mode_tests::agent("gatekeeper");
        silent.accepts_commands = false;
        let capable = crate::ui::direct_mode_tests::agent("companion");
        let roster = vec![silent, capable];

        let mut f = spine("w1042v");
        f.dst = TextEditor::new("companion", true);
        f.verify = TextEditor::new("echo ok", true);
        f.verify_on = TextEditor::new("gatekeeper", true);
        let (_, rows, _) = arm_form_rows(&f, &roster, None);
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
        // The verify word is THE verify-on row's next row, with the advice.
        assert!(
            painted[5].contains("⚠")
                && painted[5].contains("gatekeeper is send-only")
                && painted[5].contains("the verify will refuse there")
                && painted[5].contains("pick a command-capable verifier"),
            "the word sits under verify-on: {}",
            painted[5]
        );
        assert!(painted[4].contains("verify on"), "{}", painted[4]);

        // Every field past the word row lands its focus on ITS OWN row.
        for (field, needle) in [(5usize, "max iter"), (6, "wake in"), (9, "gate")] {
            let mut g = spine("w1042v");
            g.dst = TextEditor::new("companion", true);
            g.verify = TextEditor::new("echo ok", true);
            g.verify_on = TextEditor::new("gatekeeper", true);
            g.field = field;
            let (_, rows, focus) = arm_form_rows(&g, &roster, None);
            assert!(
                rows[focus].to_string().contains(needle) && rows[focus].to_string().contains('▏'),
                "field {field} focuses its own row ({needle}): {}",
                rows[focus]
            );
        }

        // No verify command: no verify step, no word (the field's own
        // truth — the submit would build none either).
        let mut f = spine("w1042n");
        f.dst = TextEditor::new("companion", true);
        f.verify_on = TextEditor::new("gatekeeper", true);
        let (_, rows, _) = arm_form_rows(&f, &roster, None);
        assert!(
            rows.iter().all(|l| !l.to_string().contains("send-only")),
            "a verify-on name alone proves nothing: the wire judges"
        );
    }

    /// The dst word speaks ALONE on the rows too: a send-only dst mutes
    /// the verify word (its fire refusal makes every later step moot —
    /// one warning on the earliest impossibility, the composer's
    /// else-grammar lives in the field half).
    #[test]
    fn the_dst_word_mutes_the_verify_word_on_the_rows() {
        let mut silent = crate::ui::direct_mode_tests::agent("gatekeeper");
        silent.accepts_commands = false;
        let roster = vec![silent];
        let mut f = spine("w1042m");
        f.dst = TextEditor::new("gatekeeper", true);
        f.verify = TextEditor::new("echo ok", true);
        f.verify_on = TextEditor::new("gatekeeper", true);
        let (_, rows, _) = arm_form_rows(&f, &roster, None);
        let words: Vec<String> = rows
            .iter()
            .map(|l| l.to_string())
            .filter(|r| r.contains("send-only"))
            .collect();
        assert_eq!(words.len(), 1, "one word, not a lecture: {words:?}");
        assert!(
            words[0].contains("the fire will refuse there"),
            "{}",
            words[0]
        );
        assert!(
            !words[0].contains("the verify will refuse there"),
            "the moot step says nothing: {}",
            words[0]
        );
    }

    /// The form's submit maps an EMPTY wake to NO TIMER (the field's own
    /// placeholder says `no timer`, and the CLI maps an absent --wake-in
    /// to None). The old `Some(0)` armed a deadline of NOW: with sources
    /// pending the wake loophole fired the join on the next tick — the
    /// sources' completions silently ignored while the join row promised
    /// `fire when EVERY source completes` (wave 958 live find).
    #[test]
    fn the_arm_submit_maps_an_empty_wake_to_no_timer() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        let mut f = spine("w958w-none");
        arm_form_key(
            &mut ui,
            &mut f,
            &KeyEvent::new(KeyCode::Enter, KeyModifiers::empty()),
        )
        .expect("submit");
        let wf = ui
            .store
            .list()
            .expect("rows")
            .into_iter()
            .find(|w| w.name == "w958w-none")
            .expect("the armed row");
        assert!(
            wf.wake_at.is_none(),
            "empty wake = no timer, got {:?}",
            wf.wake_at
        );
    }

    /// The orphan verify-on refuses in words (the 1122 parity find):
    /// the submit used to DROP a verify host without a verify command
    /// and arm without verify, while both siblings refuse in words —
    /// the CLI bails (`--verify-on without --verify`), the loader calls
    /// the file broken. The form stays with the caret on the row that
    /// refused (808); the pair path still arms with the host landing in
    /// the step.
    #[test]
    fn the_arm_submit_refuses_an_orphan_verify_on_and_arms_the_pair() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        let mut f = spine("w1122-orphan");
        f.verify_on = TextEditor::from("web-2");
        arm_form_key(
            &mut ui,
            &mut f,
            &KeyEvent::new(KeyCode::Enter, KeyModifiers::empty()),
        )
        .expect("submit attempt");
        // The form STAYS, the caret leads to verify-on: nothing armed.
        match &ui.modal {
            Some(crate::ui::Modal::ArmForm(f)) => {
                assert_eq!(f.field, 4, "the caret lands on the verify-on row")
            }
            other => panic!("the form stays: {other:?}"),
        }
        assert!(
            ui.store.get("w1122-orphan").expect("read").is_none(),
            "the orphan never arms (bare_ui's db is shared — the row's own name judges)"
        );
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("verify on without verify")),
            "the refusal names the orphan: {:?}",
            ui.toasts.iter().map(|t| t.text()).collect::<Vec<_>>()
        );
        // The pair arms: verify + verify-on → the step carries the host
        // (the CLI's --verify-on parity).
        let mut ui = crate::ui::key_close_tests::bare_ui();
        let mut f = spine("w1122-pair");
        f.verify = TextEditor::from("cargo test");
        f.verify_on = TextEditor::from("web-2");
        arm_form_key(
            &mut ui,
            &mut f,
            &KeyEvent::new(KeyCode::Enter, KeyModifiers::empty()),
        )
        .expect("submit");
        let wf = ui
            .store
            .list()
            .expect("rows")
            .into_iter()
            .find(|w| w.name == "w1122-pair")
            .expect("the armed pair");
        let v = wf.verify.expect("the verify step");
        assert_eq!(v.agent, "web-2", "the verify-on host lands: {v:?}");
        assert_eq!(v.command, "cargo test");
    }

    /// The wake-in row paints the EDITOR'S VALUE — verbatim, no unit
    /// suffix. The old `format!("{}s", …)` glued a seconds-`s` onto any
    /// content, so a typed `q` read as `qs` and the caret rode after the
    /// phantom letter: the frame lied about the field's own value (the
    /// 153/154 honesty class, caught live in wave 1120 on the real
    /// form). Numeric, garbage and placeholder shapes all speak the
    /// truth; the unit stays in the words that teach semantics (the
    /// refusal's `wake in: seconds` toast, the CLI flag).
    #[test]
    fn the_wake_in_row_paints_the_typed_value_verbatim_never_a_unit_suffix() {
        let roster: Vec<drover_core::AgentInfo> = Vec::new();
        // Numeric content: `120` paints `120` — no `120s`.
        let mut f = spine("w1120-num");
        f.field = 6;
        f.wake_in = TextEditor::from("120");
        let (_, rows, _) = arm_form_rows(&f, &roster, None);
        let painted: String = rows[6].spans.iter().map(|s| s.content.clone()).collect();
        assert!(
            painted.contains("wake in   120"),
            "the number paints verbatim: {painted}"
        );
        assert!(!painted.contains("120s"), "no unit suffix: {painted}");
        // Garbage: `q` paints `q` — the display never invents letters.
        let mut f = spine("w1120-garbage");
        f.field = 6;
        f.wake_in = TextEditor::from("q");
        let (_, rows, _) = arm_form_rows(&f, &roster, None);
        let painted: String = rows[6].spans.iter().map(|s| s.content.clone()).collect();
        assert!(
            painted.contains("wake in   q▏"),
            "garbage paints verbatim with the caret after the real value: {painted}"
        );
        assert!(!painted.contains("qs"), "no phantom letter: {painted}");
        // Empty keeps the placeholder (the wave-73 focused-row contract).
        let mut f = spine("w1120-empty");
        f.field = 6;
        let (_, rows, _) = arm_form_rows(&f, &roster, None);
        let painted: String = rows[6].spans.iter().map(|s| s.content.clone()).collect();
        assert!(
            painted.contains("no timer▏"),
            "the placeholder keeps the caret: {painted}"
        );
    }

    /// The prompt is the one multi-line field: the rows render ONE ROW
    /// PER PROMPT LINE (the send form's payload shape) and the focus
    /// math follows the rendered rows, not the field count. The
    /// single-line world stays byte-stable: one prompt row, the old
    /// field→row mapping.
    #[test]
    fn the_arm_form_renders_a_multiline_prompt_row_per_line() {
        let mut f = spine("w976ml");
        f.prompt = crate::text_editor::TextEditor::new_verbatim("first\nsecond\nthird", true);
        // Standing ON the prompt row, the cursor at the end — on the
        // third line.
        f.field = 2;
        let (title, rows, focus) = arm_form_rows(&f, &[], None);
        assert_eq!(title, " arm a workflow ");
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
        let prompt_rows: Vec<usize> = painted
            .iter()
            .enumerate()
            .filter(|(_, r)| r.contains("first") || r.contains("second") || r.contains("third"))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(
            prompt_rows,
            vec![2, 3, 4],
            "three prompt lines → rows 2..4, right after name/dst: {painted:?}"
        );
        assert_eq!(focus, 4, "field 2 → the cursor's line: 2 + line 2");
        // A later field shifts by the line count: gate (field 9) sits on
        // the row after src, which rides after all three prompt lines.
        f.field = 9;
        let (_, _, focus) = arm_form_rows(&f, &[], None);
        assert_eq!(focus, 2 + 3 + 6, "gate = after_prompt + 6");
        // The single-line world is byte-stable: one prompt row, and the
        // gate lands where it always did.
        let mut one = spine("w976one");
        one.prompt = crate::text_editor::TextEditor::new("solo", true);
        let (rows_one, focus_one) = {
            let (_, r, f_) = arm_form_rows(&one, &[], None);
            (r.len(), f_)
        };
        f.field = 9;
        let (_, rows_multi_gate, _) = arm_form_rows(&f, &[], None);
        assert_eq!(
            rows_one + 2,
            rows_multi_gate.len(),
            "two extra prompt lines = two extra rows"
        );
        let mut one_gate = spine("w976one");
        one_gate.field = 9;
        let (_, _, old_gate_focus) = arm_form_rows(&one_gate, &[], None);
        assert_eq!(old_gate_focus, 9, "the single-line world: gate on row 9");
        assert_eq!(focus_one, 0, "field 0 focuses the name row");
    }

    /// ctrl+j in the prompt inserts a line break INSIDE the prompt (the
    /// send form's payload contract); the submit arms the multi-line
    /// prompt VERBATIM — the store row carries the rows the form showed.
    /// Drives the REAL modal round-trip (the wave-1106 fix): the
    /// handler's world is `ui.modal` — the caller's `f` is consumed by
    /// the re-store, and the old early-return copy would lose the break.
    #[test]
    fn ctrl_j_breaks_the_prompt_and_the_submit_arms_the_rows() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        let mut f = spine("w976nl");
        // A committed prefill (the 136 replace-on-first-key is the
        // editor's own contract, pinned there): insertions append.
        f.prompt = crate::text_editor::TextEditor::new_verbatim("p", false);
        f.field = 2;
        ui.modal = Some(Modal::ArmForm(f));
        let board = drover_core::board::shared();
        let board = board.blocking_read().clone();
        crate::ui::handle_key(
            &mut ui,
            &board,
            KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL),
        )
        .expect("ctrl+j");
        let Modal::ArmForm(broken) = ui.modal.clone().expect("the form is still open") else {
            panic!("the arm form is still the modal");
        };
        assert_eq!(
            broken.prompt.to_string(),
            "p\n",
            "the break lives in the editor"
        );
        // The tail types INTO the broken prompt (the next press lands in
        // the same editor the modal carries).
        crate::ui::handle_key(
            &mut ui,
            &board,
            KeyEvent::new(KeyCode::Char('t'), KeyModifiers::NONE),
        )
        .expect("type t");
        crate::ui::handle_key(
            &mut ui,
            &board,
            KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE),
        )
        .expect("type a");
        crate::ui::handle_key(
            &mut ui,
            &board,
            KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE),
        )
        .expect("type i");
        crate::ui::handle_key(
            &mut ui,
            &board,
            KeyEvent::new(KeyCode::Char('l'), KeyModifiers::NONE),
        )
        .expect("type l");
        let Modal::ArmForm(typed) = ui.modal.clone().expect("the form is still open") else {
            panic!("the arm form is still the modal");
        };
        assert_eq!(
            typed.prompt.to_string(),
            "p\ntail",
            "the rows the form shows"
        );
        crate::ui::handle_key(
            &mut ui,
            &board,
            KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        )
        .expect("submit");
        assert!(ui.modal.is_none(), "the submit closed the form");
        let wf = ui
            .store
            .list()
            .expect("rows")
            .into_iter()
            .find(|w| w.name == "w976nl")
            .expect("the armed row");
        assert_eq!(
            wf.prompt, "p\ntail",
            "the store row carries the rows the form showed"
        );
    }

    /// The break must survive the REAL modal round-trip: `handle_key`
    /// clones the modal out, the handler mutates its own copy, and only
    /// the tail's re-store carries it back into `ui.modal`. The old
    /// ctrl+j EARLY RETURN mutated the clone and returned — the pin above
    /// (which holds its own `f`) stayed green while the LIVE form lost
    /// every break: the row-per-line render had nothing to split, the two
    /// halves painted concatenated (the wave-1106 live find; the send
    /// form's twin always re-stored and worked). The guard drives
    /// `ui.modal` through the real entry and reads the modal back.
    #[test]
    fn the_modal_round_trip_carries_the_ctrl_j_break() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        let mut f = spine("w1106ml");
        f.field = 2;
        f.prompt = crate::text_editor::TextEditor::new_verbatim("one", false);
        ui.modal = Some(Modal::ArmForm(f));
        let board = drover_core::board::shared();
        let board = board.blocking_read().clone();
        crate::ui::handle_key(
            &mut ui,
            &board,
            KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL),
        )
        .expect("ctrl+j");
        let Modal::ArmForm(broken) = ui.modal.clone().expect("the form is still open") else {
            panic!("the arm form is still the modal");
        };
        assert_eq!(
            broken.prompt.to_string(),
            "one\n",
            "the break rode the re-store into the modal"
        );
        // The NEXT key lands in the same editor still carrying the break.
        crate::ui::handle_key(
            &mut ui,
            &board,
            KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE),
        )
        .expect("type");
        let Modal::ArmForm(typed) = ui.modal.clone().expect("the form is still open") else {
            panic!("the arm form is still the modal");
        };
        assert_eq!(
            typed.prompt.to_string(),
            "one\nx",
            "the editor keeps the break"
        );
        // And the submit arms the rows the form showed.
        crate::ui::handle_key(
            &mut ui,
            &board,
            KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        )
        .expect("submit");
        assert!(ui.modal.is_none(), "the submit closed the form");
        let wf = ui
            .store
            .list()
            .expect("rows")
            .into_iter()
            .find(|w| w.name == "w1106ml")
            .expect("the armed row");
        assert_eq!(
            wf.prompt, "one\nx",
            "the store carries the rows the form showed"
        );
    }

    /// An explicit wake keeps the operator's word: `90` = now + 90 s,
    /// `0` = deadline now (the loophole on purpose — the wake is the
    /// join's deadline, the §5 invariant).
    #[test]
    fn the_arm_submit_keeps_an_explicit_wake() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        let mut f = spine("w958w-90");
        f.wake_in = crate::text_editor::TextEditor::new("90", true);
        arm_form_key(
            &mut ui,
            &mut f,
            &KeyEvent::new(KeyCode::Enter, KeyModifiers::empty()),
        )
        .expect("submit");
        let now = drover_core::now_ms();
        let wf = ui
            .store
            .list()
            .expect("rows")
            .into_iter()
            .find(|w| w.name == "w958w-90")
            .expect("the armed row");
        let t = wf.wake_at.expect("the timer the operator typed");
        assert!(
            (now + 89_000..=now + 91_000).contains(&t),
            "90s → now+90s ±1s, got {t}"
        );
    }

    /// The send form's ⏎ pins the letter it writes (the arm submit's
    /// 958 lesson: a form's Enter is a contract boundary — the mapping
    /// to the store must be pinned on the inserted row, not trusted).
    /// to/payload carry verbatim, an empty topic defaults to `msg`.
    #[test]
    fn the_send_submit_writes_the_letter_it_promises() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        send_form_key(
            &mut ui,
            2,
            crate::text_editor::TextEditor::from("kkk"),
            crate::text_editor::TextEditor::default(),
            crate::text_editor::TextEditor::from("the letter the form promised"),
            None,
            &KeyEvent::new(KeyCode::Enter, KeyModifiers::empty()),
        )
        .expect("submit");
        let mail = ui.store.envelopes().expect("rows");
        let e = mail
            .iter()
            .find(|e| e.to_agent == "kkk")
            .expect("the queued letter");
        assert_eq!(e.topic, "msg", "an empty topic defaults honestly");
        assert_eq!(e.payload, "the letter the form promised");
    }

    /// Wave 1416 (live find): the submit consults the roster it already
    /// reads (the send-only refusal) about the UNKNOWN receiver too —
    /// a typo'd `to` used to toast plain success and the only truth sat
    /// in the inbox's ◐ row. A snapshot warning, not a refusal (the 1041
    /// law: the room is live, the host may join; `x` is the deadline).
    #[test]
    fn the_submit_names_an_unknown_receiver() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        send_form_key(
            &mut ui,
            2,
            crate::text_editor::TextEditor::from("peach-host"),
            crate::text_editor::TextEditor::default(),
            crate::text_editor::TextEditor::from("body"),
            None,
            &KeyEvent::new(KeyCode::Enter, KeyModifiers::empty()),
        )
        .expect("submit");
        assert!(
            ui.toasts.iter().any(|t| {
                t.text().contains("message → peach-host")
                    && t.text()
                        .contains("no agent named 'peach-host' in the roster")
                    && t.text().contains("x withdraws")
            }),
            "the unknown receiver speaks at the door: {:?}",
            ui.toasts
        );
        // The letter still queues (the room may gain the host later —
        // the engine knocks every cooldown; `x` is the deadline).
        let mail = ui.store.envelopes().expect("rows");
        assert!(
            mail.iter()
                .any(|e| e.to_agent == "peach-host" && e.state == "queued"),
            "the letter waits in the store"
        );
    }

    /// A receiver the roster KNOWS keeps the quiet success word — the
    /// warning is the roster-miss's own, never a constant suspicion.
    #[test]
    fn the_submit_stays_quiet_for_a_known_receiver() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        {
            let a = crate::ui::direct_mode_tests::agent("local");
            ui.board.blocking_write().agents = vec![a];
        }
        send_form_key(
            &mut ui,
            2,
            crate::text_editor::TextEditor::from("local"),
            crate::text_editor::TextEditor::default(),
            crate::text_editor::TextEditor::from("body"),
            None,
            &KeyEvent::new(KeyCode::Enter, KeyModifiers::empty()),
        )
        .expect("submit");
        assert!(
            ui.toasts.iter().any(|t| t.text() == "message → local"),
            "the quiet verdict: {:?}",
            ui.toasts
        );
        assert!(
            !ui.toasts
                .iter()
                .any(|t| t.text().contains("no agent named")),
            "a known receiver earns no suspicion: {:?}",
            ui.toasts
        );
    }

    /// Wave 1418 (the 1416 class on the arm door): the natural RE-ARM
    /// carries the same name — the receipt says so when older rows ride
    /// it, or every later verb-by-name greets the operator with "2
    /// workflows named" as news (the 909 contract's saying leg). Twins
    /// stay legal: a snapshot word, not a refusal.
    #[test]
    fn the_arm_receipt_names_a_twin_name() {
        // An ISOLATED store: the shared drover-keys.db survives runs and
        // parallel siblings — a pre-existing w1417 there would flip the
        // first receipt into a twin before this test typed anything.
        let db = std::env::temp_dir().join(format!(
            "drover-twin-{}-{}.db",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0)
        ));
        let mut ui = crate::ui::key_close_tests::bare_ui_at(db.clone());
        // Arm once: the unique-name receipt stays plain.
        let mut f = spine("w1417");
        arm_form_key(
            &mut ui,
            &mut f,
            &KeyEvent::new(KeyCode::Enter, KeyModifiers::empty()),
        )
        .expect("submit");
        assert!(
            ui.toasts.iter().any(|t| t.text() == "armed 'w1417'"),
            "the unique-name receipt: {:?}",
            ui.toasts
        );
        // Submit again with the SAME name (the re-arm shape): the
        // receipt names the twins and the way the verbs resolve them.
        let mut f = spine("w1417");
        arm_form_key(
            &mut ui,
            &mut f,
            &KeyEvent::new(KeyCode::Enter, KeyModifiers::empty()),
        )
        .expect("submit");
        assert!(
            ui.toasts.iter().any(|t| {
                t.text().contains("armed 'w1417'")
                    && t.text().contains("2 workflows named 'w1417'")
                    && t.text().contains("the newest chosen")
            }),
            "the twin receipt: {:?}",
            ui.toasts
        );
        assert_eq!(
            ui.store
                .list()
                .unwrap()
                .iter()
                .filter(|w| w.name == "w1417")
                .count(),
            2,
            "twins stay legal — both rows armed"
        );
        let _ = std::fs::remove_file(&db);
    }

    #[test]
    fn arm_rows_carry_the_cursor_on_the_focused_row() {
        let mut f = spine("wf");
        f.field = 0;
        let (_, rows, focus) = arm_form_rows(&f, &[], None);
        assert_eq!(focus, 0);
        assert!(
            rows[0].to_string().contains('▏'),
            "the cursor rides name: {}",
            rows[0]
        );
        f.field = 9;
        let (_, rows, focus) = arm_form_rows(&f, &[], None);
        assert_eq!(focus, 9);
        assert!(
            rows[9].to_string().contains("gate") && rows[9].to_string().contains('▏'),
            "the cursor rides gate: {}",
            rows[9]
        );
    }

    #[test]
    fn search_rows_focus_the_query_editor() {
        let query = TextEditor::new("rust", true);
        let (_, rows, _) = search_form_rows("kkk", &query, None);
        assert!(
            rows[2].to_string().contains("rust"),
            "the editor row: {}",
            rows[2]
        );
    }

    /// Wave 953 (the 807 shape on the letter): the `to` row carries its
    /// own hint — ctrl+p picks the receiver from the fleet (the chord
    /// moved off plain `p` in wave 1415: p types), the value row
    /// speaks its empty state.
    #[test]
    fn the_to_row_names_its_picker() {
        let (_, rows, _) = send_form_rows(
            0,
            &TextEditor::new("", true),
            &TextEditor::new("", true),
            &TextEditor::new("", true),
        );
        let to = rows[0].to_string();
        assert!(
            to.contains("(ctrl+p pick receiver · type the name)"),
            "the hint: {to}"
        );
        assert!(to.contains("(none yet)"), "the empty state: {to}");
        // Focused or not, the value is the row's fact (741: hints clip
        // first); the label leads.
        assert!(to.starts_with("to"), "the label leads: {to}");
    }

    /// The 914 dictionary reaches the forms: a form opened FROM a host row
    /// says WHOSE thing it edits — "the host" named nobody, and on a
    /// same-named fleet nobody is a lie. The id-hybrid word (aim_prefill)
    /// rides the same string the wire does.
    #[test]
    fn the_host_row_forms_speak_the_hosts_word() {
        // Search: the BM25 header names the host.
        let (_, rows, _) = search_form_rows("kkk", &TextEditor::new("", true), None);
        assert!(
            rows[0].to_string().contains("kkk"),
            "the search names its host: {}",
            rows[0]
        );
        // Key: the provider line names the host.
        let (_, rows, _) = key_form_rows(
            "local (0f089154)",
            &AgentKind::Opencode,
            "openrouter",
            &TextEditor::new("", true),
            "/home/op/.local/share/opencode/auth.json",
        );
        assert!(
            rows[0].to_string().contains("local (0f089154)"),
            "the key form names its host: {}",
            rows[0]
        );
        // Resume: the hint names the host the dialog continues on.
        let (_, rows, _) = resume_form_rows("kkk", "session s1", &TextEditor::new("", true), None);
        let hint = rows.iter().map(|l| l.to_string()).collect::<String>();
        assert!(
            hint.contains("resumes on kkk"),
            "the resume names its host: {hint}"
        );
    }

    #[test]
    fn the_letter_rides_as_rows_and_the_cursor_line_is_marked() {
        // The payload is the one multi-line field: the form shows the
        // multi-line truth it writes (one row per letter line), and the
        // focus row is the CURSOR's line so the fold keeps it visible.
        // (The letter goes in VERBATIM — `from`/`insert` fold newlines;
        // that fold is exactly what the payload no longer suffers.)
        let mut pl = TextEditor::new("", false);
        pl.insert_verbatim("first\nsecond\nthird");
        pl.set_cursor("first\nsecond".len()); // start of "second"
        let (_, rows, focus) =
            send_form_rows(2, &TextEditor::from("local"), &TextEditor::from("t"), &pl);
        assert_eq!(focus, 3, "2 (to) + row for line 1 — the cursor's line");
        assert!(rows[2].to_string().contains("first"));
        assert!(rows[3].to_string().contains("second"));
        assert!(rows[4].to_string().contains("third"));
        // The cursor bar rides ONLY the cursor's line.
        assert!(
            rows[3].to_string().contains('▏'),
            "the cursor line: {}",
            rows[3]
        );
        assert!(!rows[2].to_string().contains('▏'), "no bar on line 0");
        assert!(!rows[4].to_string().contains('▏'), "no bar on line 2");
    }

    #[test]
    fn an_empty_payload_still_renders_one_blank_row() {
        let (_, rows, focus) = send_form_rows(
            2,
            &TextEditor::from("local"),
            &TextEditor::from(""),
            &TextEditor::from(""),
        );
        assert_eq!(
            rows.len(),
            5,
            "to, topic, ONE blank payload row, blank, hint"
        );
        assert_eq!(focus, 2, "the blank row is the focus");
        assert!(rows[2].to_string().contains("payload"), "{}", rows[2]);
        assert!(rows[3].to_string().trim().is_empty(), "no phantom lines");
    }

    #[test]
    fn the_cursor_line_windows_and_the_rest_ride_whole() {
        let long = "y".repeat(60);
        let mut pl = TextEditor::new("", false);
        pl.insert_verbatim(&format!("{long}\n{long}"));
        pl.set_cursor(long.len()); // end of line 0
        let (_, rows, _) =
            send_form_rows(2, &TextEditor::from("local"), &TextEditor::from(""), &pl);
        // The cursor's line windows line-locally (the bar stays at the
        // edge); the untouched line rides whole — the wrap math and the
        // fold window carry it.
        assert!(rows[2].to_string().contains('…'), "windowed: {}", rows[2]);
        assert!(rows[3].to_string().contains(&long), "whole: no window");
    }

    #[test]
    fn payload_lines_split_inclusive_of_the_final_line() {
        assert_eq!(
            payload_lines("a\nb", 0),
            vec![("a".to_string(), Some(0)), ("b".to_string(), None)]
        );
        // A trailing \n: the cursor past the break sits on the empty final
        // line (ctrl+j at the end = an empty letter line).
        assert_eq!(
            payload_lines("a\n", 2),
            vec![("a".to_string(), None), ("".to_string(), Some(0))]
        );
        assert_eq!(payload_lines("", 0), vec![("".to_string(), Some(0))]);
    }

    #[test]
    fn unfocused_fields_keep_their_rows_and_focus() {
        // to/topic are still single-line rows 0/1; the payload rows don't
        // steal the focus when another field is focused.
        let (_, rows, focus) = send_form_rows(
            0,
            &TextEditor::from("l"),
            &TextEditor::from(""),
            &TextEditor::from("x"),
        );
        assert_eq!(focus, 0);
        assert!(rows[0].to_string().contains('▏'), "to is focused");
        let (_, rows, focus) = send_form_rows(
            1,
            &TextEditor::from("l"),
            &TextEditor::from("t"),
            &TextEditor::from("x"),
        );
        assert_eq!(focus, 1);
        assert!(rows[1].to_string().contains("t"), "topic row: {}", rows[1]);
    }

    // --- wave 804: the key form's editor renders bullets — the hint
    // --- "(shown masked: the key never renders in full)" used to LIE ---
    // --- the raw text rode form_line and the whole secret sat on screen ---

    fn line_text(l: &Line<'_>) -> String {
        l.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    #[test]
    fn secret_line_renders_bullets_never_the_chars() {
        let l = secret_line("", &TextEditor::from("sk-abc123def456"), true);
        let text = line_text(&l);
        assert!(!text.contains("abc123"), "the secret leaks: {text}");
        assert!(!text.contains("sk-"), "the head leaks: {text}");
        assert_eq!(
            text.matches('•').count(),
            "sk-abc123def456".chars().count(),
            "one bullet per character: {text}"
        );
    }

    // --- wave 1426: the resume door speaks the runner truth — the peer's
    // --- resume leg derives the command from the PROVIDER and ignores the
    // --- `--local-runner` override (the live walk: the shim ran the
    // --- workflow tasks, the resume ran the real CLI and spent quota) ---

    #[test]
    fn the_resume_door_names_the_runner_truth_for_its_own_companion() {
        let companion = Some(("cid-1".to_string(), "/tmp/shim".to_string()));
        let (runs, covers) = resume_runner_note(&companion, "cid-1", "opencode")
            .expect("the companion's door speaks");
        assert!(runs.contains("opencode"), "what will run, named: {runs}");
        assert!(runs.contains("CLI"), "runs: {runs}");
        assert!(
            covers.contains("runner override") && covers.contains("autonomous"),
            "what the override covers: {covers}"
        );
        // The rows carry the note ABOVE the footer; the prompt row is
        // unmoved (the note sits below it, the clean editor index).
        let (_, rows, editor) = resume_form_rows(
            "local",
            "session s1",
            &TextEditor::new("", true),
            Some(&(runs, covers)),
        );
        let texts: Vec<String> = rows.iter().map(line_text).collect();
        let note_pos = texts
            .iter()
            .position(|t| t.contains("opencode's own CLI"))
            .expect("the runs line renders");
        let footer_pos = texts
            .iter()
            .position(|t| t.contains("esc cancel"))
            .expect("the footer renders");
        assert!(note_pos < footer_pos, "the note sits above the footer");
        assert_eq!(editor, 3, "the prompt row is unmoved");
    }

    #[test]
    fn a_foreign_host_named_local_inherits_no_runner_word() {
        // The 909 law: the name is display, the id is the address — a
        // host merely NAMED "local" is not this console's companion.
        let companion = Some(("cid-1".to_string(), "/tmp/shim".to_string()));
        assert!(resume_runner_note(&companion, "other-id", "opencode").is_none());
        // No override (the auto-detected CLI is what a resume runs — no
        // surprise): no word either.
        assert!(resume_runner_note(&None, "cid-1", "opencode").is_none());
    }

    #[test]
    fn the_clean_geometry_keeps_when_no_override_is_set() {
        let (_, rows, _) =
            resume_form_rows("local", "session s1", &TextEditor::new("", true), None);
        let joined = rows.iter().map(line_text).collect::<String>();
        assert!(
            !joined.contains("runner override"),
            "no surprise, no word: {joined}"
        );
    }

    /// The 1031 contract: the key form NAMES the file it will write —
    /// the `writes →` line rides the modal's path verbatim, above the
    /// editor row. The live find: the frame said only "writes:" while the
    /// local companion's write landed in the OPERATOR'S OWN auth.json
    /// (XDG_DATA_HOME is shared by design — the login-survival
    /// invariant). WHERE is part of the ask ⏎ answers.
    #[test]
    fn the_key_form_names_the_file_it_writes() {
        let (title, rows, editor) = key_form_rows(
            "local",
            &drover_core::models::AgentKind::Opencode,
            "openrouter",
            &TextEditor::new("", true),
            "/home/kkk/.local/share/opencode/auth.json",
        );
        assert_eq!(title, " set api key ");
        let path_line = rows
            .iter()
            .map(line_text)
            .find(|t| t.contains("writes →"))
            .expect("the WHERE line renders");
        assert!(
            path_line.contains("/home/kkk/.local/share/opencode/auth.json"),
            "the path rides verbatim: {path_line}"
        );
        assert!(
            path_line.ends_with("auth.json"),
            "the file's name is visible: {path_line}"
        );
        assert_eq!(editor, 4, "the editor row moved down with the path line");
    }

    /// The 1031 contract, model half: the free-text model form NAMES the
    /// file it will write — the `writes →` line rides the modal's path
    /// verbatim, above the editor row. The old header said only "writes
    /// the config" while the companion's isolated config vs a shared data
    /// root is exactly the difference the operator needs to see. A kind
    /// with no model file renders no line and keeps the editor at its old
    /// row.
    #[test]
    fn the_model_form_names_the_file_it_writes() {
        let (title, rows, editor) = model_form_rows(
            &drover_core::models::AgentKind::Codex,
            &TextEditor::new("", true),
            "/home/op/.codex/config.toml",
        );
        assert_eq!(title, " set model ");
        let path_line = rows
            .iter()
            .map(line_text)
            .find(|t| t.contains("writes →"))
            .expect("the WHERE line renders");
        assert!(
            path_line.contains("/home/op/.codex/config.toml"),
            "the path rides verbatim: {path_line}"
        );
        assert!(
            !path_line.contains("writes the config"),
            "the pathless promise is gone: {path_line}"
        );
        assert_eq!(editor, 3, "the editor row moved down with the path line");
        // No model file (the None from config_target arrives as ""): no
        // line renders and the editor row stays where it always was.
        let (_, rows, editor) = model_form_rows(
            &drover_core::models::AgentKind::Codex,
            &TextEditor::new("", true),
            "",
        );
        assert!(
            !rows.iter().map(line_text).any(|t| t.contains("writes →")),
            "an empty path draws no line: {rows:?}"
        );
        assert_eq!(editor, 2, "the editor keeps its row without the line");
    }

    #[test]
    fn secret_line_is_length_preserving_and_honest_when_empty() {
        // Length-preserving within the viewport (34 cols, the form family's
        // width): one bullet per VISIBLE character — a longer value scrolls
        // in its window exactly like form_line, and no char ever renders.
        let s = "a".repeat(60);
        let long = secret_line("", &TextEditor::from(s.as_str()), true);
        let long_text = line_text(&long);
        // The stable window (#38): the paint fills the WHOLE field —
        // … + 33 = 34 columns at every cut head, no phantom reserve
        // column kept for a tail that may not exist (the old two-pass
        // port reserved one and painted 33 at a line-end caret). The
        // mask folds the ellipsis into a bullet: no char ever renders.
        assert_eq!(
            long_text.matches('•').count(),
            34,
            "the viewport's width: {long_text}"
        );
        assert!(
            !long_text.contains('a'),
            "the char leaks past the viewport: {long_text}"
        );
        let empty = secret_line("", &TextEditor::from(""), true);
        assert!(
            !line_text(&empty).contains('•'),
            "an empty editor shows no bullets: {}",
            line_text(&empty)
        );
    }
}

#[cfg(test)]
mod form_window_tests {
    use super::*;

    #[test]
    fn the_wake_hint_says_the_gate_holds_never_a_bare_fire() {
        // Wave 1026, the 884-family: the hint sold "fire at the deadline
        // even unmet" while the same form carries a GATE row — arming
        // gated + wake parks for approval at the deadline instead (the
        // engine's journal word: "the gate holds"; live-proven 1025).
        assert!(
            WAKE_HINT.contains("a gate holds"),
            "the hint must carry the gate clause: {WAKE_HINT}"
        );
        assert!(
            !WAKE_HINT.contains("fire"),
            "the hint must not promise a fire the gate vetoes: {WAKE_HINT}"
        );
        assert!(WAKE_HINT.contains("frees the join"), "{WAKE_HINT}");
    }

    fn line(s: &str) -> Line<'static> {
        Line::from(s.to_string())
    }

    fn texts(lines: &[Line<'static>]) -> Vec<String> {
        lines.iter().map(std::string::ToString::to_string).collect()
    }

    const WIDE: usize = 100; // no wrapping — one display row per line

    /// The form's verbs line survives the fold (wave 941's live find): at
    /// 60×16 the arm form cut `tab next · ⏎ arm · esc cancel` while the
    /// footer below advertised a different esc. The window now reserves
    /// the verbs' wrapped rows and rides them back on the tail.
    #[test]
    fn the_verbs_line_survives_the_fold() {
        let lines: Vec<Line<'_>> = (0..12)
            .map(|i| Line::from(format!("field row {i}")))
            .chain(std::iter::once(Line::from("tab next · ⏎ arm · esc cancel")))
            .collect();
        let w = windowed_with_verbs(lines, Some(0), 5, WIDE);
        let last = w.last().unwrap().to_string();
        assert!(
            last.contains("esc cancel"),
            "the way out stays painted: {last}"
        );
        // The window kept its own budget: the body window + the verbs fit.
        let painted: usize = w.iter().map(|l| wrap_rows(l, WIDE)).sum();
        assert!(painted <= 6, "the reserve holds the paint: {painted}");
        // Everything fitting changes NOTHING (no duplicated verbs row).
        let lines: Vec<Line<'_>> = (0..3)
            .map(|i| Line::from(format!("row {i}")))
            .chain(std::iter::once(Line::from("esc cancel")))
            .collect();
        let w = windowed_with_verbs(lines, Some(0), 10, WIDE);
        assert_eq!(w.len(), 4, "all fit — the shape is untouched");
        assert_eq!(w.last().unwrap().to_string(), "esc cancel");
        // A WIDE verbs line reserves its WRAPPED rows: the pane form's long
        // verbs (66 columns) take two rows at 58 — the window gives them
        // both, the paint stays inside the budget.
        let lines: Vec<Line<'_>> = (0..12)
            .map(|i| Line::from(format!("field row {i}")))
            .chain(std::iter::once(Line::from(
                "tab next · ⏎ start · esc cancel · name optional (defaults to the cli)",
            )))
            .collect();
        let w = windowed_with_verbs(lines, Some(0), 5, 58);
        let painted: usize = w.iter().map(|l| wrap_rows(l, 58)).sum();
        assert!(painted <= 5, "the wrapped reserve holds: {painted}");
        assert!(
            w.last().unwrap().to_string().contains("esc cancel"),
            "the wide verbs survive: {}",
            w.last().unwrap()
        );
    }

    /// Every form's rows vec ENDS with its verbs line — the invariant the
    /// chrome push rides (a form builder appending content after the verbs
    /// would make the pinned tail a lie).
    #[test]
    fn every_form_rows_vec_ends_with_its_verbs() {
        fn arm() -> ArmFormData {
            ArmFormData {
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
            }
        }
        let (_, rows, _) = arm_form_rows(&arm(), &[], None);
        assert!(
            rows.last().unwrap().to_string().contains("esc cancel"),
            "arm: {}",
            rows.last().unwrap()
        );
        let (_, rows, _) = pane_form_rows(
            0,
            &TextEditor::new("kkk", true),
            &TextEditor::new("", true),
            &TextEditor::new("", true),
            0,
        );
        assert!(
            rows.last().unwrap().to_string().contains("esc cancel"),
            "pane: {}",
            rows.last().unwrap()
        );
        let (_, rows, _) = search_form_rows("kkk", &TextEditor::new("", true), None);
        assert!(
            rows.last().unwrap().to_string().contains("esc cancel"),
            "search: {}",
            rows.last().unwrap()
        );
        let (_, rows, _) = key_form_rows(
            "local (0f089154)",
            &AgentKind::Opencode,
            "openrouter",
            &TextEditor::new("", true),
            "/home/op/.local/share/opencode/auth.json",
        );
        assert!(
            rows.last().unwrap().to_string().contains("esc cancel"),
            "key: {}",
            rows.last().unwrap()
        );
        let (_, rows, _) = resume_form_rows("kkk", "session s1", &TextEditor::new("", true), None);
        assert!(
            rows.last().unwrap().to_string().contains("esc cancel"),
            "resume: {}",
            rows.last().unwrap()
        );
        let pl = TextEditor::new("", true);
        let (_, rows, _) =
            send_form_rows(2, &TextEditor::from("local"), &TextEditor::from("t"), &pl);
        assert!(
            rows.last().unwrap().to_string().contains("esc cancel"),
            "send: {}",
            rows.last().unwrap()
        );
    }

    /// THE wave-874 pin (BACKLOG #42): the wrap model is the PAINT's math,
    /// not a div-ceil estimate. The journal's X-stop question with a wide
    /// dialog title at a 58-wide inner: the prefix holds its row ALONE, the
    /// 110-column word hard-breaks, and the tail takes a fourth row —
    /// ground-truthed against ratatui's own Paragraph paint (4 rows);
    /// div-ceil said 3 and a popup sized by the estimate sank its keys
    /// line below its own bottom border (the wave-873 toast clipped its
    /// fourth row live on exactly this lie).
    #[test]
    fn wrap_rows_counts_the_greedy_word_boundary_exactly() {
        let name = "测试工作流名字很长".repeat(6); // 54 glyphs = 108 columns
        let question = format!("stop the resumed \"{name}\" task abcd1234 on kkk?");
        let l = line(&question);
        assert_eq!(l.width(), 149, "fixture: 149 columns");
        assert_eq!(
            wrap_rows(&l, 58),
            4,
            "prefix alone + two hard-broken rows + the tail (the paint's own count)"
        );
        // The popup's height admits every painted row: 4 + blank + keys.
        let rows = vec![l, line(""), line("y yes · any other key no")];
        assert_eq!(form_height(&rows, 58, 44), 8, "4 + blank + keys + borders");
    }

    /// Wave 640: the shared wrap model — one source of truth for the fold
    /// window and the content-sized popup heights.
    #[test]
    fn wrap_rows_counts_the_wrap_not_the_line() {
        let long = line(&"x".repeat(67));
        assert_eq!(wrap_rows(&long, 60), 2, "67 chars in a 60-wide inner");
        assert_eq!(wrap_rows(&long, 100), 1, "wide inner — no wrap");
        assert_eq!(
            wrap_rows(&line(""), 60),
            1,
            "even an empty line takes a row"
        );
    }

    /// Wave 640: the popup height covers the content's own wrap math. The
    /// gated re-arm shape (gate wraps to 2) needs 15 display rows → 17 with
    /// borders; the static 14 starved it.
    #[test]
    fn form_height_covers_the_wrapped_content_and_clamps_to_the_area() {
        let rows = vec![
            line("name      w640-base"),
            line("wake in   no timer  fire at the deadline even unmet (CLI --wake-in)"),
            line("gate    YES — parked for a human▏   (space toggles · ctrl+n jumps here)"),
        ];
        // 1 + 2 + 2 = 5 display rows → 7 with borders.
        assert_eq!(form_height(&rows, 60, 44), 7);
        // A tiny area clamps (the fold keeps the focus visible there).
        assert_eq!(form_height(&rows, 60, 8), 6);
        assert_eq!(form_height(&rows, 60, 3), 4, "never below the 6×4 minimum");
    }

    #[test]
    fn short_form_and_no_focus_pass_through() {
        let lines = vec![line("a"), line("b")];
        assert_eq!(form_window(lines.clone(), Some(0), 10, WIDE).len(), 2);
        assert_eq!(form_window(lines.clone(), None, 1, WIDE).len(), 2);
        // avail 0 (degenerate popup) — untouched.
        assert_eq!(form_window(lines, Some(1), 0, WIDE).len(), 2);
    }

    #[test]
    fn focus_within_the_fold_stays_at_the_top() {
        let lines: Vec<_> = (0..11).map(|i| line(&format!("row{i}"))).collect();
        let w = form_window(lines, Some(2), 6, WIDE);
        assert_eq!(texts(&w)[0], "row0", "no skip while everything fits");
        assert_eq!(w.len(), 6, "the budget caps the window");
    }

    #[test]
    fn focus_below_the_fold_is_always_visible() {
        // The arm form: 12 rows. avail 5, wide (no wrap): focus 9 (gate)
        // keeps the gate and the 4 rows above it — never blind.
        let lines: Vec<_> = (0..12).map(|i| line(&format!("row{i}"))).collect();
        let w = form_window(lines, Some(9), 5, WIDE);
        let t = texts(&w);
        assert_eq!(t.len(), 5);
        assert!(t.contains(&"row9".to_string()), "the gate row is visible");
        assert_eq!(t.last().unwrap(), "row9");
    }

    #[test]
    fn wrapping_lines_spend_more_budget() {
        // A 120-char line in a 60-wide popup wraps to 2 display rows.
        let long = "x".repeat(120);
        let lines = vec![line("header"), line(&long), line("tail")];
        // avail 3 rows: header(1) + long(2) = 3 → the tail does NOT fit.
        let w = form_window(lines, Some(0), 3, 60);
        let t = texts(&w);
        assert_eq!(t.len(), 2, "the wrapped line spent the tail's budget");
        assert_eq!(t[0], "header");
    }

    #[test]
    fn walking_down_keeps_the_focus_visible_monotonically() {
        let lines: Vec<_> = (0..12).map(|i| line(&format!("row{i}"))).collect();
        for focus in 0..12 {
            let w = form_window(lines.clone(), Some(focus), 5, WIDE);
            assert!(
                texts(&w).contains(&format!("row{focus}")),
                "focus {focus} visible"
            );
        }
    }
}
