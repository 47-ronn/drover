//! The terminal-notification family, verbatim from key_close_tests.rs
//! (the 1285 slice: the esc-guard file returns to its declared domain).
//! The law these pins hold: loud transitions (needs-you, waiting, mail
//! failure, broken endings) ring the REAL emitter into the test sink,
//! never the harness's stdout; forward progress and human verdicts
//! never ring — one meaning per signal.

use super::key_close_tests::bare_ui;
use super::*;

/// The NEEDS YOU notification edge rides the REAL tick path: a
/// workflow that parks while the console watches speaks OSC 9 — into
/// the test sink, never the harness's stdout. This door had NO
/// live-path pin at all: the fixtures all run `notify = off`, so the
/// fd-1 emitter survived unwired (the wave-844 class audit stopped at
/// its own OSC52 member).
#[test]
fn the_needs_you_edge_notification_feeds_the_sink_never_the_terminal() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.notify_mode = crate::notify::NotifyMode::Osc9;
    ui.term_caps.osc9 = true;
    let wf = |state: &str| drover_core::Workflow {
        id: "wf-845".into(),
        name: "w845-notify".into(),
        sources: Vec::new(),
        join: drover_core::Join::All,
        dst_agent: "local".into(),
        prompt: "p".into(),
        verify: None,
        max_iterations: 1,
        require_gate: false,
        state: state.into(),
        iterations: 0,
        fired_task: None,
        note: None,
        created_at: 1,
        state_changed_at: 1,
        wake_at: None,
        fired_task_status: None,
    };
    // The first snapshot seeds silently (history is not news); the
    // parked row arriving on the SECOND pass is the edge.
    let seed = drover_core::Board::default();
    ui.note_changes(&seed);
    assert!(ui.notif_prev.is_some(), "the first snapshot seeds");
    let mut parked = seed.clone();
    parked.workflows.push(wf("needs_human"));
    ui.note_changes(&parked);
    let want = crate::notify::osc9_sequence("drover: !! w845-notify needs you — [2] then n·y");
    // Other notification tests share this process's sink — the pin
    // owns its payload, and the message never carries the bytes.
    let sink = notify_sink().lock().expect("notify sink");
    assert!(
        sink.windows(want.len()).any(|w| w == want),
        "the OSC 9 needs-you bytes never reached the sink — sink len {}",
        sink.len()
    );
}

/// The 978 share, structural: the needs-you TOAST and the needs-you
/// PULSE are two mouths of one sentence — both spellings come from
/// `needs_you_words` (the 975 law the oldest carrier now keeps). A
/// re-spelled pulse ("shorter words, no pointer") or a paraphrased
/// toast fails here, not just at the literal pins above: the builder
/// is the only place the sentence lives.
#[test]
fn the_needs_you_toast_and_pulse_speak_one_builder_sentence() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.notify_mode = crate::notify::NotifyMode::Osc9;
    ui.term_caps.osc9 = true;
    let wf = |state: &str| drover_core::Workflow {
        id: "wf-978".into(),
        name: "w978-parity".into(),
        sources: Vec::new(),
        join: drover_core::Join::All,
        dst_agent: "local".into(),
        prompt: "p".into(),
        verify: None,
        max_iterations: 1,
        require_gate: false,
        state: state.into(),
        iterations: 0,
        fired_task: None,
        note: None,
        created_at: 1,
        state_changed_at: 1,
        wake_at: None,
        fired_task_status: None,
    };
    // Pass 1: the row LANDS as `armed` — seeding, silent (history is
    // not news; both mouths stay quiet). Pass 2: it parks — ONE
    // transition feeding BOTH mouths (toast + pulse), which is exactly
    // the parity under test.
    let armed = drover_core::Board::default();
    let mut armed = armed;
    armed.workflows.push(wf("armed"));
    ui.note_changes(&armed);
    assert!(ui.toasts.is_empty(), "landing is silent");
    let mut parked = armed.clone();
    parked.workflows[0].state = "needs_human".into();
    ui.note_changes(&parked);
    // The toast mouth: the transition event's words ARE the builder's.
    let toast = ui
        .toasts
        .iter()
        .find(|t| t.text.contains("w978-parity"))
        .map(|t| t.text.clone())
        .expect("the needs-you toast spoke");
    assert_eq!(
        toast,
        drover_core::needs_you::needs_you_words("w978-parity"),
        "the toast re-spells the sentence — one builder, every mouth"
    );
    // The pulse mouth: the bytes carry prefix + the SAME sentence.
    let want = crate::notify::osc9_sequence(&format!(
        "drover: {}",
        drover_core::needs_you::needs_you_words("w978-parity")
    ));
    let sink = notify_sink().lock().expect("notify sink");
    assert!(
        sink.windows(want.len()).any(|w| w == want),
        "the pulse re-spells the sentence — sink len {}",
        sink.len()
    );
}

/// The waiting-pane announce rides the REAL transition path: a pane
/// that takes a question while nobody watches speaks (OSC 9) — into
/// the test sink, never the harness's stdout. Same fd-1 class; the
/// transition policy itself (first sighting never speaks) is core
/// `announce_transition`'s, pinned there — here the WIRE is pinned.
#[test]
fn the_waiting_announce_notification_feeds_the_sink_never_the_terminal() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.notify_mode = crate::notify::NotifyMode::Osc9;
    ui.term_caps.osc9 = true;
    ui.view = View::Hosts; // nobody watches this pane
    use drover_core::agent_state::AgentState;
    ui.announce_pane_state(
        "ra",
        "ra:1.0",
        Some(AgentState::Working),
        AgentState::Waiting,
    );
    let want =
        crate::notify::osc9_sequence("drover: ra:1.0 (ra) waits for you — ctrl+n goes there");
    let sink = notify_sink().lock().expect("notify sink");
    assert!(
        sink.windows(want.len()).any(|w| w == want),
        "the OSC 9 waiting-announce bytes never reached the sink — sink len {}",
        sink.len()
    );
}

fn notify_env(id: &str, to: &str, state: &str) -> drover_core::envelope::Envelope {
    drover_core::envelope::Envelope {
        id: id.into(),
        to_agent: to.into(),
        topic: "w972n".into(),
        payload: "the answer dies".into(),
        from: "drover-kkk".into(),
        state: state.into(),
        task_id: None,
        reply: None,
        created_at: 1,
        delivered_at: None,
        delivery_note: None,
    }
}

/// The mail's loud transition rides the same fd-1 family (the 972
/// neighbor): a watched letter's FAILED speaks OSC 9 into the test
/// sink — the answer the operator waited for died while they were
/// elsewhere, and the hand (R resend) is needed. Forward progress
/// (delivered / replied) never rings: one meaning per signal — the
/// out-of-band pulse says "the hand is required", the in-band toast
/// carries the rest. Each pin owns a UNIQUE payload (its own `to`),
/// so the process-shared sink cannot cross-contaminate.
#[test]
fn a_watched_mails_failure_rings_the_terminal_notification() {
    let mut ui = bare_ui();
    ui.notify_mode = crate::notify::NotifyMode::Osc9;
    ui.term_caps.osc9 = true;
    // First sight seeds silently (history is not news)…
    let seed = drover_core::Board {
        envelopes: vec![notify_env("e-972n", "local", "queued")],
        ..Default::default()
    };
    ui.note_envelopes(&seed);
    assert!(
        !ui.toasts.iter().any(|t| t.text.contains("FAILED")),
        "a first-sight letter never speaks: {:?}",
        ui.toasts
    );
    // …the break lands on the second pass: the toast AND the pulse.
    let mut broken = seed.clone();
    broken.envelopes = vec![notify_env("e-972n", "local", "failed")];
    ui.note_envelopes(&broken);
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("FAILED")),
        "the toast stands: {:?}",
        ui.toasts
    );
    let want =
        crate::notify::osc9_sequence("drover: mail → local FAILED — [2] then M then R to resend");
    let sink = notify_sink().lock().expect("notify sink");
    assert!(
        sink.windows(want.len()).any(|w| w == want),
        "the OSC 9 mail-failed bytes never reached the sink — sink len {}",
        sink.len()
    );
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("[2] then M then R to resend")),
        "the loud toast signposts the hand: {:?}",
        ui.toasts
    );
}

/// The born-dead letter rides the REAL emitter (the 983 second root):
/// the boot pass seeds an empty board (the quiet lifts — the flag,
/// not `seen_env.is_empty()`, decides), and a letter that arrives
/// already dead — the CLI twin queued it, a roster-provable refusal
/// killed it within the SAME tick — speaks on its first sighting:
/// the toast is loud, the place rides, the bytes ring.
#[test]
fn a_letter_born_dead_while_watching_rings_the_terminal_notification() {
    let mut ui = bare_ui();
    ui.notify_mode = crate::notify::NotifyMode::Osc9;
    ui.term_caps.osc9 = true;
    // The boot pass: an empty board — the seed lifts, no news.
    ui.note_envelopes(&drover_core::Board::default());
    assert!(
        ui.toasts.is_empty(),
        "the boot pass is silent: {:?}",
        ui.toasts
    );
    // The CLI twin's letter dies between two snapshots.
    let dead = drover_core::Board {
        envelopes: vec![notify_env("e-983-born", "drover", "failed")],
        ..Default::default()
    };
    ui.note_envelopes(&dead);
    assert!(
        ui.toasts.iter().any(|t| t
            .text
            .contains("mail → drover FAILED — [2] then M then R to resend")),
        "the born-dead verdict speaks with its place: {:?}",
        ui.toasts
    );
    let want =
        crate::notify::osc9_sequence("drover: mail → drover FAILED — [2] then M then R to resend");
    let sink = notify_sink().lock().expect("notify sink");
    assert!(
        sink.windows(want.len()).any(|w| w == want),
        "the OSC 9 born-dead bytes never reached the sink — sink len {}",
        sink.len()
    );
}

/// The quiet set silences the pulse too (the 961 family's other
/// front): the operator's OWN withdraw never rings the bell — the
/// quiet filter sits BEFORE both arms (no event = no toast AND no
/// pulse). The payload names its own host, so the loud pin above
/// cannot mask it.
#[test]
fn the_own_withdraw_never_rings_the_bell() {
    let mut ui = bare_ui();
    ui.notify_mode = crate::notify::NotifyMode::Osc9;
    ui.term_caps.osc9 = true;
    ui.locally_failed_mail.push("e-972q".into());
    let seed = drover_core::Board {
        envelopes: vec![notify_env("e-972q", "quiet-972q", "queued")],
        ..Default::default()
    };
    ui.note_envelopes(&seed);
    let mut caught_up = seed.clone();
    caught_up.envelopes = vec![notify_env("e-972q", "quiet-972q", "failed")];
    ui.note_envelopes(&caught_up);
    assert!(
        !ui.toasts.iter().any(|t| t.text.contains("FAILED")),
        "our own recall is not a failure: {:?}",
        ui.toasts
    );
    let want = crate::notify::osc9_sequence(
        "drover: mail → quiet-972q FAILED — [2] then M then R to resend",
    );
    let sink = notify_sink().lock().expect("notify sink");
    assert!(
        !sink.windows(want.len()).any(|w| w == want),
        "the quiet withdraw rang the bell — the ghost learned to ring"
    );
}

/// Forward progress never rings (one meaning per signal): delivered
/// and replied speak in-band toasts only — the out-of-band channel
/// keeps its single meaning ("the hand is required").
#[test]
fn forward_progress_never_rings_the_bell() {
    let mut ui = bare_ui();
    ui.notify_mode = crate::notify::NotifyMode::Osc9;
    ui.term_caps.osc9 = true;
    let seed = drover_core::Board {
        envelopes: vec![notify_env("e-972f", "forward-972f", "queued")],
        ..Default::default()
    };
    ui.note_envelopes(&seed);
    for state in ["delivered", "replied"] {
        let mut moved = seed.clone();
        moved.envelopes = vec![notify_env("e-972f", "forward-972f", state)];
        ui.note_envelopes(&moved);
    }
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("replied")),
        "the in-band words stand: {:?}",
        ui.toasts
    );
    let sink = notify_sink().lock().expect("notify sink");
    let want = "drover: mail → forward-972f".as_bytes().to_vec();
    assert!(
        !sink.windows(want.len()).any(|w| w == want),
        "forward progress rang the bell — the pulse lost its meaning"
    );
}

fn notify_wf(id: &str, name: &str, state: &str) -> drover_core::Workflow {
    drover_core::Workflow {
        id: id.into(),
        name: name.into(),
        sources: Vec::new(),
        join: drover_core::Join::All,
        dst_agent: "local".into(),
        prompt: "p".into(),
        verify: None,
        max_iterations: 1,
        require_gate: false,
        state: state.into(),
        iterations: 0,
        fired_task: None,
        note: None,
        created_at: 1,
        state_changed_at: 1,
        wake_at: None,
        fired_task_status: None,
    }
}

/// The workflow's broken ending rides the same fd-1 family (the 973
/// neighbor, on the board's own surface): a watched run that dies
/// while the operator is elsewhere speaks OSC 9 into the test sink —
/// the toast fades, the pulse reaches the other window, and the hand
/// (R re-arm) exists. First sight seeds silently (history is not
/// news); the break lands on the transition, once.
#[test]
fn a_watched_workflows_broken_ending_rings_the_terminal_notification() {
    let mut ui = bare_ui();
    ui.notify_mode = crate::notify::NotifyMode::Osc9;
    ui.term_caps.osc9 = true;
    let seed = drover_core::Board {
        workflows: vec![notify_wf("wf-974b", "w974b", "fired")],
        ..Default::default()
    };
    ui.note_changes(&seed);
    assert!(
        !ui.toasts.iter().any(|t| t.text.contains("ended")),
        "a first-sight run never speaks: {:?}",
        ui.toasts
    );
    let mut broken = seed.clone();
    broken.workflows = vec![notify_wf("wf-974b", "w974b", "ended:failed")];
    ui.note_changes(&broken);
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("w974b ended: failed") && t.err),
        "the red toast stands: {:?}",
        ui.toasts
    );
    let want = crate::notify::osc9_sequence("drover: w974b ended: failed — [2] then R to re-arm");
    let sink = notify_sink().lock().expect("notify sink");
    assert_eq!(
        sink.windows(want.len()).filter(|w| *w == want).count(),
        1,
        "exactly one ring per transition — sink len {}",
        sink.len()
    );
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("[2] then R to re-arm")),
        "the break toast signposts the hand: {:?}",
        ui.toasts
    );
}

/// Every machine break rings; the set is the core's own verdict
/// (`Ending::is_break`), not a hand-picked list: exhausted (verify
/// budget gone), blocked (a source died under the ALL-join) and
/// stalled (progress stopped) are the same news as failed. Each pin
/// owns a unique name — the process-shared sink cannot cross-mask.
#[test]
fn every_machine_break_rings_the_bell() {
    for (name, state) in [
        ("w974e", "ended:exhausted"),
        ("w974k", "ended:blocked"),
        ("w974s", "ended:stalled"),
    ] {
        let mut ui = bare_ui();
        ui.notify_mode = crate::notify::NotifyMode::Osc9;
        ui.term_caps.osc9 = true;
        ui.note_changes(&drover_core::Board {
            workflows: vec![notify_wf("wf-974-x", name, "fired")],
            ..Default::default()
        });
        ui.note_changes(&drover_core::Board {
            workflows: vec![notify_wf("wf-974-x", name, state)],
            ..Default::default()
        });
        let want = crate::notify::osc9_sequence(&format!(
            "drover: {name} ended: {} — [2] then R to re-arm",
            &state[6..]
        ));
        let sink = notify_sink().lock().expect("notify sink");
        assert!(
            sink.windows(want.len()).any(|w| w == want),
            "{state} never rang the bell — sink len {}",
            sink.len()
        );
    }
}

/// Forward progress and verdicts a human already spoke stay in-band:
/// `done` toasts calm, `no-op` toasts calm TOO (the core calls it a
/// success — red was a lie, the 153/154 honesty), and `cancelled` —
/// even a foreign one the console only watched — keeps its words but
/// never rings: the hand already acted, there is nothing to rescue.
#[test]
fn forward_and_human_verdicts_never_ring_the_bell() {
    let mut ui = bare_ui();
    ui.notify_mode = crate::notify::NotifyMode::Osc9;
    ui.term_caps.osc9 = true;
    ui.note_changes(&drover_core::Board {
        workflows: vec![
            notify_wf("wf-974d", "w974done", "verifying"),
            notify_wf("wf-974n", "w974noop", "armed"),
            notify_wf("wf-974c", "w974cancel", "fired"),
        ],
        ..Default::default()
    });
    ui.note_changes(&drover_core::Board {
        workflows: vec![
            notify_wf("wf-974d", "w974done", "ended:done"),
            notify_wf("wf-974n", "w974noop", "ended:no-op"),
            notify_wf("wf-974c", "w974cancel", "ended:cancelled"),
        ],
        ..Default::default()
    });
    let toast_of = |needle: &str| {
        ui.toasts
            .iter()
            .find(|t| t.text.contains(needle))
            .unwrap_or_else(|| panic!("no toast for {needle}: {:?}", ui.toasts))
    };
    assert!(!toast_of("w974done ended: done").err, "done is calm");
    assert!(
        !toast_of("w974noop ended: no-op").err,
        "no-op is a success by the core's own word — red was a lie"
    );
    assert!(
        toast_of("w974cancel ended: cancelled").err,
        "a foreign cancel keeps its red words"
    );
    // No hand → no signpost: the arrow names a hand, so calm ends and
    // verdicts a human already spoke must not carry it (one meaning
    // per signal — the signpost IS an offer of help).
    for name in ["w974done", "w974noop", "w974cancel"] {
        assert!(
            !ui.toasts
                .iter()
                .any(|t| t.text.contains(name) && t.text.contains("then R")),
            "{name} signposted a hand it does not have: {:?}",
            ui.toasts
        );
    }
    let sink = notify_sink().lock().expect("notify sink");
    for name in ["w974done", "w974noop", "w974cancel"] {
        let want = format!("drover: {name} ended:").into_bytes();
        assert!(
            !sink.windows(want.len()).any(|w| w == want),
            "{name} rang the bell — the pulse lost its single meaning"
        );
    }
}

/// The break pulse's one-detector law (wave 1347): the console's rings
/// answer the core's `break_transitions` — the same detector the app's
/// desktop notifications ride. The seed, the unseen arm, the
/// once-per-transition law and the forward/human silence are decided
/// ONCE, in core; a mouth that drifts from the detector fails here.
/// The bytes are compared whole per beat: order, spelling and count all
/// have to match what the detector returned for the same snapshots.
#[test]
fn the_break_rings_answer_the_shared_detector() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.notify_mode = crate::notify::NotifyMode::Osc9;
    ui.term_caps.osc9 = true;
    let wf = |id: &str, name: &str, state: &str| drover_core::Workflow {
        id: id.into(),
        name: name.into(),
        sources: Vec::new(),
        join: drover_core::Join::All,
        dst_agent: "local".into(),
        prompt: "p".into(),
        verify: None,
        max_iterations: 1,
        require_gate: false,
        state: state.into(),
        iterations: 0,
        fired_task: None,
        note: None,
        created_at: 1,
        state_changed_at: 1,
        wake_at: None,
        fired_task_status: None,
    };
    // The story: a seed; an alive row and a done arrival (no rings); the
    // alive row breaks and a broken stranger arrives (two rings — the
    // transition arm and the unseen arm); a silent beat; a human verdict
    // arriving silent, then re-ending loud (the race speaks again).
    let seed = drover_core::Board::default();
    let alive = |board: &drover_core::Board, state: &str| {
        let mut b = board.clone();
        for w in &mut b.workflows {
            if w.id == "a" {
                w.state = state.into();
            }
        }
        b
    };
    let mut beat2 = alive(&seed, "fired");
    beat2.workflows.push(wf("b", "w1347done", "ended:done"));
    let mut beat3 = alive(&beat2, "ended:failed");
    beat3
        .workflows
        .push(wf("c", "w1347lost", "ended:exhausted"));
    let beat4 = beat3.clone();
    let mut beat5 = beat4.clone();
    beat5
        .workflows
        .push(wf("d", "w1347race", "ended:cancelled"));
    let mut beat6 = beat5.clone();
    if let Some(w) = beat6.workflows.iter_mut().find(|w| w.id == "d") {
        w.state = "ended:failed".into();
    }
    let beats = [seed, beat2, beat3, beat4, beat5, beat6];

    let mut prev: Option<drover_core::needs_you::SeenStates> = None;
    for board in beats {
        let snaps: Vec<drover_core::needs_you::WfSnapshot> = board
            .workflows
            .iter()
            .map(|w| drover_core::needs_you::WfSnapshot {
                id: &w.id,
                name: &w.name,
                state: &w.state,
            })
            .collect();
        let want = drover_core::pulse::break_transitions(prev.as_ref(), &snaps);
        let consumed = {
            let sink = notify_sink().lock().expect("notify sink");
            sink.len()
        };
        ui.note_changes(&board);
        // The words the two arms speak, derived from the detector's
        // verdicts alone — the console's rings must spell exactly these.
        let mut want_bytes = Vec::new();
        for b in &want {
            let words = if b.unseen {
                format!(
                    "{} ended: {} (armed and died before the board saw it)",
                    b.name, b.ending
                )
            } else {
                format!("{} ended: {} — [2] then R to re-arm", b.name, b.ending)
            };
            want_bytes
                .extend_from_slice(&crate::notify::osc9_sequence(&format!("drover: {words}")));
        }
        let got = {
            let sink = notify_sink().lock().expect("notify sink");
            sink[consumed..].to_vec()
        };
        // The sink is shared with sibling tests running in parallel (the
        // CI find, 2026-12-30: the w845 sibling's needs-you ring landed
        // inside this beat's window on the release runner — a foreign
        // frame inside a strict slice, one red main). The sibling owns
        // its payload with windows().any(); this pin beats in strict
        // slices, so it owns its FRAMES: the emitter appends whole OSC 9
        // frames under one lock, so the window is a run of complete
        // frames — split it, keep this family's own (every fixture here
        // is named w1347*), and the law holds byte-for-byte: order,
        // spelling and count.
        let mine: Vec<u8> = osc9_frames(&got)
            .into_iter()
            .filter(|f| f.windows(b"w1347".len()).any(|w| w == b"w1347"))
            .collect::<Vec<_>>()
            .concat();
        assert_eq!(
            mine,
            want_bytes,
            "beat with {} rows: the console's break rings drifted from the shared detector",
            board.workflows.len()
        );
        prev = Some(
            board
                .workflows
                .iter()
                .map(|w| (w.id.clone(), w.state.clone()))
                .collect(),
        );
    }
}

/// Splits a captured sink window into complete OSC 9 frames
/// (`ESC ] 9 ; … ESC \`). The emitter appends each frame under one lock
/// (ui.rs, `emit_terminal_notification`), so every frame in the sink is
/// whole — a torn tail cannot happen and is defensively dropped.
fn osc9_frames(window: &[u8]) -> Vec<&[u8]> {
    let mut frames = Vec::new();
    let mut rest = window;
    while !rest.is_empty() {
        match rest.windows(2).position(|w| w == b"\x1b\\") {
            Some(end) => {
                frames.push(&rest[..end + 2]);
                rest = &rest[end + 2..];
            }
            None => break,
        }
    }
    frames
}

/// The exact CI find, pinned deterministically (the release runner saw
/// it once, 2026-12-30): a sibling's ring inside this family's window
/// must not drift the verdicts — the frame-owned beat filters the
/// foreign frame out and the family's own still spell the detector's
/// words byte-for-byte, in order.
#[test]
fn a_foreign_ring_in_the_window_does_not_drift_the_family() {
    let mine = crate::notify::osc9_sequence(
        "drover: w1347lost ended: exhausted (armed and died before the board saw it)",
    );
    let foreign = crate::notify::osc9_sequence("drover: !! w845-notify needs you — [2] then n·y");
    let mine2 =
        crate::notify::osc9_sequence("drover: w1347race ended: failed — [2] then R to re-arm");
    // The CI order: foreign first, then the family's own.
    let window = [foreign.as_slice(), mine.as_slice(), mine2.as_slice()].concat();
    let owned: Vec<u8> = osc9_frames(&window)
        .into_iter()
        .filter(|f| f.windows(b"w1347".len()).any(|w| w == b"w1347"))
        .collect::<Vec<_>>()
        .concat();
    assert_eq!(owned, [mine.as_slice(), mine2.as_slice()].concat());
    // A window with nothing of the family's own answers nothing — an
    // empty beat stays an empty beat, whatever else rang.
    assert!(
        osc9_frames(&foreign)
            .into_iter()
            .filter(|f| f.windows(b"w1347".len()).any(|w| w == b"w1347"))
            .count()
            == 0
    );
}
