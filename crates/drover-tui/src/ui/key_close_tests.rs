//! (0.12 slice 2: this family moves verbatim from the inline block — the
//! path `crate::ui::key_close_tests` is unchanged, fixtures stay pub(crate).)

//! Escape must CLOSE every modal, on the real handler — not just in the
//! routing sketch. Two live bugs came from forms that re-created
//! themselves after the Esc arm had set `ui.modal = None`, so the console
//! looked normal while the invisible modal ate every key.

use super::render::{footer_keys, header_hints};
use super::*;
/// Wave 32-добор: yank inside tmux rides BOTH transports — the raw
/// OSC52 (modern tmux forwards it with `set-clipboard external`) AND
/// the tmux-passthrough wrapper (old/locked-down tmuxes forward it when
/// `allow-passthrough` is on). Outside tmux: raw only, byte-identical
/// to the plain sequence.

#[test]
fn osc52_bytes_wraps_the_sequence_when_in_tmux() {
    use crate::notify;
    let raw = copy_mode::osc52_sequence("hi");
    // Outside tmux: raw only.
    assert_eq!(osc52_bytes("hi", false), raw.as_bytes());
    // Inside tmux: raw first, then the wrapped copy.
    let both = osc52_bytes("hi", true);
    let raw_bytes = raw.clone().into_bytes();
    assert!(
        both.starts_with(&raw_bytes),
        "the raw sequence goes first: {:?}",
        String::from_utf8_lossy(&both)
    );
    let wrapped = notify::wrap_tmux_passthrough(raw.as_bytes());
    assert!(
        both.ends_with(&wrapped),
        "then the passthrough copy: {:?}",
        String::from_utf8_lossy(&both)
    );
    // The wrapped copy carries the same payload between the DCS wrapper.
    let inner = String::from_utf8_lossy(&both[raw_bytes.len()..]).to_string();
    assert!(inner.starts_with("\x1bPtmux;"));
    assert!(inner.contains(&raw));
    assert!(inner.ends_with("\x1b\\"));
}

/// The suite is not a terminal: a yank through the REAL copy-mode door
/// puts exactly the terminal-bound bytes into the test sink — and none
/// of them reach the harness's stdout. The old emitter wrote `]52;c;…`
/// straight to fd 1 (bypassing the capture), so every `cargo test` run
/// carried ten raw clipboard writes — any OSC52-capable viewer of the
/// log applied them.
#[test]
fn yank_through_the_real_door_feeds_the_sink_never_the_terminal() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Screen;
    ui.screen = "PINBODY".into();
    ui.screen_h = 10;
    ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
        target: "ra:1.0".into(),
        pane_id: "%1".into(),
        session: "ra".into(),
        window: "1".into(),
        command: "bash".into(),
        dead: false,
    }];
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    handle_key(&mut ui, &board, key(KeyCode::F(2), KeyModifiers::NONE)).unwrap();
    assert!(ui.copy.is_some(), "F2 must enter copy mode");
    handle_key(&mut ui, &board, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
    assert!(ui.copy.is_none(), "y yanks and exits copy mode");
    // No selection: the whole CURRENT line, no trailing newline —
    // exactly what the terminal would have received.
    let want = osc52_bytes("PINBODY", ui.term_caps.tmux);
    // Other yank tests share this process's sink and may interleave —
    // the pin owns its payload: PINBODY's bytes appear verbatim. The
    // message never carries the sink's bytes themselves (a dump here
    // would spray escapes back into the log it guards).
    let sink = osc52_sink().lock().expect("osc52 sink");
    assert!(
        sink.windows(want.len()).any(|w| w == want),
        "the yank's OSC52 bytes (PINBODY) never reached the sink — sink len {}",
        sink.len()
    );
}

/// `o` inside copy mode: a miss speaks in words and copy mode STAYS
/// (the cursor is the reading place — the operator may walk to the
/// next link). The HIT path hands the URL to the platform opener; it
/// is proven live in tmux (BROWSER stub), never spawned by tests.
#[test]
fn o_on_a_linkless_line_says_so_and_copy_mode_stays() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Screen;
    ui.screen = "no url on this line".into();
    ui.screen_h = 10;
    ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
        target: "ra:1.0".into(),
        pane_id: "%1".into(),
        session: "ra".into(),
        window: "1".into(),
        command: "bash".into(),
        dead: false,
    }];
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    handle_key(&mut ui, &board, key(KeyCode::F(2), KeyModifiers::NONE)).unwrap();
    assert!(ui.copy.is_some(), "F2 must enter copy mode");
    handle_key(&mut ui, &board, key(KeyCode::Char('o'), KeyModifiers::NONE)).unwrap();
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("no link under the cursor")),
        "the miss speaks: {:?}",
        ui.toasts.iter().map(|t| &t.text).collect::<Vec<_>>()
    );
    assert!(ui.copy.is_some(), "a miss must not leave copy mode");
    // The walk onto a link is the door's own motion (`w` = next word);
    // from there the hit path is live-E2E only (it spawns the opener).
    ui.screen = "see https://example.com/x here".into();
    handle_key(&mut ui, &board, key(KeyCode::Char('w'), KeyModifiers::NONE)).unwrap();
    let cp = ui.copy.expect("copy mode held");
    assert_eq!(
        crate::copy_mode::link_at(
            &ui.screen.lines().map(str::to_string).collect::<Vec<_>>(),
            cp.cursor.row,
            cp.cursor.col,
            200
        )
        .as_deref(),
        Some("https://example.com/x"),
        "the cursor parked on a URL opens it"
    );
}

/// The backward search (`?`) through the REAL router (herdr #1230's
/// contract, ported): the prompt aims UP — the commit lands on a match
/// ABOVE the cursor — and the direction is remembered: `n` repeats the
/// search's own way, `N` inverts. Before any search the legacy contract
/// holds (`n` down, `N` up = "no search yet" is the only honest answer),
/// a cancelled prompt leaves no stale aim, and a fresh `/` search resets
/// the memory to forward.
#[test]
fn the_backward_search_commits_up_and_the_repeat_rides_its_direction() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Screen;
    ui.screen = "alpha ERROR top\nbeta quiet\nalpha error bottom".into();
    ui.screen_h = 10;
    ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
        target: "ra:1.0".into(),
        pane_id: "%1".into(),
        session: "ra".into(),
        window: "1".into(),
        command: "bash".into(),
        dead: false,
    }];
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    handle_key(&mut ui, &board, key(KeyCode::F(2), KeyModifiers::NONE)).unwrap();
    assert!(ui.copy.is_some(), "F2 must enter copy mode");
    // Copy mode enters at the BOTTOM row (the live edge) — the natural
    // place to search up from.
    let cp = ui.copy.expect("entered");
    assert_eq!(cp.cursor.row, 2, "the entry cursor sits on the last line");

    // Legacy: before any search `N` has nothing to repeat — it says so.
    handle_key(&mut ui, &board, key(KeyCode::Char('N'), KeyModifiers::NONE)).unwrap();
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("no search yet")),
        "no memory yet: {:?}",
        ui.toasts.iter().map(|t| &t.text).collect::<Vec<_>>()
    );

    // The `?` prompt is born aimed up; Esc cancels it AND the aim (a
    // stale aim must not leak into a later prompt).
    handle_key(&mut ui, &board, key(KeyCode::Char('?'), KeyModifiers::NONE)).unwrap();
    assert!(
        ui.copy_search.is_some() && ui.copy_search_back,
        "? opens the up-aimed prompt"
    );
    handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
    assert!(
        ui.copy_search.is_none() && !ui.copy_search_back,
        "cancel clears the aim"
    );

    // Reopen, type a LOWERCASE needle, commit: the jump goes UP from the
    // bottom row onto the uppercase hit — smart-case matched it.
    handle_key(&mut ui, &board, key(KeyCode::Char('?'), KeyModifiers::NONE)).unwrap();
    for ch in "error".chars() {
        handle_key(&mut ui, &board, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
    }
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    let cp = ui.copy.expect("a commit keeps copy mode");
    assert!(ui.copy_last_back, "the memory carries the ? aim");
    assert_eq!(
        cp.cursor.row, 0,
        "the commit jumped UP onto the uppercase hit"
    );
    assert_eq!(ui.copy_hit, Some((0, 2)), "smart-case counted both rows");

    // `n` repeats the search's OWN way (up): strictly before row 0 wraps
    // to the last match — the bottom row.
    handle_key(&mut ui, &board, key(KeyCode::Char('n'), KeyModifiers::NONE)).unwrap();
    let cp = ui.copy.expect("copy mode held");
    assert_eq!(
        cp.cursor.row, 2,
        "`n` rides the backward memory (wraps down here)"
    );

    // `N` inverts (down): from the bottom row it wraps to the top hit.
    handle_key(&mut ui, &board, key(KeyCode::Char('N'), KeyModifiers::NONE)).unwrap();
    let cp = ui.copy.expect("copy mode held");
    assert_eq!(cp.cursor.row, 0, "`N` inverts the memory");

    // A fresh `/` search resets the memory to forward: from row 0 the
    // commit jumps DOWN, and `n` keeps walking forward (wrap).
    handle_key(&mut ui, &board, key(KeyCode::Char('/'), KeyModifiers::NONE)).unwrap();
    assert!(!ui.copy_search_back, "the / prompt is born forward");
    for ch in "error".chars() {
        handle_key(&mut ui, &board, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
    }
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    let cp = ui.copy.expect("copy mode held");
    assert!(!ui.copy_last_back, "the forward commit reset the memory");
    assert_eq!(
        cp.cursor.row, 2,
        "the forward commit jumped DOWN past the cursor"
    );
    handle_key(&mut ui, &board, key(KeyCode::Char('n'), KeyModifiers::NONE)).unwrap();
    let cp = ui.copy.expect("copy mode held");
    assert_eq!(
        cp.cursor.row, 0,
        "`n` rides the forward memory (wraps up here)"
    );
}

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

pub(crate) fn bare_ui() -> Ui {
    let (wake, _wr) = mpsc::channel::<()>(1);
    let (req, _rr) = mpsc::channel::<UiRequest>(1);
    let (job_tx, jobs) = std::sync::mpsc::channel::<JobDone>();
    let (send_tx, _send_rx) = std::sync::mpsc::sync_channel::<SendJob>(SEND_QUEUE_CAP);
    let (read_tx, _read_rx) = std::sync::mpsc::sync_channel::<ReadJob>(READ_QUEUE_CAP);
    Ui {
        own_session: None,
        board: drover_core::board::shared(),
        store: Arc::new(Store::load(std::env::temp_dir().join("drover-keys.db"))),
        wake,
        locally_failed_mail: Vec::new(),
        locally_cancelled_wf: Vec::new(),
        req,
        job_tx,
        jobs,
        send_tx,
        read_tx,
        strip_host: None,
        view: View::Hosts,
        agent_idx: 0,
        sel_id: String::new(),
        sel_name: String::new(),
        roster_seen: false,
        panes: Vec::new(),
        pane_idx: 0,
        pane_sel: None,
        pending_pane: None,
        fleet_search: None,
        screen: String::new(),
        scroll: 0,
        screen_h: 0,
        screen_w: 150,
        tree_h: 0,
        history: 0,
        input: crate::text_editor::TextEditor::new("", false),
        hist: crate::input_history::InputHistory::default(),
        direct: false,
        direct_buf: String::new(),
        clip: String::new(),
        ticks: 0,
        wf_idx: 0,
        wf_sel_id: String::new(),
        wf_filter: crate::wf_filter::WfFilter::default(),
        seen_wf: std::collections::HashMap::new(),
        wf_boot_seeded: false,
        seen_env: std::collections::HashMap::new(),
        mail_boot_seeded: false,
        hit: Hit::default(),
        wf_item_of: Vec::new(),
        tree_idx: 0,
        tree_sel: None,
        tree_offset: 0,
        expanded: std::collections::HashSet::new(),
        pane_activity: std::collections::HashMap::new(),
        fleet: Default::default(),
        prev_aim: None,
        copy: None,
        copy_search: None,
        copy_search_back: false,
        copy_last_back: false,
        copy_last: None,
        copy_hit: None,
        mouse_sel: None,
        mouse_gest: Default::default(),
        modal: None,
        detail: None,
        detail_scroll: 0,
        detail_hx: 0,
        detail_h: 0,
        card_scroll: std::collections::HashMap::new(),
        card_h: 0,
        card_agent: None,
        modal_h: 0,
        toasts: Vec::new(),
        notify_mode: crate::notify::NotifyMode::Off,
        term_caps: crate::notify::TermCaps::default(),
        notif_prev: None,
        cfg: drover_core::config::UiConfig::default(),
        scrollback: drover_core::config::DEFAULT_SCROLLBACK,
        poll_ticks: 1,
    }
}

#[test]
fn note_pane_text_tracks_change_and_detects_state() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    // silent shell command, no prompt → working
    ui.note_pane_text("id-kkk", "ra:bash.0", "bash", "kkk@host$ sleep 5", false);
    assert_eq!(
        ui.pane_state("id-kkk", "ra:bash.0"),
        Some(AgentState::Working)
    );
    // shell back at prompt, unchanged → idle
    ui.note_pane_text("id-kkk", "ra:bash.0", "bash", "kkk@host$", false);
    assert_eq!(ui.pane_state("id-kkk", "ra:bash.0"), Some(AgentState::Idle));
    // output changed since last sample → working
    ui.note_pane_text("id-kkk", "ra:bash.0", "bash", "kkk@host$\ntick 1", false);
    assert_eq!(
        ui.pane_state("id-kkk", "ra:bash.0"),
        Some(AgentState::Working)
    );
    // a question on screen → waiting
    ui.note_pane_text(
        "id-kkk", // the notes speak the id keyspace (wave 912)
        "ra:bash.0",
        "bash",
        "kkk@host$\nContinue? [y/n]",
        false,
    );
    assert_eq!(
        ui.pane_state("id-kkk", "ra:bash.0"),
        Some(AgentState::Waiting)
    );
    // dead pane → dead
    ui.note_pane_text("id-kkk", "ra:bash.0", "bash", "whatever", true);
    assert_eq!(ui.pane_state("id-kkk", "ra:bash.0"), Some(AgentState::Dead));
    // unknown pane / empty target → None
    assert_eq!(ui.pane_state("id-kkk", "nope"), None);
    assert_eq!(ui.pane_state("id-kkk", ""), None);
}

#[test]
fn a_waiting_transition_announces_one_quiet_toast() {
    // The view is Hosts in bare_ui — the operator is not watching the
    // pane, so the transition into waiting may speak.
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.note_pane_text("id-kkk", "ra:bash.0", "bash", "kkk@host$ sleep 5", false);
    let n = ui.toasts.len();
    ui.note_pane_text(
        "id-kkk", // the notes speak the id keyspace (wave 912)
        "ra:bash.0",
        "bash",
        "kkk@host$\nContinue? [y/n]",
        false,
    );
    assert_eq!(
        ui.pane_state("id-kkk", "ra:bash.0"),
        Some(AgentState::Waiting)
    );
    assert_eq!(ui.toasts.len(), n + 1, "the transition speaks once");
    let t = ui.toasts.last().unwrap();
    assert!(
        t.text.contains("ra:bash.0") && t.text.contains("waits for you"),
        "the toast names the pane: {:?}",
        t.text
    );
    assert!(
        t.text.contains("— ctrl+n goes there"),
        "the words carry the hand (the 975 grammar): {:?}",
        t.text
    );
    assert!(!t.err, "quiet — the loud red stays NEEDS YOU");
    // waiting → waiting with fresh text is the SAME transition: silence.
    ui.note_pane_text(
        "id-kkk", // the notes speak the id keyspace (wave 912)
        "ra:bash.0",
        "bash",
        "kkk@host$\nContinue? [y/n] (hit y)",
        false,
    );
    assert_eq!(ui.toasts.len(), n + 1, "no repeat while it waits");
}

#[test]
fn the_first_sighting_of_a_waiting_pane_stays_silent() {
    // A pane that was already waiting before the first peek shows its
    // ◐ from the first frame — announcing it would re-tell history.
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.note_pane_text("id-kkk", "ra:q.0", "bash", "Continue? [y/n]", false);
    assert_eq!(ui.pane_state("id-kkk", "ra:q.0"), Some(AgentState::Waiting));
    assert!(
        ui.toasts.is_empty(),
        "seed is not news: toasts={:?}",
        ui.toasts
    );
}

#[test]
fn the_watched_pane_takes_its_question_silently_and_a_sibling_speaks() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Screen;
    {
        let mut b = ui.board.blocking_write();
        b.agents.push(crate::ui::direct_mode_tests::agent("kkk"));
    }
    ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
        target: "ra:bash.0".into(),
        pane_id: "ra:bash.0".into(),
        session: "ra".into(),
        window: "0".into(),
        command: "bash".into(),
        dead: false,
    }];
    ui.agent_idx = 0;
    ui.pane_idx = 0;
    // The aimed pane takes a question: it is already in front of the
    // operator — no toast.
    ui.note_pane_text("id-kkk", "ra:bash.0", "bash", "kkk@host$ sleep 5", false);
    ui.note_pane_text(
        "id-kkk", // the notes speak the id keyspace (wave 912)
        "ra:bash.0",
        "bash",
        "kkk@host$\nContinue? [y/n]",
        false,
    );
    assert_eq!(
        ui.pane_state("id-kkk", "ra:bash.0"),
        Some(AgentState::Waiting)
    );
    assert!(
        ui.toasts.is_empty(),
        "the watched pane stays silent: toasts={:?}",
        ui.toasts
    );
    // A SIBLING pane of the same host still announces — the operator
    // is watching ra:bash.0, not ra:sib.0.
    ui.panes.push(drover_core::remote_agents_shared::PaneInfo {
        target: "ra:sib.0".into(),
        pane_id: "ra:sib.0".into(),
        session: "ra".into(),
        window: "1".into(),
        command: "bash".into(),
        dead: false,
    });
    ui.note_pane_text("id-kkk", "ra:sib.0", "bash", "kkk@host$ sleep 5", false);
    ui.note_pane_text("id-kkk", "ra:sib.0", "bash", "kkk@host$\napprove?", false);
    assert_eq!(ui.toasts.len(), 1, "the sibling pane speaks");
    assert!(
        ui.toasts[0].text.contains("ra:sib.0"),
        "the sibling is the one named: {:?}",
        ui.toasts[0].text
    );
}

#[test]
fn the_board_view_keeps_the_strip_peeks_running() {
    // Wave 787: the announce reads the peeks — a view that stops the
    // peeks stops the announce with it (found live: on the board the
    // pane took its question and nothing spoke, because the loop only
    // peeked Screen and Hosts).
    assert!(peek_covers(View::Screen));
    assert!(peek_covers(View::Hosts));
    assert!(
        peek_covers(View::Workflows),
        "the board must peek: the operator deep in the board is exactly \
             the reader the announce is for"
    );
}

#[test]
fn an_answered_question_re_arms_the_announce_without_clear() {
    // Wave 788: the strip leaves ◐ the moment the shell is back at its
    // prompt (the answered question in the history no longer holds it)
    // — and a NEW question announces again. Live before the fix: ◐
    // stuck until /clear, and no announce could ever fire twice.
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.note_pane_text(
        "id-kkk", // the notes speak the id keyspace (wave 912)
        "ra:bash.0",
        "bash",
        "kkk@host$ read -p 'a? [y/n]' x\na? [y/n]",
        false,
    );
    assert_eq!(
        ui.pane_state("id-kkk", "ra:bash.0"),
        Some(AgentState::Waiting)
    );
    assert!(ui.toasts.is_empty(), "first sighting is a seed, not news");
    ui.note_pane_text(
        "id-kkk", // the notes speak the id keyspace (wave 912)
        "ra:bash.0",
        "bash",
        "kkk@host$ read -p 'a? [y/n]' x\na? [y/n]y\ngot=y\nkkk@host$",
        false,
    );
    assert_eq!(
        ui.pane_state("id-kkk", "ra:bash.0"),
        Some(AgentState::Idle),
        "the fresh prompt is the decisive word — ◐ must not stick"
    );
    ui.note_pane_text(
        "id-kkk", // the notes speak the id keyspace (wave 912)
        "ra:bash.0",
        "bash",
        "kkk@host$ read -p 'b? [y/n]' z\nb? [y/n]",
        false,
    );
    assert_eq!(
        ui.pane_state("id-kkk", "ra:bash.0"),
        Some(AgentState::Waiting)
    );
    assert_eq!(
        ui.toasts.len(),
        1,
        "the second question speaks — the answer re-armed the announce: {:?}",
        ui.toasts
    );
}

#[test]
fn a_death_announces_loud_and_never_repeats() {
    // Wave 789: the transition into dead speaks LOUD — a workflow
    // waiting on that pane would otherwise stall silently for hours.
    // Wave 982: the loud words carry the hand (the 975 grammar — the
    // death bell slipped the 975 sweep: it is the family's "come back,
    // something needs a hand" carrier, and a fresh pane is the strip's
    // own "start one" verb).
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.notify_mode = crate::notify::NotifyMode::Osc9;
    ui.term_caps.osc9 = true;
    // The roster names the host in the words (display_name): the same
    // seed the list-reported-death test rides.
    {
        let mut b = ui.board.blocking_write();
        b.agents.push(crate::ui::direct_mode_tests::agent("kkk"));
    }
    ui.note_pane_text("id-kkk", "ra:x.0", "bash", "kkk@host$ sleep 5", false);
    assert!(ui.toasts.is_empty(), "the working seed is not news");
    ui.note_pane_text("id-kkk", "ra:x.0", "bash", "whatever", true);
    assert_eq!(ui.toasts.len(), 1, "the death speaks");
    let t = &ui.toasts[0];
    assert!(t.err, "death is the loud red");
    assert!(
        t.text.contains("ra:x.0") && t.text.contains("died"),
        "the toast names the pane: {:?}",
        t.text
    );
    assert!(
        t.text.contains("— [1] then ctrl+p starts a fresh pane"),
        "the loud words carry the hand: {:?}",
        t.text
    );
    // The pulse rides the SAME sentence (the 978 share) — the exact
    // payload pinned, pointer included (no glyph: the pulse payload
    // keeps its plain shape).
    {
        let want = crate::notify::osc9_sequence(
            "drover: ra:x.0 (kkk) died — [1] then ctrl+p starts a fresh pane",
        );
        let sink = notify_sink().lock().expect("notify sink");
        assert!(
            sink.windows(want.len()).any(|w| w == want),
            "the OSC 9 death bytes never reached the sink — sink len {}",
            sink.len()
        );
    }
    // The same death peeked again: dead→dead is the same transition.
    ui.note_pane_text("id-kkk", "ra:x.0", "bash", "whatever", true);
    assert_eq!(ui.toasts.len(), 1, "dead→dead never repeats");
}

#[test]
fn a_death_reported_by_the_list_first_announces_the_same_way() {
    // The pane-list's dead pins used to set prev=Dead SILENTLY, which
    // swallowed the death forever — the peek would then see dead→dead
    // and say nothing. Wave 789: both writers feed the one announcer.
    let mut ui = crate::ui::key_close_tests::bare_ui();
    {
        let mut b = ui.board.blocking_write();
        b.agents.push(crate::ui::direct_mode_tests::agent("kkk"));
    }
    ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
        target: "ra:gone.0".into(),
        pane_id: "ra:gone.0".into(),
        session: "ra".into(),
        window: "0".into(),
        command: "bash".into(),
        dead: false,
    }];
    ui.agent_idx = 0;
    ui.note_pane_text("id-kkk", "ra:gone.0", "bash", "kkk@host$ sleep 5", false);
    assert!(ui.toasts.is_empty(), "the alive seed is not news");
    // The LIST comes back with the pane dead — before any peek did.
    ui.drain_panes(
        "kkk".into(),
        Ok(vec![drover_core::remote_agents_shared::PaneInfo {
            target: "ra:gone.0".into(),
            pane_id: "ra:gone.0".into(),
            session: "ra".into(),
            window: "0".into(),
            command: "bash".into(),
            dead: true,
        }]),
    );
    assert_eq!(ui.toasts.len(), 1, "the list-first death speaks");
    assert!(ui.toasts[0].err, "loud, like every death");
    // The next list still carries the dead pane: the pin repeats — silence.
    ui.drain_panes(
        "kkk".into(),
        Ok(vec![drover_core::remote_agents_shared::PaneInfo {
            target: "ra:gone.0".into(),
            pane_id: "ra:gone.0".into(),
            session: "ra".into(),
            window: "0".into(),
            command: "bash".into(),
            dead: true,
        }]),
    );
    assert_eq!(ui.toasts.len(), 1, "the same death never repeats");
}

#[test]
fn a_vanish_from_the_list_announces_the_death() {
    // kill-window/exit destroy the tmux window outright — the pane
    // never reports dead=true, it just LEAVES the list. The prune used
    // to drop its state silently (found live: the kill announced
    // nothing); wave 789: the vanish IS a death and speaks.
    let mut ui = crate::ui::key_close_tests::bare_ui();
    {
        let mut b = ui.board.blocking_write();
        b.agents.push(crate::ui::direct_mode_tests::agent("kkk"));
    }
    ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
        target: "ra:gone.0".into(),
        pane_id: "ra:gone.0".into(),
        session: "ra".into(),
        window: "0".into(),
        command: "bash".into(),
        dead: false,
    }];
    ui.agent_idx = 0;
    ui.note_pane_text("id-kkk", "ra:gone.0", "bash", "kkk@host$ sleep 5", false);
    assert!(ui.toasts.is_empty(), "the alive seed is not news");
    // The next list no longer carries the pane at all:
    ui.drain_panes("kkk".into(), Ok(vec![]));
    assert_eq!(ui.toasts.len(), 1, "the vanish speaks");
    assert!(ui.toasts[0].err, "loud, like every death");
    assert!(
        ui.toasts[0].text.contains("ra:gone.0") && ui.toasts[0].text.contains("died"),
        "{:?}",
        ui.toasts[0].text
    );
    // The state left with the pane: further lists have nothing to speak of.
    ui.drain_panes("kkk".into(), Ok(vec![]));
    assert_eq!(ui.toasts.len(), 1, "a vanished pane does not die twice");
}

#[test]
fn a_typed_marker_never_announces_a_question() {
    // Wave 790: the shell ECHOES the operator's typing — a marker
    // inside the typed line is not a question, and the announce never
    // speaks for it (found live: `grep 'approve' …` held ◐ and
    // announced while the command ran silently).
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.note_pane_text(
        "id-kkk", // the notes speak the id keyspace (wave 912)
        "ra:sh.0",
        "bash",
        "kkk@host$ grep 'approve' todo.txt",
        false,
    );
    assert_eq!(
        ui.pane_state("id-kkk", "ra:sh.0"),
        Some(AgentState::Working)
    );
    assert!(
        ui.toasts.is_empty(),
        "the typed marker is not a question: {:?}",
        ui.toasts
    );
    // the program's OWN printed question still announces.
    ui.note_pane_text(
        "id-kkk", // the notes speak the id keyspace (wave 912)
        "ra:sh.0",
        "bash",
        "kkk@host$ grep 'approve' todo.txt\napprove the retry?",
        false,
    );
    assert_eq!(
        ui.pane_state("id-kkk", "ra:sh.0"),
        Some(AgentState::Waiting)
    );
    assert_eq!(ui.toasts.len(), 1, "the printed question speaks");
}

fn esc() -> KeyEvent {
    let mut k = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
    k.kind = KeyEventKind::Press;
    k
}

fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
    let mut k = KeyEvent::new(code, mods);
    k.kind = KeyEventKind::Press;
    k
}

/// Wave 637 (live find 636): HELP documents "ctrl+e (or End) snap to
/// live", but `screen_keys` never handled `KeyCode::End` — a documented
/// key that did nothing. The frame must not lie: End snaps exactly like
/// ctrl+e and never leaks into the agent's input line.
#[test]
fn end_snaps_the_screen_to_live_and_never_leaks_into_the_input() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Screen;
    ui.screen = (1..=30)
        .map(|i| format!("line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    ui.screen_h = 10;
    ui.scroll_by(i32::from(ui.max_scroll()));
    assert!(ui.scroll > 0, "precondition: scrolled back");
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, key(KeyCode::End, KeyModifiers::NONE)).unwrap();
    assert_eq!(ui.scroll, 0, "End snaps to live");
    assert!(
        ui.input.as_str().is_empty(),
        "End never types into the input line"
    );
    assert!(ui.modal.is_none(), "End opens nothing");
    // ctrl+e stays the same snap (pair regression on the same arm).
    ui.scroll_by(i32::from(ui.max_scroll()));
    assert!(ui.scroll > 0, "scrolled back again");
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('e'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert_eq!(ui.scroll, 0, "ctrl+e unchanged");
}

/// Wave 1047 (the 637 class): ctrl+b/f are ADVERTISED word steps — the F1
/// help ("ctrl+b/f word step"), the README's input-line row, and the
/// router's own arm ("the editor takes it in both regimes") — and the
/// editor refused them: the router fed the editor, the editor's
/// `_ => handled = false` dropped the key, the caret stood still. A
/// documented dead key on the product's main keyboard. The pin holds the
/// REAL grammar through the REAL router: with a draft the caret steps
/// words and NOTHING else moves (the fleet/pane aim stays — the
/// no-switch-under-a-draft rule); on an empty line the keys change
/// nothing at all (no browse, no fleet switch, no typing).
#[test]
fn ctrl_b_f_word_step_moves_the_caret_and_never_the_fleet() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Screen;
    ui.screen = "PINBODY".into();
    ui.screen_h = 10;
    ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
        target: "ra:1.0".into(),
        pane_id: "%1".into(),
        session: "ra".into(),
        window: "1".into(),
        command: "bash".into(),
        dead: false,
    }];
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    // A draft on the line: the editor owns ctrl+b/f — the caret steps
    // words, the pane aim (and the view, and the text) stay put.
    for ch in "two words here".chars() {
        handle_key(&mut ui, &board, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
    }
    assert_eq!(
        ui.input.as_str(),
        "two words here",
        "the draft rode in whole"
    );
    assert_eq!(
        ui.input.cursor(),
        ui.input.as_str().len(),
        "caret at the tail"
    );
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('b'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert_eq!(
        &ui.input.as_str()[ui.input.cursor()..],
        "here",
        "ctrl+b stepped to the word's head"
    );
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('b'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert_eq!(
        &ui.input.as_str()[ui.input.cursor()..],
        "words here",
        "the second b crossed the space"
    );
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('f'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert_eq!(
        &ui.input.as_str()[ui.input.cursor()..],
        " here",
        "ctrl+f stepped to the word's end"
    );
    assert_eq!(ui.pane_idx, 0, "the pane aim never moved");
    assert_eq!(ui.view, View::Screen, "no view switch under a draft");
    // The empty line: the router's arm feeds the editor in BOTH regimes —
    // and the editor's word step on an empty line is an honest no-op (no
    // pane browse, no fleet move, no stray typing).
    handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
    assert!(ui.input.as_str().is_empty(), "esc cleared the draft");
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('b'), KeyModifiers::CONTROL),
    )
    .unwrap();
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('f'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert!(
        ui.input.as_str().is_empty(),
        "b/f on an empty line type nothing"
    );
    assert_eq!(ui.pane_idx, 0, "the empty line's b/f never browses panes");
    assert_eq!(ui.view, View::Screen, "no view switch on the empty regime");
}

/// The 726 live find: the board's `/` filter is a typing context, but
/// the global digit arm ran first — `w726` lost the `2` (same view,
/// invisible) and `1` yanked the console to [screen] mid-word. While
/// the filter types, digits are QUERY TEXT; with the filter closed
/// they jump views (the unchanged contract).
#[test]
fn digits_type_into_the_board_filter_instead_of_switching_views() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Workflows;
    ui.wf_filter.typing = true;
    let board = ui.board.blocking_read().clone();
    for ch in ['1', '2', '3'] {
        handle_key(&mut ui, &board, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
        assert_eq!(
            ui.view,
            View::Workflows,
            "`{ch}` must not switch the view while the filter types"
        );
        assert!(
            ui.wf_filter.text().contains(ch),
            "`{ch}` must land in the filter query"
        );
        assert!(ui.wf_filter.typing, "typing stays on");
    }
    // Esc closes the filter (the honest exit) — and THEN the digits
    // jump views again.
    handle_key(&mut ui, &board, esc()).unwrap();
    assert!(!ui.wf_filter.typing, "esc leaves the filter");
    handle_key(&mut ui, &board, key(KeyCode::Char('3'), KeyModifiers::NONE)).unwrap();
    assert_eq!(ui.view, View::Hosts, "closed filter: digits jump again");
}

/// Wave 637 (live find 636): the footer said "2 workflows" — a literal
/// from the first commit, never wired to the board (0 on the board, 2 in
/// the footer). The footer is the keys of the moment; the honest counts
/// live in the header (hosts · active · needs-you). The pin: keys render,
/// counts don't.
#[test]
fn the_screen_footer_carries_keys_not_counts() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let board = ui.board.blocking_read().clone();
    let backend = ratatui::backend::TestBackend::new(150, 44);
    let mut term = ratatui::Terminal::new(backend).unwrap();
    term.draw(|f| render(f, &board, &mut ui)).unwrap();
    let buf = term.backend().buffer();
    let footer: String = (0..150).map(|x| buf[(x, 43)].symbol()).collect();
    assert!(
        footer.contains("ctrl+q quit"),
        "the keys footer renders: {footer}"
    );
    assert!(
        !footer.contains("workflows"),
        "no counts in the keys footer: {footer}"
    );
}

/// Wave 650 (live find, NEEDS YOU under load): four parked runs made the
/// badge "!! 4 need you" — a pluralized one-off while every other surface
/// (toasts, the OSC9 notification, the screen-view box, README) keeps the
/// fixed phrase. The badge is THE alarm: it says needs you, the same way,
/// at any count.
#[test]
fn the_badge_says_needs_you_at_any_count() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let now = drover_core::now_ms();
    let mk = |id: &str, name: &str| drover_core::workflow::Workflow {
        id: id.into(),
        name: name.into(),
        sources: Vec::new(),
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        prompt: "p".into(),
        verify: None,
        max_iterations: 1,
        require_gate: true,
        state: "needs_human".into(),
        iterations: 0,
        fired_task: None,
        note: None,
        created_at: now,
        state_changed_at: now,
        wake_at: None,
        fired_task_status: None,
    };
    {
        let mut b = ui.board.blocking_write();
        b.workflows = vec![
            mk("a", "w650a"),
            mk("b", "w650b"),
            mk("c", "w650c"),
            mk("m", "w650m"),
        ];
    }
    let board = ui.board.blocking_read().clone();
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 44)).unwrap();
    term.draw(|f| render(f, &board, &mut ui)).unwrap();
    let buf = term.backend().buffer();
    let header: String = (0..150).map(|x| buf[(x, 0)].symbol()).collect();
    assert!(
        header.contains("!! 4 needs you"),
        "the fixed phrase at any count: {header}"
    );
    assert!(
        !header.contains("4 need you"),
        "no pluralized one-off: {header}"
    );
}

/// Wave 637 (live find 636): README, the host card title and the [3]
/// footer document `m model`; HELP (F1) omitted it. The discoverability
/// surface must carry the same verb set as the surfaces it explains.
#[test]
fn help_documents_every_hosts_view_verb() {
    for verb in [
        "m model",
        "K key",
        "d re-scan",
        "/ search",
        "S search the whole fleet",
    ] {
        assert!(crate::help::HELP.contains(verb), "HELP carries `{verb}`");
    }
}

/// Wave 640 (live find): the arm form's popup was a static 14 rows while
/// its content wraps to 15–17 — on the STANDARD 150×44 a gated re-arm
/// (`R` on an ended gated workflow) hid the gate row below the fold at
/// focus 0, the very field that says a human must approve. The popup
/// now sizes itself from its rows' wrap math (`form_height`).
#[test]
fn the_gated_rearm_form_shows_its_gate_row_at_the_standard_size() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    ui.view = View::Workflows;
    ui.modal = Some(Modal::ArmForm(ArmFormData {
        field: 0,
        name: TextEditor::from("w640-base"),
        dst: TextEditor::from("local"),
        prompt: TextEditor::from("reply with the single token BASE640_OK and nothing else"),
        verify: TextEditor::new("", true),
        verify_on: TextEditor::new("", true),
        max_iter: TextEditor::from("1"),
        wake_in: TextEditor::new("", true),
        join_any: false,
        gate: true,
        src: TextEditor::new("", true),
    }));
    let frame = form_frame(&mut ui);
    assert!(
        frame.contains("gate    YES — parked for a human"),
        "the gate row renders without any scrolling:\n{frame}"
    );
}

/// Same class: the fresh arm form (gate off) fits entirely too — the
/// submit hint used to be the budget's first casualty even at 150×44.
#[test]
fn the_fresh_arm_form_shows_its_submit_hint() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    ui.view = View::Workflows;
    ui.modal = Some(Modal::ArmForm(ArmFormData {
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
    }));
    let frame = form_frame(&mut ui);
    assert!(
        frame.contains("tab next · ⏎ arm · ctrl+j newline · esc cancel"),
        "the submit hint renders at the standard size:\n{frame}"
    );
}

/// The other stretched popups carry their tails too: the pane form's
/// "name optional (defaults to the cli)" and the key form's "esc
/// cancel" were the fold's regular victims at the static heights.
#[test]
fn the_pane_and_key_forms_show_their_tail_hints() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    ui.view = View::Screen;
    ui.modal = Some(Modal::PaneForm {
        field: 0,
        agent: TextEditor::from("local"),
        name: TextEditor::new("", true),
        cwd: crate::text_editor::TextEditor::new("", true),
        cli_idx: 0,
        clis: vec![0],
        job: None,
    });
    let frame = form_frame(&mut ui);
    assert!(
        frame.contains("name optional (defaults to") && frame.contains("the cli)"),
        "the pane form's name hint renders (wrapped):\n{frame}"
    );
    ui.modal = Some(Modal::KeyForm {
        agent: "local".into(),
        kind: AgentKind::Opencode,
        provider: "openrouter".into(),
        value: TextEditor::new("", true),
        path: "/home/kkk/.local/share/opencode/auth.json".into(),
    });
    let frame = form_frame(&mut ui);
    assert!(
        frame.contains("esc cancel"),
        "the key form's esc hint renders:\n{frame}"
    );
}

/// Wave 804: the key form's editor renders BULLETS — the hint
/// "(shown masked: the key never renders in full)" used to lie (the
/// raw text rode form_line and the whole secret sat in the frame).
/// Pinned through a REAL frame render, paste included.
#[test]
fn the_key_form_never_renders_the_secret() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    ui.modal = Some(Modal::KeyForm {
        agent: "local".into(),
        kind: AgentKind::Opencode,
        provider: "openrouter".into(),
        value: TextEditor::from("sk-abc123def456ghi789"),
        path: "/home/kkk/.local/share/opencode/auth.json".into(),
    });
    let frame = form_frame(&mut ui);
    assert!(
        !frame.contains("abc123def456"),
        "the secret leaks into the frame:\n{frame}"
    );
    assert!(
        !frame.contains("sk-"),
        "the key's head leaks into the frame:\n{frame}"
    );
    assert!(
        frame.matches('•').count() >= 21,
        "one bullet per character of the key:\n{frame}"
    );
    assert!(
        frame.contains("(shown masked: the key never renders in full)"),
        "the hint stays:\n{frame}"
    );
}

/// Wave 642 (live find 641): the pickers sat in the PERCENT bucket
/// (`centered(60, 50)`) and a percent height clips the modal's OWN
/// rows when the content grows — the src picker's keys line was below
/// the fold at the STANDARD 150×44. Heights are now content-sized
/// (`picker_popup`); the elastic scrollers keep the percent bucket.
#[test]
fn the_src_picker_shows_its_keys_line_at_the_standard_size() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    ui.view = View::Workflows;
    let mut form = ArmFormData {
        field: 8,
        name: TextEditor::new("", true),
        dst: TextEditor::from("local"),
        prompt: TextEditor::new("", true),
        verify: TextEditor::new("", true),
        verify_on: TextEditor::new("", true),
        max_iter: TextEditor::new("", true),
        wake_in: TextEditor::new("", true),
        join_any: false,
        gate: false,
        src: TextEditor::new("", true),
    };
    form.dst = TextEditor::from("local");
    ui.modal = Some(Modal::SrcPicker(SrcPickerState {
        form,
        agent: "local".into(),
        hosts: vec!["local".into()],
        host_idx: 0,
        tasks: (0..40u16)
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
            .collect(),
        picked: vec![],
        cursor: 0,
        query: TextEditor::new("", true),
        typing: false,
        win: 0,
    }));
    let frame = form_frame(&mut ui);
    assert!(
        frame.contains("PgUp/PgDn page"),
        "the src picker's keys line renders (the 641 live find):\n{frame}"
    );
}

/// Same class, the other three fixed-content modals: the dialogs tail
/// counter, the model hint and the confirm keys all fit their popup
/// now — and stay visible when the terminal is SHORTER than the old
/// percent would have cared about.
#[test]
fn the_dialogs_models_and_confirm_modals_fit_their_rows() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    ui.view = View::Hosts;
    use drover_core::remote_agents_shared::SessionMeta;
    let mk = |id: &str| SessionMeta {
        provider: "opencode".into(),
        id: id.into(),
        title: format!("dialog {id}"),
        updated: 0,
        cwd: Some("/tmp".into()),
        resumable: true,
    };
    let sessions: Vec<SessionMeta> = (0..40).map(|i| mk(&format!("s{i}"))).collect();
    ui.modal = Some(Modal::DialogPicker {
        query: crate::text_editor::TextEditor::new("", false),
        typing: false,
        win: 0,
        agent: "local".into(),
        agent_id: "aid".into(),
        sessions,
        active: vec![],
        cursor: 0,
    });
    let frame = form_frame(&mut ui);
    assert!(
        frame.contains("… 14 of 40"),
        "the dialogs tail renders in the popup:\n{frame}"
    );
    ui.modal = Some(Modal::ModelPicker(crate::model_picker::ModelPickerState {
        path: String::new(),
        query: crate::text_editor::TextEditor::new("", false),
        typing: false,
        win: 0,
        agent: "local".into(),
        kind: AgentKind::Opencode,
        models: (0..30).map(|i| format!("opencode/model-{i:02}")).collect(),
        current: None,
        cursor: 0,
        job: None,
    }));
    let frame = form_frame(&mut ui);
    assert!(
        frame.contains("a letter jumps to its first match · / filters the list"),
        "the model picker's hint renders:\n{frame}"
    );
    ui.modal = Some(Modal::Confirm {
        question: "cancel workflow 'w642'?".into(),
        then_do: Box::new(Action::CancelWorkflow {
            id: "w642".into(),
            name: "w642".into(),
        }),
        restore: None,
    });
    let frame = form_frame(&mut ui);
    assert!(
        frame.contains("y yes · any other key no") && frame.contains("cancel workflow 'w642'?"),
        "the confirm question and keys render:\n{frame}"
    );
}

/// Wave 944 (the screen's x-word reaches the info reader): the help's
/// hand-wrapped lines SLICE at narrow widths and the tails are
/// unreachable (the help has no horizontal reader) — an unstated cut
/// hides content forever. The title names the cut (` x{N}+`, the
/// screen's badge word) whenever any info row exceeds the slice.
/// Wave 945 restored the hand-wrap contract (every line ≤ 72): the
/// STANDARD slice (73) now fits the real help and reads bare — the
/// badge speaks only where the geometry is genuinely below contract
/// (60 cols → slice 55 < 72).
#[test]
fn the_info_title_speaks_the_crop_at_narrow_geometry() {
    let (mut ui, _cap) = direct_mode_tests::ui_with_engine();
    ui.modal = Some(Modal::Info {
        title: " help ".into(),
        body: crate::help::HELP.into(),
        scroll: 0,
        filter: None,
        applied: String::new(),
    });
    let wide = form_frame_at(&mut ui, 150, 44);
    let total = crate::help::HELP.lines().count();
    assert!(
        wide.contains(&format!("┌ help  ▕ 1-18 of {total}─")),
        "the standard help honors the wrap contract (≤72 ≤ slice 73) and speaks \
         its reading position (the 884 family — the window is named):\n{wide}"
    );
    let narrow = form_frame_at(&mut ui, 60, 16);
    // The full render's modal body is the frame minus the rails (60×14):
    // the popup clamps to 12 (inner 10), the body window is 9 + footer.
    assert!(
        narrow.contains(&format!(" help  ▕ 1-9 of {total} x55+")),
        "below contract the cut is named with the family x-word, the position \
         rides the shrunken window:\n{narrow}"
    );
    // A body that fits both ways reads bare — the badge never lies.
    ui.modal = Some(Modal::Info {
        title: " help ".into(),
        body: "short body".into(),
        scroll: 0,
        filter: None,
        applied: String::new(),
    });
    let bare = form_frame_at(&mut ui, 150, 44);
    assert!(
        bare.contains("┌ help ─"),
        "a fitting info reads bare:\n{bare}"
    );
}

/// Wave 644 (live find): the palette was the LAST fixed-content modal in
/// the percent bucket (`centered(44, 50)`): at the STANDARD 150×44 the
/// popup carried ~8 dead rows under its hint, and on a short terminal
/// `j` could move the cursor onto items the fold had clipped (blind
/// Enter). The popup sizes from its own rows now (`popup_height`) — the
/// hint is the last inner row, the border hugs it.
/// The palette popup hugs its rows at the standard size (wave 644 —
/// the 642 lesson's last straggler): the popup sizes from its own rows
/// now (`popup_height`) — the hint is the last inner row, the border
/// hugs it.
#[test]
fn the_palette_popup_hugs_its_rows_at_the_standard_size() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    ui.view = View::Workflows;
    ui.modal = Some(Modal::Palette {
        items: crate::palette::cmds_for(true),
        query: crate::text_editor::TextEditor::default(),
        cursor: 0,
    });
    let frame = form_frame(&mut ui);
    let lines: Vec<&str> = frame.lines().collect();
    let (hint_row, hint_col) = lines
        .iter()
        .enumerate()
        .find_map(|(i, l)| {
            l.find("type to filter")
                .map(|b| (i, l[..b].chars().count()))
        })
        .expect("the palette hint renders at 150x44");
    // The width is the same elastic 44% the geometry arm computes; the
    // hint is the popup's last inner row, so the row below is the
    // popup's own bottom border (before the fix, percent rows sat
    // between them).
    let w = crate::palette::popup_width(150) as usize;
    let chars: Vec<char> = lines[hint_row + 1].chars().collect();
    let x = hint_col - 1; // the popup's left border (rows start one col in)
    assert_eq!(chars[x], '└', "the border hugs the hint:\n{frame}");
    assert_eq!(chars[x + w - 1], '┘', "the border hugs the hint:\n{frame}");
    assert!(
        chars[x + 1..x + w - 1].iter().all(|&c| c == '─'),
        "the border hugs the hint (no dead rows below):\n{frame}"
    );
}

/// Wave 645 (live find): on a NARROW terminal the pickers' elastic
/// percent width cut their own header hints mid-phrase — the palette
/// lost its `close` (`…⏎ run · esc`), the dialogs and model hints
/// wrapped onto a second line. The popup width now fits the popup's
/// own rows (the elastic percent is only the floor): at 100×26 every
/// hint renders whole, on one line.
#[test]
fn the_picker_hints_survive_a_narrow_terminal() {
    use drover_core::remote_agents_shared::SessionMeta;
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    ui.view = View::Hosts;

    ui.modal = Some(Modal::Palette {
        items: crate::palette::cmds_for(true),
        query: crate::text_editor::TextEditor::default(),
        cursor: 0,
    });
    let frame = form_frame_at(&mut ui, 100, 26);
    assert!(
        frame.contains("⏎ run · esc close"),
        "the palette hint renders whole at 100x26:\n{frame}"
    );

    let mk = |id: &str| SessionMeta {
        provider: "opencode".into(),
        id: id.into(),
        title: "(без названия)".into(),
        updated: 1,
        cwd: None,
        resumable: true,
    };
    ui.modal = Some(Modal::DialogPicker {
        query: crate::text_editor::TextEditor::new("", false),
        typing: false,
        win: 0,
        agent: "local".into(),
        agent_id: "aid".into(),
        sessions: (0..40).map(|i| mk(&format!("s{i}"))).collect(),
        active: vec![],
        cursor: 0,
    });
    let frame = form_frame_at(&mut ui, 100, 26);
    assert!(
        frame.contains("g/G ends · ⏎ resume · esc cancel"),
        "the dialogs hint renders whole at 100x26:\n{frame}"
    );

    ui.modal = Some(Modal::ModelPicker(crate::model_picker::ModelPickerState {
        path: String::new(),
        query: crate::text_editor::TextEditor::new("", false),
        typing: false,
        win: 0,
        agent: "local".into(),
        kind: AgentKind::Opencode,
        models: (0..30).map(|i| format!("opencode/model-{i:02}")).collect(),
        current: None,
        cursor: 0,
        job: None,
    }));
    let frame = form_frame_at(&mut ui, 100, 26);
    assert!(
        frame.contains("⏎ set · esc cancel"),
        "the model hint renders whole at 100x26:\n{frame}"
    );
}

/// Wave 643: the history-search hits page like every other list (the
/// wave-10 pattern via `page_cursor`): PgUp/PgDn move HITS_VISIBLE rows
/// with a clamp, g/G jump the ends, ⏎/esc keep their contracts. On the
/// real `handle_key` routing.
#[test]
fn search_hits_page_jump_and_keep_their_contracts() {
    use drover_core::remote_agents_shared::SessionSearchHit;
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    ui.view = View::Workflows;
    let mk = |i: usize| SessionSearchHit {
        provider: "opencode".into(),
        session_id: format!("s{i}"),
        title: format!("dialog {i}"),
        role: "user".into(),
        snippet: format!("match {i}"),
        ts: None,
        seq: i as u32,
        score: 1.0,
        match_count: 1,
        cwd: None,
    };
    let hits: Vec<SessionSearchHit> = (0..30).map(mk).collect();
    let board = ui.board.blocking_read().clone();
    let open = |ui: &mut Ui, cursor: usize| {
        ui.modal = Some(Modal::SearchHits {
            agent: "local".into(),
            hits: hits.clone(),
            cursor,
            win: 0,
        });
    };
    let cursor_of = |ui: &Ui| match &ui.modal {
        Some(Modal::SearchHits { cursor, .. }) => *cursor,
        other => panic!("the hits stay, got {other:?}"),
    };
    open(&mut ui, 0);
    handle_key(&mut ui, &board, key(KeyCode::PageDown, KeyModifiers::NONE)).unwrap();
    assert_eq!(
        cursor_of(&ui),
        crate::transcript::HITS_VISIBLE,
        "one page down"
    );
    open(&mut ui, 29);
    handle_key(&mut ui, &board, key(KeyCode::PageDown, KeyModifiers::NONE)).unwrap();
    assert_eq!(cursor_of(&ui), 29, "clamped at the last hit");
    open(&mut ui, 29);
    handle_key(&mut ui, &board, key(KeyCode::Char('g'), KeyModifiers::NONE)).unwrap();
    assert_eq!(cursor_of(&ui), 0, "g = first hit");
    open(&mut ui, 0);
    handle_key(&mut ui, &board, key(KeyCode::Char('G'), KeyModifiers::NONE)).unwrap();
    assert_eq!(cursor_of(&ui), 29, "G = last hit");
    open(&mut ui, 5);
    handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
    assert!(ui.modal.is_none(), "esc still closes the hits");
}

/// Full-frame text of the standard 150×44 stand with the current modal.
fn form_frame(ui: &mut Ui) -> String {
    form_frame_at(ui, 150, 44)
}

/// Full-frame text at an arbitrary size (the narrow-terminal pins of
/// wave 645 live at 100×26).
fn form_frame_at(ui: &mut Ui, w: u16, h: u16) -> String {
    let board = ui.board.blocking_read().clone();
    let backend = ratatui::backend::TestBackend::new(w, h);
    let mut term = ratatui::Terminal::new(backend).unwrap();
    term.draw(|f| render(f, &board, ui)).unwrap();
    let buf = term.backend().buffer();
    (0..h)
        .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

fn modals() -> Vec<(&'static str, Modal)> {
    vec![
        (
            "PaneForm",
            Modal::PaneForm {
                field: 0,
                agent: TextEditor::from("local"),
                name: TextEditor::new("", true),
                cwd: crate::text_editor::TextEditor::new("", true),
                cli_idx: 0,
                clis: vec![0],
                job: None,
            },
        ),
        (
            "ArmForm",
            Modal::ArmForm(ArmFormData {
                join_any: false,
                field: 0,
                name: TextEditor::new("", true),
                dst: TextEditor::new("", true),
                prompt: TextEditor::new("", true),
                verify: TextEditor::new("", true),
                verify_on: TextEditor::new("", true),
                max_iter: TextEditor::new("", true),
                wake_in: TextEditor::new("", true),
                gate: false,
                src: TextEditor::new("", true),
            }),
        ),
        (
            "SendForm",
            Modal::SendForm {
                field: 0,
                to: TextEditor::from("local"),
                topic: TextEditor::new("", true),
                payload: TextEditor::new("", true),
                inbox_return: None,
            },
        ),
        (
            "ModelPicker",
            Modal::ModelPicker(crate::model_picker::ModelPickerState {
                path: String::new(),
                agent: "local".into(),
                kind: AgentKind::Opencode,
                models: vec!["openrouter/x".into(), "openrouter/y".into()],
                current: None,
                cursor: 0,
                job: None,
                query: crate::text_editor::TextEditor::new("", false),
                typing: false,
                win: 0,
            }),
        ),
        (
            "ModelPicker (loading)",
            Modal::ModelPicker(crate::model_picker::ModelPickerState {
                path: String::new(),
                agent: "local".into(),
                kind: AgentKind::Opencode,
                models: Vec::new(),
                current: None,
                cursor: 0,
                job: Some(9),
                query: crate::text_editor::TextEditor::new("", false),
                typing: false,
                win: 0,
            }),
        ),
        (
            "KeyForm",
            Modal::KeyForm {
                agent: "local".into(),
                kind: AgentKind::Opencode,
                provider: "openrouter".into(),
                value: TextEditor::new("", true),
                path: "/home/kkk/.local/share/opencode/auth.json".into(),
            },
        ),
        (
            "ModelForm",
            Modal::ModelForm {
                path: String::new(),
                agent: "local".into(),
                kind: AgentKind::Opencode,
                value: TextEditor::new("", true),
            },
        ),
        (
            "DialogPicker",
            Modal::DialogPicker {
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
                query: crate::text_editor::TextEditor::new("", false),
                typing: false,
                win: 0,
            },
        ),
        (
            "ResumeForm",
            Modal::ResumeForm {
                agent: "local".into(),
                provider: "opencode".into(),
                id: "ses_1".into(),
                title: "t".into(),
                prompt: TextEditor::new("", true),
            },
        ),
        (
            "SearchForm",
            Modal::SearchForm {
                agent: "local".into(),
                query: TextEditor::new("", true),
            },
        ),
        (
            "SearchHits",
            Modal::SearchHits {
                agent: "local".into(),
                hits: vec![],
                cursor: 0,
                win: 0,
            },
        ),
        (
            "FleetSearchForm",
            Modal::FleetSearchForm {
                query: TextEditor::new("", true),
            },
        ),
        (
            "FleetHits",
            Modal::FleetHits {
                rows: vec![crate::fleet_search::FleetRow {
                    agent: "local".into(),
                    hit: sample_hit(),
                }],
                cursor: 0,
                notes: Vec::new(),
                win: 0,
            },
        ),
        // FleetTranscript is deliberately absent (like TranscriptView /
        // SrcPicker): Esc goes BACK to the fleet hits — "still a modal"
        // is the contract there, pinned by a dedicated routing test.
        (
            "Confirm",
            Modal::Confirm {
                question: "sure?".into(),
                then_do: Box::new(Action::CancelWorkflow {
                    id: "x".into(),
                    name: "x".into(),
                }),
                restore: None,
            },
        ),
        (
            "Info",
            Modal::Info {
                title: "t".into(),
                body: "b".into(),
                scroll: 0,
                filter: None,
                applied: String::new(),
            },
        ),
        (
            "TaskTranscript",
            Modal::TaskTranscript {
                verify: Vec::new(),
                wf_id: None,
                verify_ts: 0,
                wf_name: "w".into(),
                agent: "local".into(),
                task: Some(sample_task()),
                scroll: 0,
                hx: 0,
                at_tail: false,
                receipt: None,
                job: None,
                restore: None,
                filter: None,
                applied: String::new(),
                history: Vec::new(),
                hcur: 0,
            },
        ),
        (
            "TaskTranscript (loading)",
            Modal::TaskTranscript {
                verify: Vec::new(),
                wf_id: None,
                verify_ts: 0,
                wf_name: "w".into(),
                agent: "local".into(),
                task: None,
                scroll: 0,
                hx: 0,
                at_tail: false,
                receipt: None,
                job: Some(9),
                restore: None,
                filter: None,
                applied: String::new(),
                history: Vec::new(),
                hcur: 0,
            },
        ),
        (
            "Inbox",
            Modal::Inbox {
                mail: Vec::new(),
                cursor: 0,
                query: crate::text_editor::TextEditor::default(),
                typing: false,
            },
        ),
        (
            "EnvelopeDetail",
            Modal::EnvelopeDetail {
                env: drover_core::envelope::Envelope {
                    id: "e".into(),
                    to_agent: "local".into(),
                    topic: "t".into(),
                    payload: "p".into(),
                    from: "drover-kkk".into(),
                    state: "replied".into(),
                    task_id: None,
                    reply: Some("r".into()),
                    created_at: 1,
                    delivered_at: None,
                    delivery_note: None,
                },
                scroll: 0,
                hx: 0,
                row: 0,
                query: crate::text_editor::TextEditor::default(),
            },
        ),
        (
            "Palette",
            Modal::Palette {
                items: palette::workflow_cmds(),
                query: crate::text_editor::TextEditor::default(),
                cursor: 0,
            },
        ),
        (
            "Navigator",
            Modal::Navigator {
                query: crate::text_editor::TextEditor::default(),
                cursor: 0,
            },
        ),
        (
            "Journal",
            Modal::Journal {
                can_stop: false,
                can_read: false,
                entries: vec![
                    drover_core::board::JournalLine {
                        t: 0,
                        agent: Some("kkk".into()),
                        line: "host joined".into(),
                    },
                    drover_core::board::JournalLine {
                        t: 0,
                        agent: None,
                        line: "connected · session ab12".into(),
                    },
                ],
                query: crate::text_editor::TextEditor::default(),
                cursor: 0,
                hx: 0,
            },
        ),
        ("Settings", Modal::Settings),
        (
            "HostDiag",
            Modal::HostDiag {
                name: "kkk".into(),
                job: 1,
                res: Some(Ok("wire answered in 12 ms\n\nup 2 days".into())),
            },
        ),
    ]
}

fn sample_task() -> drover_core::remote_agents_shared::AutonomousTask {
    drover_core::remote_agents_shared::AutonomousTask {
        id: "t-1".into(),
        initiator: None,
        prompt: "p".into(),
        status: drover_core::remote_agents_shared::TaskStatus::Done,
        result: Some("all green".into()),
        error: None,
        created_at: 0,
        started_at: None,
        finished_at: None,
        exit_code: Some(0),
    }
}

fn sample_hit() -> drover_core::remote_agents_shared::SessionSearchHit {
    drover_core::remote_agents_shared::SessionSearchHit {
        provider: "opencode".into(),
        session_id: "s1".into(),
        title: "dialog".into(),
        role: "user".into(),
        snippet: "match".into(),
        ts: None,
        seq: 0,
        score: 1.0,
        match_count: 1,
        cwd: None,
    }
}

#[test]
fn esc_closes_every_modal_for_real() {
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    for (name, modal) in modals() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.modal = Some(modal);
        let m = ui.modal.clone().unwrap();
        modal_key(&mut ui, &board, m, &esc()).unwrap();
        let still_open = ui.modal.is_some();
        // Esc on a transcript goes BACK to the hits (still a modal), Esc
        // on the src picker (P3 #10) goes BACK to the arm form (the
        // typed fields are carried — never dropped), and Esc on the
        // envelope detail (wave 62) goes BACK to the inbox (the mail
        // list re-derives from the board) — the three deliberate
        // exceptions, and none is in this list.
        if name == "EnvelopeDetail" {
            assert!(
                matches!(ui.modal, Some(Modal::Inbox { .. })),
                "{name}: Esc returns to the inbox (the documented exception)"
            );
            continue;
        }
        assert!(
            !still_open,
            "{name}: Esc must close the modal, it stayed open"
        );
    }
}

#[test]
fn esc_exits_copy_mode_for_real() {
    // Same guard class as modals: a copy-mode state that survives Esc
    // would eat every key on the screen view ("dead keyboard").
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Screen;
    ui.screen = "hello world\nsecond line".into();
    ui.screen_h = 10;
    ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
        target: "ra:1.0".into(),
        pane_id: "%1".into(),
        session: "ra".into(),
        window: "1".into(),
        command: "bash".into(),
        dead: false,
    }];
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    // Enter with ctrl+y on the screen view.
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('y'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert!(ui.copy.is_some(), "ctrl+y must enter copy mode");
    // Movement does NOT leak into pane input, and does not exit.
    handle_key(&mut ui, &board, key(KeyCode::Char('j'), KeyModifiers::NONE)).unwrap();
    assert!(ui.copy.is_some());
    assert!(
        ui.input.as_str().is_empty(),
        "copy mode must not type into the pane"
    );
    // Esc closes it for real.
    handle_key(&mut ui, &board, esc()).unwrap();
    assert!(ui.copy.is_none(), "Esc must exit copy mode");
    // And ordinary typing works again afterwards.
    handle_key(&mut ui, &board, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
    assert_eq!(ui.input.as_str(), "x");
}

#[test]
fn copy_search_jumps_repeats_and_esc_cancels_the_prompt_not_copy_mode() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Screen;
    ui.screen = "alpha err beta\nmid err tail\nplain".into();
    ui.screen_h = 10;
    ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
        target: "ra:1.0".into(),
        pane_id: "%1".into(),
        session: "ra".into(),
        window: "1".into(),
        command: "bash".into(),
        dead: false,
    }];
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    let k = |c: KeyCode| key(c, KeyModifiers::NONE);
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('y'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert!(ui.copy.is_some(), "ctrl+y must enter copy mode");
    // `/` opens the prompt; typed chars land in it, NOT in the pane.
    handle_key(&mut ui, &board, k(KeyCode::Char('/'))).unwrap();
    assert_eq!(ui.copy_search.as_deref(), Some(""));
    for c in "err".chars() {
        handle_key(&mut ui, &board, k(KeyCode::Char(c))).unwrap();
    }
    assert_eq!(ui.copy_search.as_deref(), Some("err"));
    assert!(
        ui.input.as_str().is_empty(),
        "the prompt must not type into the pane"
    );
    // Enter commits: prompt closes, cursor lands on the first match
    // ("alpha err beta": col 6), footer indicator 1/2.
    handle_key(&mut ui, &board, k(KeyCode::Enter)).unwrap();
    assert!(ui.copy.is_some());
    assert!(ui.copy_search.is_none());
    assert_eq!(ui.copy.unwrap().cursor, Pos { row: 0, col: 6 });
    assert_eq!(ui.copy_hit, Some((0, 2)));
    // `n` repeats forward: the second match (row 1, col 4), 2/2.
    handle_key(&mut ui, &board, k(KeyCode::Char('n'))).unwrap();
    assert_eq!(ui.copy.unwrap().cursor, Pos { row: 1, col: 4 });
    assert_eq!(ui.copy_hit, Some((1, 2)));
    // `N` goes back.
    handle_key(&mut ui, &board, k(KeyCode::Char('N'))).unwrap();
    assert_eq!(ui.copy.unwrap().cursor, Pos { row: 0, col: 6 });
    assert_eq!(ui.copy_hit, Some((0, 2)));
    // Esc cancels the PROMPT first — copy mode must survive it.
    handle_key(&mut ui, &board, k(KeyCode::Char('/'))).unwrap();
    assert!(ui.copy_search.is_some());
    handle_key(&mut ui, &board, esc()).unwrap();
    assert!(ui.copy_search.is_none(), "Esc cancels the prompt");
    assert!(ui.copy.is_some(), "copy mode stays open after the prompt");
    // Empty prompt + Enter: closes without jumping or inventing a query.
    handle_key(&mut ui, &board, k(KeyCode::Char('/'))).unwrap();
    handle_key(&mut ui, &board, k(KeyCode::Enter)).unwrap();
    assert!(ui.copy_search.is_none());
    assert_eq!(ui.copy_last.as_deref(), Some("err"), "no phantom query");
    // Second Esc leaves copy mode for real (and the search state with it).
    handle_key(&mut ui, &board, esc()).unwrap();
    assert!(ui.copy.is_none());
    assert!(ui.copy_search.is_none() && ui.copy_last.is_none() && ui.copy_hit.is_none());
    // Ordinary typing works again.
    handle_key(&mut ui, &board, k(KeyCode::Char('x'))).unwrap();
    assert_eq!(ui.input.as_str(), "x");
}

#[test]
fn copy_search_without_a_query_toasts_and_exit_clears_the_state() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Screen;
    ui.screen = "one err two".into();
    ui.screen_h = 10;
    ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
        target: "ra:1.0".into(),
        pane_id: "%1".into(),
        session: "ra".into(),
        window: "1".into(),
        command: "bash".into(),
        dead: false,
    }];
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    let k = |c: KeyCode| key(c, KeyModifiers::NONE);
    handle_key(&mut ui, &board, k(KeyCode::F(2))).unwrap();
    // `n` before any `/`: no crash, an honest toast.
    handle_key(&mut ui, &board, k(KeyCode::Char('n'))).unwrap();
    assert!(ui.copy.is_some());
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("no search yet")),
        "toast says what happened"
    );
    // Search a needle that does not match: a toast, no stale indicator.
    handle_key(&mut ui, &board, k(KeyCode::Char('/'))).unwrap();
    handle_key(&mut ui, &board, k(KeyCode::Char('z'))).unwrap();
    handle_key(&mut ui, &board, k(KeyCode::Enter)).unwrap();
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("no match")),
        "no match is said, not silent"
    );
    assert!(ui.copy_hit.is_none());
    // yank exits via exit_copy: nothing of the search survives.
    ui.copy_last = Some("err".into());
    ui.copy_hit = Some((0, 1));
    handle_key(&mut ui, &board, k(KeyCode::Char('y'))).unwrap();
    assert!(ui.copy.is_none(), "y yanks and exits");
    assert!(ui.copy_last.is_none() && ui.copy_hit.is_none());
}

#[test]
fn copy_mode_yank_copies_and_exits() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Screen;
    ui.screen = "alpha\nbeta".into();
    ui.screen_h = 10;
    ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
        target: "ra:1.0".into(),
        pane_id: "%1".into(),
        session: "ra".into(),
        window: "1".into(),
        command: "bash".into(),
        dead: false,
    }];
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    handle_key(&mut ui, &board, key(KeyCode::F(2), KeyModifiers::NONE)).unwrap();
    assert!(ui.copy.is_some(), "F2 must enter copy mode");
    handle_key(&mut ui, &board, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
    assert!(ui.copy.is_none(), "y yanks and exits copy mode");
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("copied")),
        "toast says what happened"
    );
}

/// Wave 30: `V` starts a whole-line selection — the yank carries WHOLE
/// lines (with the trailing newline), and `v` inside drops to char-wise
/// while `V` again leaves selection. On the real handler.
#[test]
fn capital_v_selects_whole_lines_and_yanks_them() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Screen;
    ui.screen = "first row here\nsecond row\nthird".into();
    ui.screen_h = 10;
    ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
        target: "ra:1.0".into(),
        pane_id: "%1".into(),
        session: "ra".into(),
        window: "1".into(),
        command: "bash".into(),
        dead: false,
    }];
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    handle_key(&mut ui, &board, key(KeyCode::F(2), KeyModifiers::NONE)).unwrap();
    handle_key(&mut ui, &board, key(KeyCode::Char('g'), KeyModifiers::NONE)).unwrap();
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('V'), KeyModifiers::SHIFT),
    )
    .unwrap();
    let cp = ui.copy.as_ref().expect("still in copy mode");
    assert!(cp.linewise, "V enters linewise");
    assert_eq!(cp.anchor, Some(Pos { row: 0, col: 0 }));
    handle_key(&mut ui, &board, key(KeyCode::Char('j'), KeyModifiers::NONE)).unwrap();
    // y: the whole first two lines, trailing newline kept.
    handle_key(&mut ui, &board, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
    assert!(ui.copy.is_none(), "y exits");
    let toast = ui
        .toasts
        .iter()
        .find(|t| t.text.contains("copied"))
        .expect("yank toast");
    // "first row here\nsecond row\n" = 14 + 1 + 10 + 1 = 26 chars.
    assert!(
        toast.text.contains("26"),
        "whole lines yanked, got: {}",
        toast.text
    );
    // Fresh session: v inside a linewise selection drops to char-wise.
    handle_key(&mut ui, &board, key(KeyCode::F(2), KeyModifiers::NONE)).unwrap();
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('V'), KeyModifiers::SHIFT),
    )
    .unwrap();
    handle_key(&mut ui, &board, key(KeyCode::Char('v'), KeyModifiers::NONE)).unwrap();
    let cp = ui.copy.as_ref().expect("still in copy mode");
    assert!(!cp.linewise, "v drops to char-wise");
    assert!(cp.anchor.is_some(), "anchor kept");
}

#[test]
fn enter_does_not_resurrect_a_closed_picker() {
    // The live bug: Enter set modal=None, then the arm's tail re-created
    // the picker. Enter here would touch the wire (set_model) — so pin the
    // shape instead: the picker must not be re-created when the handler
    // reported a close. Esc covers the same code path (closed flag).
    let mut ui = crate::ui::key_close_tests::bare_ui();
    let modal = Modal::ModelPicker(crate::model_picker::ModelPickerState {
        path: String::new(),
        query: crate::text_editor::TextEditor::new("", false),
        typing: false,
        win: 0,
        agent: "local".into(),
        kind: AgentKind::Opencode,
        models: vec!["a/b".into()],
        current: None,
        cursor: 0,
        job: None,
    });
    ui.modal = Some(modal);
    let m = ui.modal.clone().unwrap();
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    modal_key(&mut ui, &board, m, &esc()).unwrap();
    assert!(ui.modal.is_none(), "picker came back after Esc");
}

#[test]
fn ctrl_k_opens_the_palette_on_the_workflows_view() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Workflows;
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('k'), KeyModifiers::CONTROL),
    )
    .unwrap();
    match &ui.modal {
        Some(Modal::Palette {
            items,
            query,
            cursor,
        }) => {
            assert_eq!(items, &palette::workflow_cmds());
            assert!(query.is_empty());
            assert_eq!(*cursor, 0);
        }
        other => panic!("ctrl+k must open the palette, got {other:?}"),
    }
}

#[test]
fn ctrl_k_still_means_kill_pane_on_the_screen_view() {
    // The palette is management-views-only: on the agent's terminal
    // ctrl+k must keep its live meaning (kill the pane), not open a menu.
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Screen;
    ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
        target: "ra:1.0".into(),
        pane_id: "%1".into(),
        session: "ra".into(),
        window: "1".into(),
        command: "bash".into(),
        dead: false,
    }];
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('k'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert!(
        matches!(ui.modal, Some(Modal::Confirm { .. })),
        "screen ctrl+k must keep killing the pane, got {:?}",
        ui.modal
    );
}

#[test]
fn palette_typing_filters_and_enter_runs_the_action() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Workflows;
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('k'), KeyModifiers::CONTROL),
    )
    .unwrap();
    // Typing narrows the list ("arm" → arm workflow); it is NOT dispatched.
    for ch in ['a', 'r', 'm'] {
        handle_key(&mut ui, &board, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
        assert!(matches!(ui.modal, Some(Modal::Palette { .. })));
    }
    // ⏎ on the filtered item runs the underlying `a` shortcut → ArmForm.
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(
        matches!(ui.modal, Some(Modal::ArmForm(_))),
        "palette ⏎ on 'arm' must dispatch the a-shortcut → ArmForm, got {:?}",
        ui.modal
    );
}

#[test]
fn palette_esc_closes_for_real() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Workflows;
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('k'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert!(ui.modal.is_some());
    handle_key(&mut ui, &board, esc()).unwrap();
    assert!(ui.modal.is_none(), "Esc must close the palette for real");
}

fn wf(fired: Option<String>) -> drover_core::Workflow {
    drover_core::Workflow {
        id: "w1".into(),
        name: "w".into(),
        sources: vec![],
        join: drover_core::Join::All,
        dst_agent: "local".into(),
        prompt: "p".into(),
        verify: None,
        max_iterations: 1,
        require_gate: false,
        state: "ended:done".into(),
        iterations: 1,
        fired_task: fired,
        note: None,
        created_at: 0,
        state_changed_at: 0,
        wake_at: None,
        fired_task_status: None,
    }
}

#[test]
fn t_on_unfired_workflow_toasts_and_opens_nothing() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Workflows;
    let board = drover_core::board::shared();
    {
        let mut b = board.blocking_write();
        b.workflows = vec![wf(None)];
    }
    let b = board.blocking_read().clone();
    handle_key(&mut ui, &b, key(KeyCode::Char('t'), KeyModifiers::NONE)).unwrap();
    assert!(ui.modal.is_none(), "nothing fired → no modal");
    assert!(ui.toasts.iter().any(|t| t.text.contains("no fired task")));
}

/// Wave 919 (live find): `x` on an ENDED row ran a full confirm for an
/// action that cannot happen — asking a question whose answer is
/// predetermined (two doomed confirms answered yes in one session).
/// y refuses dead ends directly ("not parked at a gate"); x now
/// matches: the verdict words at press time, no confirm. An ACTIVE
/// row keeps the question — a real outcome exists there.
#[test]
fn x_speaks_an_ended_verdict_without_asking_and_an_active_row_still_confirms() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Workflows;
    let board = drover_core::board::shared();
    {
        let mut b = board.blocking_write();
        let mut active = wf(None);
        active.id = "w-live".into();
        active.name = "w-live".into();
        active.state = "armed".into();
        let mut ended = wf(None);
        ended.id = "w-done".into();
        ended.name = "w-done".into();
        ended.state = "ended:failed".into();
        b.workflows = vec![active, ended];
    }
    let b = board.blocking_read().clone();
    // The cursor starts on the ACTIVE row: the confirm still asks.
    handle_key(&mut ui, &b, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
    match ui.modal {
        Some(Modal::Confirm { ref question, .. }) => assert!(
            question.contains("cancel workflow 'w-live'?"),
            "an active row has a real outcome — the question stays: {question}"
        ),
        other => panic!("x on an active row confirms, got {other:?}"),
    }
    handle_key(&mut ui, &b, esc()).unwrap();
    assert!(ui.modal.is_none(), "esc declines");
    // ↓ to the ENDED row: the verdict speaks, no question.
    handle_key(&mut ui, &b, key(KeyCode::Down, KeyModifiers::NONE)).unwrap();
    handle_key(&mut ui, &b, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
    assert!(ui.modal.is_none(), "an ended row is not worth a question");
    assert!(
        ui.toasts.iter().any(|t| t
            .text
            .contains("w-done already ended:failed — the verdict stands")),
        "the verdict words at press time: {:?}",
        ui.toasts
    );
}

/// The contract's own `x` twin (wave 919): an ended row in the detail
/// speaks the verdict without a confirm — and the reading surface
/// stays (the 800 rule: a reading surface never closes itself).
#[test]
fn the_details_x_speaks_an_ended_verdict_without_asking() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Workflows;
    ui.detail = Some(Detail::Workflow("w-done".into()));
    {
        // The detail's x reads the UI's OWN board (the press-time
        // truth), not the handler's snapshot.
        let mut b = ui.board.blocking_write();
        let mut ended = wf(None);
        ended.id = "w-done".into();
        ended.name = "w-done".into();
        ended.state = "ended:failed".into();
        b.workflows = vec![ended];
    }
    let b = ui.board.blocking_read().clone();
    handle_key(&mut ui, &b, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
    assert!(ui.modal.is_none(), "no doomed confirm from the contract");
    assert!(ui.detail.is_some(), "the reading surface stays");
    assert!(
        ui.toasts.iter().any(|t| t
            .text
            .contains("w-done already ended:failed — the verdict stands")),
        "the verdict words: {:?}",
        ui.toasts
    );
}

/// Wave 860 (the 800 rule reaches the detail's own `x`): the confirm
/// rides ON TOP of the reading surface — `x` from an open detail never
/// closes it, and BOTH answers return to the contract (`y`'s cancelled
/// state re-renders from the board; a declined cancel keeps the
/// operator's place). Was: `ui.detail = None` before the confirm — a
/// declined `x` threw the reader onto the bare board (the exact class
/// wave 800 fixed for the journal: a reading surface never closes
/// itself).
#[test]
fn the_x_confirm_rides_on_top_of_the_detail_and_both_answers_return_to_it() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Workflows;
    ui.detail = Some(Detail::Workflow("w1".into()));
    let b = Board::default();

    // x opens the confirm WITHOUT dropping the reading surface.
    handle_key(&mut ui, &b, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
    assert!(ui.detail.is_some(), "the detail survives the x press");
    match ui.modal {
        Some(Modal::Confirm { ref question, .. }) => {
            assert!(
                question.contains("cancel workflow 'w1'?"),
                "the question names the workflow: {question}"
            );
        }
        other => panic!("x from the detail opens the cancel confirm, got {other:?}"),
    }

    // A DECLINED cancel keeps the detail (was: the bare board).
    handle_key(&mut ui, &b, key(KeyCode::Char('n'), KeyModifiers::NONE)).unwrap();
    assert!(ui.modal.is_none(), "n closes the confirm");
    assert!(
        ui.detail.is_some(),
        "n returns to the contract, not the board"
    );

    // The yes runs and returns to the detail too — the store has no
    // such row here, so the action speaks its honest no-op words while
    // the surface stays.
    handle_key(&mut ui, &b, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
    handle_key(&mut ui, &b, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
    assert!(ui.modal.is_none(), "y closes the confirm");
    assert!(ui.detail.is_some(), "y returns to the contract");
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("w1") || t.text.contains("cancelled")),
        "the yes speaks in words (the 840 rule): {:?}",
        ui.toasts
    );

    // Esc finally leaves the detail (the plain contract, unchanged).
    handle_key(&mut ui, &b, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
    assert!(ui.detail.is_none(), "esc backs out of the detail");
}

/// Wave 646 (live find): `t` on the FULL-SCREEN contract opened the task
/// transcript with the detail overlay still up — and the detail painted
/// the whole body OVER the modal. The transcript was invisible while its
/// key handler ate every key: t/R/Esc all dead until a blind Esc closed
/// the hidden modal (the historic "invisible modal eats keys" class, by
/// paint order). The render now layers views → detail → modal → toasts;
/// this pin renders BOTH and requires the modal's title in the frame.
#[test]
fn the_transcript_modal_paints_over_the_detail_overlay() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Workflows;
    let board = drover_core::board::shared();
    {
        let mut b = board.blocking_write();
        b.workflows = vec![wf(Some("t-1".into()))];
    }
    ui.detail = Some(Detail::Workflow("w1".into()));
    ui.modal = Some(Modal::TaskTranscript {
        wf_name: "w".into(),
        agent: "local".into(),
        task: Some(drover_core::remote_agents_shared::AutonomousTask {
            id: "t-1".into(),
            initiator: None,
            prompt: "p".into(),
            status: drover_core::remote_agents_shared::TaskStatus::Done,
            result: Some("T646_OK".into()),
            error: None,
            created_at: 1,
            started_at: None,
            finished_at: None,
            exit_code: Some(0),
        }),
        scroll: 0,
        hx: 0,
        at_tail: false,
        verify: vec![],
        wf_id: None,
        verify_ts: 0,
        receipt: None,
        job: None,
        restore: None,
        filter: None,
        applied: String::new(),
        history: Vec::new(),
        hcur: 0,
    });
    let frame = form_frame(&mut ui);
    assert!(
        frame.contains(" task transcript — w "),
        "the modal renders OVER the detail (646: it painted under and ate the keys):\n{frame}"
    );
}

/// §5: toasts are the LAST layer of render — over the detail overlay
/// AND over a modal; feedback is never invisible (wave 134). The pin
/// makes both overlaps REAL, not coincidental: the detail Clear-wipes
/// the whole body (any toast painted before it is gone entirely), and
/// at 60×16 the journal popup (centered 92×70% of the 14-row body =
/// rows 3–11) shares rows 9–11 with a wrapping toast — if the popup
/// painted after the toast, its Clear would eat the marker's rows.
#[test]
fn toasts_paint_over_the_detail_and_the_modal() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Workflows;
    let board = drover_core::board::shared();
    {
        let mut b = board.blocking_write();
        b.workflows = vec![wf(None)];
    }
    // Leg 1 — the detail overlay covers the whole body; the toast wins.
    ui.detail = Some(Detail::Workflow("w1".into()));
    toast(
        &mut ui,
        "TOAST_OVER_DETAIL the feedback rides last".into(),
        false,
    );
    let frame = form_frame_at(&mut ui, 60, 16);
    assert!(
        frame.contains("TOAST_OVER_DETAIL"),
        "the toast survives the whole-body detail overlay (§5, wave 134):\n{frame}"
    );
    assert!(
        frame.contains("y approve"),
        "the detail itself still painted: {frame}"
    );
    // Leg 2 — the journal popup at 60×16 shares rows with a wrapping
    // toast by construction; the marker rides ON the popup's rows.
    ui.detail = None;
    ui.modal = Some(Modal::Journal {
        entries: vec![drover_core::board::JournalLine {
            t: 1,
            agent: None,
            line: "connected".into(),
        }],
        query: crate::text_editor::TextEditor::default(),
        cursor: 0,
        can_stop: false,
        can_read: false,
        hx: 0,
    });
    toast(
        &mut ui,
        format!("TOAST_LAST_LAYER {}", "feedback stays visible ".repeat(12)),
        false,
    );
    let frame = form_frame_at(&mut ui, 60, 16);
    assert!(
        frame.contains("event journal"),
        "the popup itself painted (the overlap is real, not vacuous):\n{frame}"
    );
    assert!(
        frame.contains("TOAST_LAST_LAYER"),
        "the toast rides ON the popup's rows — its Clear must not eat it:\n{frame}"
    );
}

/// The toast stack CLEARS its rect (wave 954, live find at 60×16): two
/// refusals alive together (x refused an ended row, y refused too — both
/// toasts live for 5 s) stack the box to two rows, and the box's top
/// line lands ON a live board row. Without the clear the toast's words
/// painted glyph-by-glyph over the row and the row's tail survived
/// beside them — the frame read `▸ not parked at a gate/1  → cancelled`,
/// one line lying twice. With the clear the covered row is gone and the
/// feedback stands alone.
#[test]
fn the_toast_stack_clears_its_rect_over_a_live_board_row() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Workflows;
    let board = ui.board.clone();
    {
        let mut b = board.blocking_write();
        // 11 parked rows: the group header + 11 rows exactly fill the
        // visible list — the LAST row sits on the toast box's top line.
        b.workflows = (0..10)
            .map(|i| {
                let mut w = wf(None);
                w.id = format!("w954fill{i}");
                w.name = format!("w954fill{i}");
                w.state = "needs_human".into();
                w
            })
            .collect();
        let mut last = wf(None);
        last.id = "w954bleed".into();
        last.name = "w954bleed".into();
        last.state = "needs_human".into();
        b.workflows.push(last);
    }
    toast(&mut ui, "REFUSAL-A the first refusal words".into(), true);
    toast(&mut ui, "REFUSAL-B the second refusal".into(), true);
    let frame = form_frame_at(&mut ui, 60, 16);
    assert!(
        frame.contains("REFUSAL-A") && frame.contains("REFUSAL-B"),
        "both toasts paint (§5: feedback is never invisible):\n{frame}"
    );
    assert!(
        frame.contains("w954fill0"),
        "the rows above the box still paint:\n{frame}"
    );
    // The discriminator: the NEWEST toast paints on the box's top line —
    // the covered row's own line. Without the clear the row's tail
    // survives beside the toast's words; with it the line carries the
    // words alone.
    let line = frame
        .lines()
        .find(|l| l.contains("REFUSAL-B"))
        .expect("the newest toast painted");
    assert!(
            !line.contains("you") && !line.contains("0/1"),
            "the toast box must clear the row it covers — no surviving row tail on the toast's line:\n{frame}"
        );
}

/// The Screen view's LAST body row is the operator's own line — the
/// compose text, the direct keys, the copy `/` prompt. The toast box
/// RESERVES it (wave 955, live at 60×16: a needs-you toast painted over
/// `input ▏ …ast▍` and the operator typed blind for the toast's whole
/// 5 s) — the box lands one row higher, and the words and the typing
/// each keep a row of their own.
#[test]
fn the_toast_reserves_the_compose_row_on_the_screen_view() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Screen;
    ui.input = crate::text_editor::TextEditor::from("w955compose");
    toast(&mut ui, "TOAST_RESERVES the needs-you banner".into(), true);
    let frame = form_frame_at(&mut ui, 60, 16);
    assert!(
        frame.contains("TOAST_RESERVES"),
        "the feedback still paints (§5):\n{frame}"
    );
    let input_line = frame
        .lines()
        .find(|l| l.contains("input ▏ "))
        .unwrap_or_else(|| {
            panic!(
                "the compose prefix survives the toast window (the box reserved the row):\n{frame}"
            )
        });
    assert!(
        !input_line.contains("TOAST_RESERVES"),
        "the words and the typing live on different rows:\n{frame}"
    );
}

/// The walk-out contract the live session proved by accident: Esc with
/// the transcript over the contract closes the MODAL and keeps the
/// detail (back to the contract), a second Esc closes the detail. On
/// the real `handle_key`.
#[test]
fn esc_over_detail_transcript_walks_modal_then_detail() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Workflows;
    let board = drover_core::board::shared();
    {
        let mut b = board.blocking_write();
        b.workflows = vec![wf(Some("t-1".into()))];
    }
    ui.detail = Some(Detail::Workflow("w1".into()));
    ui.modal = Some(Modal::TaskTranscript {
        wf_name: "w".into(),
        agent: "local".into(),
        task: None,
        scroll: 0,
        hx: 0,
        at_tail: false,
        verify: vec![],
        wf_id: None,
        verify_ts: 0,
        receipt: None,
        job: None,
        restore: None,
        filter: None,
        applied: String::new(),
        history: Vec::new(),
        hcur: 0,
    });
    let b = board.blocking_read().clone();
    handle_key(&mut ui, &b, esc()).unwrap();
    assert!(ui.modal.is_none(), "Esc closes the modal");
    assert!(
        ui.detail.is_some(),
        "the detail survives (back to the contract)"
    );
    handle_key(&mut ui, &b, esc()).unwrap();
    assert!(ui.detail.is_none(), "the second Esc closes the detail");
}

/// Wave 862: the contract READS WHOLE (the transcript family's last
/// missing surface) — j/k/↑↓/PgUp/PgDn/g/G move the reading window,
/// ←/→ slice long lines, and the OVERLAY'S OWN verbs keep their
/// meaning while scrolled: `y` approves from the tail as from the head,
/// esc leaves (and resets the window — a next contract opens at its
/// head). detail_h is the renderer's own window (the screen_h pattern):
/// a page is what you SEE, not a constant.
#[test]
fn the_contract_reads_whole_and_the_verbs_keep_meaning_while_scrolled() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    // A PERSONAL board (the 799 lesson): detail_key bounds the scroll
    // against ui.board's own lines.
    ui.board = std::sync::Arc::new(tokio::sync::RwLock::new(Board::default()));
    let wf = drover_core::workflow::Workflow {
        id: "w-tall".into(),
        name: "tall".into(),
        sources: Vec::new(),
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        // 60 prompt lines: the contract cannot fit the body — the tail
        // must be REACHABLE, not clipped.
        prompt: (0..60)
            .map(|i| format!("prompt line {i}"))
            .collect::<Vec<_>>()
            .join("\n"),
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
    {
        let mut b = ui.board.blocking_write();
        b.workflows = vec![wf.clone()];
    }
    let board = ui.board.blocking_read().clone();
    ui.view = View::Workflows;
    ui.detail = Some(Detail::Workflow("w-tall".into()));
    ui.detail_h = 10; // the renderer's window (the screen_h pattern)
    let total = crate::detail::wf_detail(&wf, &board).lines.len();
    assert!(total > 20, "the fixture is tall: {total}");
    let max = total - 10;
    // PgDn pages by the SEEN window.
    handle_key(&mut ui, &board, key(KeyCode::PageDown, KeyModifiers::NONE)).unwrap();
    assert_eq!(ui.detail_scroll, 10, "a page is what you see");
    // G reaches the end (clamped to the last full page).
    handle_key(&mut ui, &board, key(KeyCode::Char('G'), KeyModifiers::NONE)).unwrap();
    assert_eq!(ui.detail_scroll, max, "G lands on the last full page");
    // The verbs keep their meaning while scrolled: y answers (the row
    // is ended:done — the honest refusal, not silence), esc leaves.
    handle_key(&mut ui, &board, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("not parked at a gate")),
        "y works from the tail: {:?}",
        ui.toasts
    );
    assert!(ui.detail.is_some(), "y does not close the contract");
    handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
    assert!(ui.detail.is_none(), "esc leaves the contract");
    assert_eq!(ui.detail_scroll, 0, "the window resets on exit");
    // A NEXT contract opens at its head — the walk-out reset, through
    // the REAL open path (⏎ on the board row after esc; a stale window
    // from a previous read must not leak into the fresh contract).
    ui.detail_scroll = max;
    ui.detail_hx = 5;
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(ui.detail.is_some(), "⏎ opens the contract");
    assert_eq!(ui.detail_scroll, 0, "a contract opens at its head");
    assert_eq!(ui.detail_hx, 0, "a contract opens at its left edge");
    handle_key(&mut ui, &board, key(KeyCode::Char('j'), KeyModifiers::NONE)).unwrap();
    handle_key(&mut ui, &board, key(KeyCode::Char('k'), KeyModifiers::NONE)).unwrap();
    assert_eq!(ui.detail_scroll, 0, "j/k walk from the head");
    // ←/→ slice long lines (the hscroll family).
    handle_key(&mut ui, &board, key(KeyCode::Right, KeyModifiers::NONE)).unwrap();
    assert_eq!(ui.detail_hx, 1);
    handle_key(&mut ui, &board, key(KeyCode::Left, KeyModifiers::NONE)).unwrap();
    assert_eq!(ui.detail_hx, 0);
}

/// The render side (TestBackend): at the head the tail is BELOW the
/// fold and the title names the place; at G the tail renders; a
/// fitting contract keeps the quiet title (the 773 rule — a hint only
/// where it acts).
#[test]
fn the_tall_contract_scrolls_to_its_tail_and_the_title_names_the_place() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    ui.board = std::sync::Arc::new(tokio::sync::RwLock::new(Board::default()));
    let tall = drover_core::workflow::Workflow {
        id: "w-tall".into(),
        name: "tall".into(),
        sources: Vec::new(),
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        prompt: (0..60)
            .map(|i| format!("prompt line {i}"))
            .collect::<Vec<_>>()
            .join("\n"),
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
    let short = drover_core::workflow::Workflow {
        id: "w-short".into(),
        name: "short".into(),
        sources: Vec::new(),
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        prompt: "bump and commit".into(),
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
    {
        let mut b = ui.board.blocking_write();
        b.workflows = vec![tall, short];
    }
    let board = ui.board.blocking_read().clone();
    ui.view = View::Workflows;
    ui.detail = Some(Detail::Workflow("w-tall".into()));
    let frame_of = |ui: &mut Ui| -> String {
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 44)).unwrap();
        term.draw(|f| render(f, &board, ui)).unwrap();
        let buf = term.backend().buffer();
        (0..44)
            .flat_map(|y| (0..150).map(move |x| buf[(x, y)].symbol()))
            .collect()
    };
    let frame = frame_of(&mut ui);
    assert!(
        frame.contains("↑↓ scroll 1/"),
        "the title names the place at the head: {frame}"
    );
    assert!(
        !frame.contains("prompt line 59"),
        "the tail is below the fold at scroll 0"
    );
    // G through the REAL key path → the tail renders, the place says
    // the end.
    handle_key(&mut ui, &board, key(KeyCode::Char('G'), KeyModifiers::NONE)).unwrap();
    let frame = frame_of(&mut ui);
    assert!(
        frame.contains("prompt line 59"),
        "the tail is reachable: {frame}"
    );
    assert!(frame.contains("/"), "the place rides the scrolled title");
    // The fitting contract keeps the quiet verb line (no fake place).
    ui.detail = Some(Detail::Workflow("w-short".into()));
    ui.detail_scroll = 0;
    ui.detail_hx = 0;
    let frame = frame_of(&mut ui);
    assert!(
        !frame.contains("↑↓ scroll"),
        "a hint that does not act is a lie (773): {frame}"
    );
    assert!(
        frame.contains("y approve"),
        "the quiet title still carries the verbs: {frame}"
    );
}

/// Wave 648 (the 647 tier lesson reaches the bottom footers): at the
/// stand's real ~92×42 the FULL key lists clipped their tails — the
/// exit contracts (`ctrl+q quit`, `esc screen`) were invisible. Every
/// tier must FIT its budget with the exit riding last, and the widest
/// budget earns the full list.
#[test]
fn bottom_footers_fit_their_budget_and_always_carry_the_exit() {
    for budget in [92, 100, 150] {
        for (view, direct) in [
            (View::Screen, false),
            (View::Screen, true),
            (View::Workflows, false),
            (View::Hosts, false),
        ] {
            let (keys, exit) = footer_keys(view, direct, budget, false, false);
            assert!(
                keys.chars().count() + 3 + exit.chars().count() <= budget,
                "{budget} cols, {view:?} direct={direct}: `{keys}   {exit}` clips"
            );
            assert!(!keys.is_empty(), "a tier never vanishes: {budget} {view:?}");
            // The same tiers hold with the contract open (wave 946): the
            // footer must FIT at every budget and never promise the
            // view's exit while the detail swallows esc.
            let (dkeys, dexit) = footer_keys(view, direct, budget, true, false);
            assert!(
                dkeys.chars().count() + 3 + dexit.chars().count() <= budget,
                "{budget} cols, {view:?} direct={direct} detail: `{dkeys}   {dexit}` clips"
            );
            if view == View::Workflows {
                assert_eq!(
                    dexit, "esc back",
                    "the open contract's exit is the footer's exit: {budget} cols"
                );
            }
        }
    }
    // The wide budget earns the full glossed list.
    let (keys, _) = footer_keys(View::Screen, false, 150, false, false);
    assert!(
        keys.contains("type + ⏎ → send into the pane"),
        "150 cols keeps the full screen footer: {keys}"
    );
    // The hosts full tier names EVERY verb (wave 853): the fleet search
    // rode only the selected row's card line — the footer skipped it.
    // Wave 858: the same class one sibling later — the tree got
    // PgUp/PgDn paging (wave 803), README and help say it, the footer
    // didn't.
    let (hosts, _) = footer_keys(View::Hosts, false, 150, false, false);
    assert!(
        hosts.contains("S fleet") && hosts.contains("/ search") && hosts.contains("PgUp/PgDn page"),
        "150 cols keeps the whole hosts verb set: {hosts}"
    );
    // The exits are the contracts.
    let (k1, e1) = footer_keys(View::Screen, false, 92, false, false);
    assert_eq!(e1, "ctrl+q quit");
    assert!(
        k1.contains("ctrl+k"),
        "the 92-col screen tier keeps kill: {k1}"
    );
    let (k2, e2) = footer_keys(View::Workflows, false, 92, false, false);
    assert_eq!(e2, "esc screen");
    assert!(
        k2.contains("y approve"),
        "the 92-col board tier keeps approve: {k2}"
    );
}

/// Wave 946 (live find at 60×16): while the full-screen contract holds
/// the keyboard, the footer painted the VIEW's exit (`esc screen`) —
/// the only exit word on the narrow frame, and a lie: esc returns to
/// the board. The contract's own `esc back` rode the title tail, which
/// the 741 priority lets clip — so the narrow frame carried NO true
/// exit at all. The footer speaks the moment's surface instead: the
/// contract's real verbs, exit `esc back` — and a verb it names is one
/// the detail answers (the 890 rule: a hint only where it acts).
#[test]
fn the_open_contracts_footer_speaks_the_contract_not_the_view() {
    // Every tier ends in the contract's exit, never the view's.
    for budget in [60, 92, 150] {
        let (keys, exit) = footer_keys(View::Workflows, false, budget, true, false);
        assert_eq!(exit, "esc back", "{budget} cols: {keys}   {exit}");
        assert!(
            !keys.contains("a arm") && !keys.contains("s msg"),
            "verbs the contract does not answer stay out: {budget} `{keys}`"
        );
        assert!(
            keys.contains("y approve") && keys.contains("x cancel"),
            "the gate verbs survive every tier: {budget} `{keys}`"
        );
    }
    // The wide budget earns the contract's full verb set — the same
    // words the title carries at a width that fits them.
    let (full, _) = footer_keys(View::Workflows, false, 150, true, false);
    for verb in [
        "j/k",
        "PgUp/PgDn",
        "g/G ends",
        "←/→ slice",
        "t transcript",
        "J journal",
        "R re-arm",
    ] {
        assert!(
            full.contains(verb),
            "150 cols keeps the contract's `{verb}`: {full}"
        );
    }
    // The 60-col tier drops whole verbs, keeps the gate pair + exit.
    let (min, exit) = footer_keys(View::Workflows, false, 60, true, false);
    assert_eq!(
        (min, exit),
        ("y approve · x cancel", "esc back"),
        "the narrow tier is the moment's truth: `{min}   {exit}`"
    );
    // Without the contract the footer stays the board's own.
    let (_, view_exit) = footer_keys(View::Workflows, false, 92, false, false);
    assert_eq!(view_exit, "esc screen");
}

/// The live repro as a render pin (60×16): with the contract open the
/// frame's footer names `esc back` — and never the view's `esc screen`
/// underneath a surface that swallows it.
#[test]
fn the_frame_footer_names_the_contract_exit_while_the_detail_is_open() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    ui.view = View::Workflows;
    // No contract: the board's own exit.
    let frame = form_frame_at(&mut ui, 60, 16);
    assert!(
        frame.contains("esc screen"),
        "the bare board keeps its exit:\n{frame}"
    );
    // The contract open: the footer speaks the contract.
    ui.detail = Some(Detail::Workflow("w946".into()));
    let frame = form_frame_at(&mut ui, 60, 16);
    assert!(
        frame.contains("esc back"),
        "the open contract's exit is on the frame:\n{frame}"
    );
    assert!(
        !frame.contains("esc screen"),
        "the view's exit must not speak under the contract:\n{frame}"
    );
}

/// The typed filter's footer speaks the FREEZE (the 794 grammar, the
/// 946 precedent — the footer becomes the moment's owner's footer):
/// every board verb the idle footer promises is frozen under the
/// caret, and Esc's meaning changes from "leave the view" to "clear
/// the filter" — the exit word must say so.
#[test]
fn the_frame_footer_speaks_the_typed_filter_freeze_and_exit() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    ui.view = View::Workflows;
    let frame = form_frame_at(&mut ui, 92, 16);
    assert!(
        frame.contains("y approve"),
        "the idle footer promises the row verbs:\n{frame}"
    );
    assert!(frame.contains("esc screen"), "the idle exit:\n{frame}");
    ui.wf_filter.typing = true;
    let frame = form_frame_at(&mut ui, 92, 16);
    assert!(
        frame.contains("letters type · ↑↓ move · PgUp/PgDn page · ⏎ keep"),
        "the typing words:\n{frame}"
    );
    assert!(frame.contains("esc clear"), "the filter's exit:\n{frame}");
    for dead in ["y approve", "a arm", "⏎ details", "esc screen", "j/k ·"] {
        assert!(
            !frame.contains(dead),
            "frozen verb promised under the caret: {dead}:\n{frame}"
        );
    }
    // ⏎ releases the freeze: the idle footer and its exit return.
    ui.wf_filter.typing = false;
    let frame = form_frame_at(&mut ui, 92, 16);
    assert!(
        frame.contains("y approve") && frame.contains("esc screen"),
        "the idle footer returns after the keep:\n{frame}"
    );
}

/// The header's hints tier by the space the STATE left (wave 648):
/// a wide budget earns the full hint (with the palette on list views),
/// a narrow one drops hints whole — never a mid-hint fragment like the
/// old `…F1 help ·`.
#[test]
fn header_hints_tier_and_never_cut_a_fragment() {
    // Wide: everything fits — palette on list views, not on screen.
    assert_eq!(
        header_hints(View::Screen, 40, 150),
        "tab views · F1 help · F3 journal"
    );
    assert_eq!(
        header_hints(View::Workflows, 40, 150),
        "ctrl+k palette · tab views · F1 help · F3 journal"
    );
    // The stand's 92 cols with ~60 used: the full hint does not fit;
    // the middle tier does — whole, not clipped.
    assert_eq!(header_hints(View::Screen, 60, 92), "F1 help · F3 journal");
    // Starving: nothing paints (no fragment, no dangling `·`).
    assert_eq!(header_hints(View::Screen, 88, 92), "");
}

/// The live repro as a render pin: at 92×42 the header either carries
/// whole hints or none — the old code painted `…F1 help ·` and ate
/// `F3 journal` mid-word.
#[test]
fn the_header_paints_no_hint_fragments_at_the_stand_size() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    for view in [View::Screen, View::Workflows, View::Hosts] {
        ui.view = view;
        let frame = form_frame_at(&mut ui, 92, 42);
        let head = frame.lines().next().unwrap().trim_end();
        assert!(
            !head.ends_with('·') && !head.ends_with("help"),
            "no hint fragment at 92 cols ({view:?}): `{head}`"
        );
        assert!(
            head.contains("F1 help") || !head.contains("help"),
            "help is named whole or not at all ({view:?}): `{head}`"
        );
    }
}

/// The live repro as a render pin: at 92×42 (the stand's real size)
/// every view's footer carries its exit — the old constant lists
/// clipped them off the frame.
#[test]
fn the_bottom_footer_carries_the_exit_at_the_stand_size() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    ui.view = View::Screen;
    let frame = form_frame_at(&mut ui, 92, 42);
    assert!(
        frame.contains("ctrl+q quit"),
        "the screen footer carries its exit at 92 cols:\n{frame}"
    );
    ui.view = View::Workflows;
    let frame = form_frame_at(&mut ui, 92, 42);
    assert!(
        frame.contains("esc screen"),
        "the board footer carries its exit at 92 cols:\n{frame}"
    );
    ui.view = View::Hosts;
    let frame = form_frame_at(&mut ui, 92, 42);
    assert!(
        frame.contains("esc screen"),
        "the fleet footer carries its exit at 92 cols:\n{frame}"
    );
}

#[test]
fn t_opens_task_transcript_and_esc_closes_it() {
    // A fake engine answering TaskGet on the UiRequest channel.
    let (wake, _wr) = mpsc::channel::<()>(1);
    let (req, mut rx) = mpsc::channel::<UiRequest>(8);
    let (job_tx, jobs) = std::sync::mpsc::channel::<JobDone>();
    let (send_tx, _send_rx) = std::sync::mpsc::sync_channel::<SendJob>(SEND_QUEUE_CAP);
    let (read_tx, _read_rx) = std::sync::mpsc::sync_channel::<ReadJob>(READ_QUEUE_CAP);
    let mut ui = Ui {
        own_session: None,
        board: drover_core::board::shared(),
        store: Arc::new(Store::load(std::env::temp_dir().join("drover-tkey.db"))),
        wake,
        locally_failed_mail: Vec::new(),
        locally_cancelled_wf: Vec::new(),
        req,
        job_tx,
        jobs,
        send_tx,
        read_tx,
        strip_host: None,
        view: View::Workflows,
        agent_idx: 0,
        sel_id: String::new(),
        sel_name: String::new(),
        roster_seen: false,
        panes: Vec::new(),
        pane_idx: 0,
        pane_sel: None,
        pending_pane: None,
        fleet_search: None,
        screen: String::new(),
        scroll: 0,
        screen_h: 0,
        screen_w: 150,
        tree_h: 0,
        history: 0,
        input: crate::text_editor::TextEditor::new("", false),
        hist: crate::input_history::InputHistory::default(),
        direct: false,
        direct_buf: String::new(),
        clip: String::new(),
        ticks: 0,
        wf_idx: 0,
        wf_sel_id: String::new(),
        wf_filter: crate::wf_filter::WfFilter::default(),
        seen_wf: std::collections::HashMap::new(),
        wf_boot_seeded: false,
        seen_env: std::collections::HashMap::new(),
        mail_boot_seeded: false,
        hit: Hit::default(),
        wf_item_of: Vec::new(),
        tree_idx: 0,
        tree_sel: None,
        tree_offset: 0,
        expanded: std::collections::HashSet::new(),
        pane_activity: std::collections::HashMap::new(),
        fleet: Default::default(),
        prev_aim: None,
        copy: None,
        copy_search: None,
        copy_search_back: false,
        copy_last_back: false,
        copy_last: None,
        copy_hit: None,
        mouse_sel: None,
        mouse_gest: Default::default(),
        modal: None,
        detail: None,
        detail_scroll: 0,
        detail_hx: 0,
        detail_h: 0,
        card_scroll: std::collections::HashMap::new(),
        card_h: 0,
        card_agent: None,
        modal_h: 0,
        toasts: Vec::new(),
        notify_mode: crate::notify::NotifyMode::Off,
        term_caps: crate::notify::TermCaps::default(),
        notif_prev: None,
        cfg: drover_core::config::UiConfig::default(),
        scrollback: drover_core::config::DEFAULT_SCROLLBACK,
        poll_ticks: 1,
    };
    let engine = std::thread::spawn(move || {
        while let Some(msg) = rx.blocking_recv() {
            if let UiRequest::Cmd { reply, .. } = msg {
                let task = sample_task();
                let _ = reply.send(Ok(drover_core::remote_agents_shared::CommandResult::Task {
                    task,
                }));
            }
        }
    });
    let board = drover_core::board::shared();
    {
        let mut b = board.blocking_write();
        b.workflows = vec![wf(Some("t-1".into()))];
    }
    let b = board.blocking_read().clone();
    handle_key(&mut ui, &b, key(KeyCode::Char('t'), KeyModifiers::NONE)).unwrap();
    // BACKLOG #15: `t` opens the transcript IMMEDIATELY in the loading
    // state (the wire read parks a detached worker, not the console)…
    assert!(matches!(
        &ui.modal,
        Some(Modal::TaskTranscript {
            task: None,
            receipt: None,
            job: Some(_),
            ..
        })
    ));
    // …the worker lands the task, and the loop's drain (each frame, like
    // `app`) delivers it.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        ui.drain_jobs();
        if matches!(&ui.modal, Some(Modal::TaskTranscript { task: Some(_), .. })) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the detached worker must report back"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    ui.drain_jobs();
    match &ui.modal {
        Some(Modal::TaskTranscript { task, scroll, .. }) => {
            assert_eq!(task.as_ref().map(|t| t.id.as_str()), Some("t-1"));
            assert_eq!(*scroll, 0);
        }
        other => panic!("drain must fill the transcript, got {other:?}"),
    }
    // scrolling works on the real handler…
    let m = ui.modal.clone().unwrap();
    modal_key(&mut ui, &b, m, &key(KeyCode::PageDown, KeyModifiers::NONE)).unwrap();
    match &ui.modal {
        Some(Modal::TaskTranscript { scroll, .. }) => {
            assert_eq!(*scroll, crate::transcript::TRANSCRIPT_PAGE);
        }
        _ => panic!("still a transcript"),
    }
    // …and Esc closes for real.
    let m = ui.modal.clone().unwrap();
    modal_key(&mut ui, &b, m, &esc()).unwrap();
    assert!(ui.modal.is_none(), "Esc closes the transcript");
    drop(ui.req);
    let _ = engine.join();
}

/// Wave 798: the transcript LIVES — a task finishing while you read
/// lands IN the open modal. The board `t` used to fill ONCE: opened on
/// a running task, the modal froze at `running / (no output)` forever
/// (the 639/797 snapshot class on the last snapshot surface).
#[test]
fn transcript_lives_a_finishing_task_lands_in_the_open_modal() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let (wake, _wr) = mpsc::channel::<()>(1);
    let (req, mut rx) = mpsc::channel::<UiRequest>(8);
    let (job_tx, jobs) = std::sync::mpsc::channel::<JobDone>();
    let (send_tx, _send_rx) = std::sync::mpsc::sync_channel::<SendJob>(SEND_QUEUE_CAP);
    let (read_tx, _read_rx) = std::sync::mpsc::sync_channel::<ReadJob>(READ_QUEUE_CAP);
    let mut ui = Ui {
        own_session: None,
        board: drover_core::board::shared(),
        store: Arc::new(Store::load(std::env::temp_dir().join("drover-tlive.db"))),
        wake,
        locally_failed_mail: Vec::new(),
        locally_cancelled_wf: Vec::new(),
        req,
        job_tx,
        jobs,
        send_tx,
        read_tx,
        strip_host: None,
        view: View::Workflows,
        agent_idx: 0,
        sel_id: String::new(),
        sel_name: String::new(),
        roster_seen: false,
        panes: Vec::new(),
        pane_idx: 0,
        pane_sel: None,
        pending_pane: None,
        fleet_search: None,
        screen: String::new(),
        scroll: 0,
        screen_h: 0,
        screen_w: 150,
        tree_h: 0,
        history: 0,
        input: crate::text_editor::TextEditor::new("", false),
        hist: crate::input_history::InputHistory::default(),
        direct: false,
        direct_buf: String::new(),
        clip: String::new(),
        ticks: 0,
        wf_idx: 0,
        wf_sel_id: String::new(),
        wf_filter: crate::wf_filter::WfFilter::default(),
        seen_wf: std::collections::HashMap::new(),
        wf_boot_seeded: false,
        seen_env: std::collections::HashMap::new(),
        mail_boot_seeded: false,
        hit: Hit::default(),
        wf_item_of: Vec::new(),
        tree_idx: 0,
        tree_sel: None,
        tree_offset: 0,
        expanded: std::collections::HashSet::new(),
        pane_activity: std::collections::HashMap::new(),
        fleet: Default::default(),
        prev_aim: None,
        copy: None,
        copy_search: None,
        copy_search_back: false,
        copy_last_back: false,
        copy_last: None,
        copy_hit: None,
        mouse_sel: None,
        mouse_gest: Default::default(),
        modal: None,
        detail: None,
        detail_scroll: 0,
        detail_hx: 0,
        detail_h: 0,
        card_scroll: std::collections::HashMap::new(),
        card_h: 0,
        card_agent: None,
        modal_h: 0,
        toasts: Vec::new(),
        notify_mode: crate::notify::NotifyMode::Off,
        term_caps: crate::notify::TermCaps::default(),
        notif_prev: None,
        cfg: drover_core::config::UiConfig::default(),
        scrollback: drover_core::config::DEFAULT_SCROLLBACK,
        poll_ticks: 1,
    };
    // The engine: the FIRST TaskGet answers the running moment (no
    // output yet), every later one answers the finished task — the
    // completion arriving while the modal stays open.
    let asks = AtomicUsize::new(0);
    let engine = std::thread::spawn(move || {
        while let Some(msg) = rx.blocking_recv() {
            if let UiRequest::Cmd { reply, .. } = msg {
                let n = asks.fetch_add(1, Ordering::SeqCst);
                let mut t = sample_task();
                if n == 0 {
                    t.status = drover_core::remote_agents_shared::TaskStatus::Running;
                    t.result = None;
                    t.exit_code = None;
                } else {
                    t.status = drover_core::remote_agents_shared::TaskStatus::Done;
                    t.result = Some("w798-live-proof".into());
                }
                let _ = reply.send(Ok(drover_core::remote_agents_shared::CommandResult::Task {
                    task: t,
                }));
            }
        }
    });
    let board = drover_core::board::shared();
    {
        let mut b = board.blocking_write();
        b.workflows = vec![wf(Some("t-1".into()))];
    }
    let b = board.blocking_read().clone();
    handle_key(&mut ui, &b, key(KeyCode::Char('t'), KeyModifiers::NONE)).unwrap();
    // The initial fill lands the RUNNING moment.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        ui.drain_jobs();
        if matches!(
            &ui.modal,
            Some(Modal::TaskTranscript {
                task: Some(t),
                ..
            }) if t.status == drover_core::remote_agents_shared::TaskStatus::Running
        ) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the initial fill must land the running task"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    ui.drain_jobs();
    let job_after_fill = match &ui.modal {
        Some(Modal::TaskTranscript { job, .. }) => *job,
        other => panic!("the running fill: {other:?}"),
    };
    assert_eq!(job_after_fill, None, "fill consumes its job");
    // An off-cadence idle tick spends NO wire (job stays None).
    ui.refresh_transcript(1);
    assert!(
        matches!(&ui.modal, Some(Modal::TaskTranscript { job: None, .. })),
        "off-cadence ticks don't re-arm"
    );
    // The cadence tick re-arms the wire behind the OPEN modal — the
    // discriminator: the old code had no re-arm at all.
    ui.refresh_transcript(crate::transcript::REFRESH_TICKS);
    assert!(
        matches!(&ui.modal, Some(Modal::TaskTranscript { job: Some(_), .. })),
        "the cadence tick re-arms the refetch"
    );
    // The refreshed answer lands: DONE with the reply.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        ui.drain_jobs();
        if matches!(
            &ui.modal,
            Some(Modal::TaskTranscript {
                task: Some(t),
                ..
            }) if t.status == drover_core::remote_agents_shared::TaskStatus::Done
        ) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the refreshed completion must land in the open modal"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // ONE frame of the still-open modal carries the answer — the old
    // snapshot rendered `running / (no output)` until Esc.
    let frame = form_frame_at(&mut ui, 92, 42);
    assert!(
        frame.contains("w798-live-proof"),
        "the completion is IN the frame:\n{frame}"
    );
    assert!(
        frame.contains("status   done"),
        "the status flipped in place:\n{frame}"
    );
    // A terminal task stops the polling: no re-arm on cadence.
    ui.refresh_transcript(crate::transcript::REFRESH_TICKS);
    assert!(
        matches!(&ui.modal, Some(Modal::TaskTranscript { job: None, .. })),
        "a terminal task never re-arms"
    );
    // Esc closes for real; a refresh on a closed modal is a silent no-op.
    let m = ui.modal.clone().unwrap();
    modal_key(&mut ui, &b, m, &esc()).unwrap();
    assert!(ui.modal.is_none());
    ui.refresh_transcript(crate::transcript::REFRESH_TICKS);
    assert!(ui.modal.is_none(), "no modal — nothing re-arms");
    drop(ui.req);
    let _ = engine.join();
}

/// Wave 798's never-closes rule: a REFRESH that finds nothing (host
/// forgot the task mid-read) keeps the held snapshot and stops the
/// polling — only the INITIAL fill answers hard with the toast.
#[test]
fn transcript_refresh_not_found_keeps_the_snapshot() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    let mut held = sample_task();
    held.status = drover_core::remote_agents_shared::TaskStatus::Running;
    ui.modal = Some(Modal::TaskTranscript {
        wf_name: "w".into(),
        agent: "local".into(),
        task: Some(held.clone()),
        scroll: 3,
        hx: 1,
        at_tail: false,
        verify: vec!["── verify journal ──".into()],
        wf_id: None,
        verify_ts: 0,
        receipt: None,
        job: Some(7),
        restore: None,
        filter: None,
        applied: String::new(),
        history: Vec::new(),
        hcur: 0,
    });
    ui.fill_task(7, Ok(None));
    match &ui.modal {
        Some(Modal::TaskTranscript {
            task,
            job,
            scroll,
            hx,
            receipt,
            ..
        }) => {
            assert_eq!(task.as_ref().map(|t| t.status), Some(held.status));
            assert_eq!(*job, None, "polling stops");
            assert_eq!(*scroll, 3, "the reading position survives");
            assert_eq!(*hx, 1);
            assert_eq!(*receipt, None);
        }
        other => panic!("the reading surface never closes itself: {other:?}"),
    }
    assert!(ui.toasts.is_empty(), "a refresh failure is not a toast");
}

/// The refresh's wire error is equally non-fatal mid-read: the
/// snapshot stays (the initial fill still answers hard).
#[test]
fn transcript_refresh_error_keeps_snapshot_initial_fill_still_closes() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    let mut held = sample_task();
    held.status = drover_core::remote_agents_shared::TaskStatus::Running;
    // Mid-read error: keep the snapshot, stop polling.
    ui.modal = Some(Modal::TaskTranscript {
        wf_name: "w".into(),
        agent: "local".into(),
        task: Some(held.clone()),
        scroll: 0,
        hx: 0,
        at_tail: false,
        verify: Vec::new(),
        wf_id: None,
        verify_ts: 0,
        receipt: None,
        job: Some(7),
        restore: None,
        filter: None,
        applied: String::new(),
        history: Vec::new(),
        hcur: 0,
    });
    ui.fill_task(7, Err("wire down".into()));
    assert!(matches!(
        &ui.modal,
        Some(Modal::TaskTranscript {
            task: Some(_),
            job: None,
            ..
        })
    ));
    assert!(ui.toasts.is_empty());
    // The initial fill (no snapshot yet) still closes with the toast.
    ui.modal = Some(Modal::TaskTranscript {
        wf_name: "w".into(),
        agent: "local".into(),
        task: None,
        scroll: 0,
        hx: 0,
        at_tail: false,
        verify: Vec::new(),
        wf_id: None,
        verify_ts: 0,
        receipt: None,
        job: Some(9),
        restore: None,
        filter: None,
        applied: String::new(),
        history: Vec::new(),
        hcur: 0,
    });
    ui.fill_task(9, Err("wire down".into()));
    assert!(ui.modal.is_none(), "the initial fill answers hard");
    assert!(!ui.toasts.is_empty(), "the error is spoken");
}

/// Wave 799: the verify journal follows the workflow's BOARD heartbeat
/// while the transcript is open. 798 made the task body live; the pass
/// recorded AFTER the open (the engine records verify before the board
/// sees ended) used to stay invisible for the whole read.
#[test]
fn verify_journal_lands_in_the_open_transcript_when_the_board_moves() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Workflows;
    let id = "w799-verify-heartbeat";
    // The store holds the pass (as the engine records it: command,
    // exit, output); the board row is NEWER than the modal's stamp —
    // the workflow ended while we read. A PRIVATE board (not the
    // global singleton) keeps the pin deterministic against parallel
    // tests that rewrite the shared board.
    ui.store
        .record(
            "verify",
            id,
            "$ echo verify-pass-799\nexit 0\nverify-pass-799",
        )
        .unwrap();
    let board: drover_core::SharedBoard =
        std::sync::Arc::new(tokio::sync::RwLock::new(drover_core::Board::default()));
    {
        let mut b = board.blocking_write();
        b.workflows = vec![wf(Some("t-1".into()))];
        b.workflows[0].id = id.into();
        b.workflows[0].state = "ended:done".into();
        b.workflows[0].state_changed_at = 200;
    }
    ui.board = board.clone();
    let mut held = sample_task();
    held.status = drover_core::remote_agents_shared::TaskStatus::Done;
    ui.modal = Some(Modal::TaskTranscript {
        wf_name: "w799".into(),
        agent: "local".into(),
        task: Some(held),
        scroll: 0,
        hx: 0,
        at_tail: false,
        verify: Vec::new(),
        wf_id: Some(id.into()),
        verify_ts: 100,
        receipt: None,
        job: None,
        restore: None,
        filter: None,
        applied: String::new(),
        history: Vec::new(),
        hcur: 0,
    });
    // ONE frame: the journal is read from the store and painted.
    let frame = form_frame_at(&mut ui, 92, 42);
    assert!(
        frame.contains("── verify journal ──"),
        "the WHY lands in the open modal:\n{frame}"
    );
    assert!(
        frame.contains("verify-pass-799"),
        "the pass's evidence is in the frame:\n{frame}"
    );
    // The stamp advanced with the read — the next quiet frame does not
    // re-read (and the modal keeps the journal).
    match &ui.modal {
        Some(Modal::TaskTranscript {
            verify_ts, verify, ..
        }) => {
            assert_eq!(*verify_ts, 200, "the heartbeat stamp moved");
            assert!(
                verify.iter().any(|l| l == "── verify journal ──"),
                "the journal stays in the modal"
            );
        }
        other => panic!("the transcript survives the refresh: {other:?}"),
    }
    // Quiet board → nothing re-reads, nothing changes.
    let frame = form_frame_at(&mut ui, 92, 42);
    assert!(frame.contains("── verify journal ──"));
    // A stale stamp on a RESUME transcript (wf_id: None) never reads,
    // even with the freshest possible row.
    ui.modal = Some(Modal::TaskTranscript {
        wf_name: "echo".into(),
        agent: "local".into(),
        task: None,
        scroll: 0,
        hx: 0,
        at_tail: false,
        verify: Vec::new(),
        wf_id: None,
        verify_ts: 0,
        receipt: Some("receipt".into()),
        job: None,
        restore: None,
        filter: None,
        applied: String::new(),
        history: Vec::new(),
        hcur: 0,
    });
    let frame = form_frame_at(&mut ui, 92, 42);
    assert!(
        !frame.contains("── verify journal ──"),
        "the resume path has no workflow to follow:\n{frame}"
    );
}

#[test]
fn transcript_arrows_scroll_horizontally_and_esc_still_closes() {
    // P1.4 dobór on the real handler: ←/→ scroll the hx offset (so a
    // long output line's tail is readable), saturate at 0, and Esc still
    // closes — no regression to the esc guard.
    let (wake, _wr) = mpsc::channel::<()>(1);
    let (req, mut rx) = mpsc::channel::<UiRequest>(8);
    let (job_tx, jobs) = std::sync::mpsc::channel::<JobDone>();
    let (send_tx, _send_rx) = std::sync::mpsc::sync_channel::<SendJob>(SEND_QUEUE_CAP);
    let (read_tx, _read_rx) = std::sync::mpsc::sync_channel::<ReadJob>(READ_QUEUE_CAP);
    let mut ui = Ui {
        own_session: None,
        board: drover_core::board::shared(),
        store: Arc::new(Store::load(std::env::temp_dir().join("drover-thx.db"))),
        wake,
        locally_failed_mail: Vec::new(),
        locally_cancelled_wf: Vec::new(),
        req,
        job_tx,
        jobs,
        send_tx,
        read_tx,
        strip_host: None,
        view: View::Workflows,
        agent_idx: 0,
        sel_id: String::new(),
        sel_name: String::new(),
        roster_seen: false,
        panes: Vec::new(),
        pane_idx: 0,
        pane_sel: None,
        pending_pane: None,
        fleet_search: None,
        screen: String::new(),
        scroll: 0,
        screen_h: 0,
        screen_w: 150,
        tree_h: 0,
        history: 0,
        input: crate::text_editor::TextEditor::new("", false),
        hist: crate::input_history::InputHistory::default(),
        direct: false,
        direct_buf: String::new(),
        clip: String::new(),
        ticks: 0,
        wf_idx: 0,
        wf_sel_id: String::new(),
        wf_filter: crate::wf_filter::WfFilter::default(),
        seen_wf: std::collections::HashMap::new(),
        wf_boot_seeded: false,
        seen_env: std::collections::HashMap::new(),
        mail_boot_seeded: false,
        hit: Hit::default(),
        wf_item_of: Vec::new(),
        tree_idx: 0,
        tree_sel: None,
        tree_offset: 0,
        expanded: std::collections::HashSet::new(),
        pane_activity: std::collections::HashMap::new(),
        fleet: Default::default(),
        prev_aim: None,
        copy: None,
        copy_search: None,
        copy_search_back: false,
        copy_last_back: false,
        copy_last: None,
        copy_hit: None,
        mouse_sel: None,
        mouse_gest: Default::default(),
        modal: None,
        detail: None,
        detail_scroll: 0,
        detail_hx: 0,
        detail_h: 0,
        card_scroll: std::collections::HashMap::new(),
        card_h: 0,
        card_agent: None,
        modal_h: 0,
        toasts: Vec::new(),
        notify_mode: crate::notify::NotifyMode::Off,
        term_caps: crate::notify::TermCaps::default(),
        notif_prev: None,
        cfg: drover_core::config::UiConfig::default(),
        scrollback: drover_core::config::DEFAULT_SCROLLBACK,
        poll_ticks: 1,
    };
    let engine = std::thread::spawn(move || {
        while let Some(msg) = rx.blocking_recv() {
            if let UiRequest::Cmd { reply, .. } = msg {
                let task = sample_task();
                let _ = reply.send(Ok(drover_core::remote_agents_shared::CommandResult::Task {
                    task,
                }));
            }
        }
    });
    let board = drover_core::board::shared();
    {
        let mut b = board.blocking_write();
        b.workflows = vec![wf(Some("t-1".into()))];
    }
    let b = board.blocking_read().clone();
    handle_key(&mut ui, &b, key(KeyCode::Char('t'), KeyModifiers::NONE)).unwrap();
    // Left at 0 saturates; Right advances hx (the offset is what renders a
    // long line's tail).
    handle_key(&mut ui, &b, key(KeyCode::Left, KeyModifiers::NONE)).unwrap();
    assert!(matches!(
        &ui.modal,
        Some(Modal::TaskTranscript { hx: 0, .. })
    ));
    handle_key(&mut ui, &b, key(KeyCode::Right, KeyModifiers::NONE)).unwrap();
    handle_key(&mut ui, &b, key(KeyCode::Right, KeyModifiers::NONE)).unwrap();
    assert!(matches!(
        &ui.modal,
        Some(Modal::TaskTranscript { hx: 2, .. })
    ));
    // vertical scroll still works while hx is set…
    handle_key(&mut ui, &b, key(KeyCode::Char('j'), KeyModifiers::NONE)).unwrap();
    assert!(matches!(
        &ui.modal,
        Some(Modal::TaskTranscript {
            hx: 2,
            scroll: 1,
            ..
        })
    ));
    // …and Esc closes for real.
    handle_key(&mut ui, &b, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
    assert!(
        ui.modal.is_none(),
        "Esc closes the transcript after hscroll"
    );
    drop(ui.req);
    let _ = engine.join();
}

#[test]
fn f4_opens_the_settings_modal_on_the_real_handler() {
    // P3 #11: F4 must open (and Esc re-close) the settings modal from any
    // view — the "settings != nothing" guarantee. F1 stays help.
    let mut ui = crate::ui::key_close_tests::bare_ui();
    let board = drover_core::board::shared();
    let b = board.blocking_read().clone();
    handle_key(&mut ui, &b, key(KeyCode::F(4), KeyModifiers::NONE)).unwrap();
    match &ui.modal {
        Some(Modal::Settings) => {
            // The modal carries no snapshot: the VALUES live in ui.cfg
            // (the renderer reads them there every frame).
            assert_eq!(ui.cfg.scrollback, drover_core::config::DEFAULT_SCROLLBACK);
            assert_eq!(ui.cfg.poll_ms, drover_core::config::DEFAULT_POLL_MS);
            assert_eq!(ui.cfg.notify, "osc9");
        }
        other => panic!("F4 must open Settings, got {other:?}"),
    }
    // Esc closes for real (guard: no invisible modal eating keys). The
    // Esc goes through handle_key — the real routing, not modal_key.
    let _m = ui.modal.clone().unwrap();
    handle_key(&mut ui, &b, esc()).unwrap();
    assert!(ui.modal.is_none(), "Esc closes the settings modal");
    // F1 still shows help, not settings — the two readonly modals do not
    // overlap.
    handle_key(&mut ui, &b, key(KeyCode::F(1), KeyModifiers::NONE)).unwrap();
    assert!(matches!(ui.modal, Some(Modal::Info { .. })));
}

#[test]
fn the_open_settings_modal_reads_the_running_config_not_a_snapshot() {
    // The 1021 live find: the modal carried an OPEN-TIME clone of ui.cfg —
    // a config.toml reload while it was open left it selling osc9/1000 ms
    // against its own words ("shows what you are actually running"; the
    // reload line already said "notify bell, poll 750 ms" in the very file
    // the modal names). The renderer reads ui.cfg — the one source the
    // live reload updates — so an OPEN modal follows the reload.
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.cfg = drover_core::config::UiConfig {
        scrollback: 1500,
        poll_ms: 500,
        ..drover_core::config::UiConfig::default()
    };
    let board = drover_core::board::shared();
    let b = board.blocking_read().clone();
    handle_key(&mut ui, &b, key(KeyCode::F(4), KeyModifiers::NONE)).unwrap();
    assert!(matches!(ui.modal, Some(Modal::Settings)));
    // The custom values render (the old "carries the resolved config" pin,
    // on the new one-source path).
    let s = draw_modal(&mut ui, 150, 44);
    assert!(
        s.contains("1500 lines"),
        "the resolved scrollback renders: {s}"
    );
    assert!(s.contains("500 ms"), "the resolved poll renders: {s}");

    // The REAL reload path: apply_ui_config is what the tick loop calls
    // when config.toml changes on disk — under the OPEN modal.
    let fresh = drover_core::config::UiConfig {
        notify: "bell".into(),
        poll_ms: 750,
        path: Some("/tmp/opencode/e2e-cfg/config.toml".into()),
        ..drover_core::config::UiConfig::default()
    };
    ui.apply_ui_config(&fresh);
    let s = draw_modal(&mut ui, 150, 44);
    assert!(s.contains("bell"), "the reload reached the OPEN modal: {s}");
    assert!(
        s.contains("750 ms"),
        "the reload reached the OPEN modal: {s}"
    );
    assert!(
        s.contains("config.toml"),
        "the file row follows the reload too: {s}"
    );
    assert!(
        !s.contains("500 ms"),
        "no stale snapshot tail survives: {s}"
    );
}

/// Draws ONLY the open modal (the pin's subject) — the modal_window_fact
/// style: the renderer reads ui.cfg, the frame must follow it.
fn draw_modal(ui: &mut Ui, w: u16, h: u16) -> String {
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

#[test]
fn enter_on_a_show_more_row_reveals_every_pane() {
    // P2 #8: the "… N more" row is a door, not a leaf — Enter on it must
    // drop the whole pane list into the tree (via the more_key), or a host
    // with 30 panes is unusable.
    use drover_core::models::Detected;
    use drover_core::remote_agents_shared::PaneInfo;
    use drover_core::AgentKind;
    let mut b = drover_core::Board {
        agents: vec![drover_core::AgentInfo {
            id: "a1".into(),
            name: "kkk".into(),
            mode: drover_core::remote_agents_shared::AgentMode::Bypass,
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "h".into(),
            tags: Vec::new(),
            platform: Default::default(),
            version: "0.1.52".into(),
            autonomous: true,
            accepts_commands: true,
            connected_at: 0,
            connections: None,
            session_id: None,
            update_available: None,
        }],
        ..Default::default()
    };
    b.detected.insert(
        "a1".into(),
        vec![Detected {
            kind: AgentKind::Opencode,
            home: "/home/kkk".into(),
            config_root: String::new(),
            data_root: String::new(),
        }],
    );
    let panes: Vec<PaneInfo> = (0..12)
        .map(|i| PaneInfo {
            target: format!("ra:op{i}.0"),
            pane_id: format!("%{i}"),
            session: "ra".into(),
            window: format!("op{i}"),
            command: "opencode".into(),
            dead: false,
        })
        .collect();
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Hosts;
    ui.agent_idx = 0;
    ui.panes = panes;
    ui.expanded.insert("host:a1".into());
    ui.expanded.insert("cli:a1:opencode".into());
    let idx = hosts_tree(&b, &ui)
        .iter()
        .position(|r| r.kind == TreeKind::More)
        .expect("over-cap shows a More row");
    ui.tree_idx = idx;
    crate::hosts::host_keys(&mut ui, &b, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(
        ui.expanded.contains("more:a1:opencode"),
        "Enter on the More row must reveal all: {:?}",
        ui.expanded
    );
}

/// Wave 1101's live ghost, pinned on the pure layer (the handoff's
/// prescription): `x` on an active row OPENS the Confirm — and the
/// full-frame render DRAWS its box. The state that holds the keyboard and
/// the paint are one fact on this layer; the live ghost was invisible for
/// 14+ minutes while functional, so the hunt moved BETWEEN the key and the
/// draw. If this ever reddens, the root is here (state or paint), not in
/// the loop.
#[test]
fn x_on_an_active_row_opens_a_confirm_whose_box_paints_in_the_frame() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let now = drover_core::now_ms();
    let wf = drover_core::workflow::Workflow {
        id: "w1102".into(),
        name: "w1102g".into(),
        sources: Vec::new(),
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        prompt: "p".into(),
        verify: None,
        max_iterations: 1,
        require_gate: true,
        state: "needs_human".into(),
        iterations: 0,
        fired_task: None,
        note: None,
        created_at: now,
        state_changed_at: now,
        wake_at: None,
        fired_task_status: None,
    };
    {
        let mut b = ui.board.blocking_write();
        b.workflows = vec![wf];
    }
    ui.view = View::Workflows;
    let board = ui.board.blocking_read().clone();
    ui.record_wf_sel(&board, 0);
    handle_key(&mut ui, &board, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
    assert!(
        matches!(ui.modal, Some(Modal::Confirm { .. })),
        "x on an active row opens the confirm"
    );
    // The FULL frame (views → detail → modal → toasts), not the modal
    // alone: the ghost lived in the layering, so the pin watches the same
    // composite the screen shows.
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 44)).unwrap();
    term.draw(|f| render(f, &board, &mut ui)).unwrap();
    let buf = term.backend().buffer();
    let frame: String = (0..44)
        .map(|y| (0..150).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        frame.contains("cancel workflow 'w1102g'?"),
        "the confirm's question paints IN the frame buffer"
    );
    assert!(
        frame.contains("┌ confirm"),
        "the confirm's box border paints IN the frame buffer"
    );
    // The answer hand the modal's own hint promises must be in frame too —
    // the box the operator cannot see must still say how to answer it.
    assert!(
        frame.contains("y yes · any other key no"),
        "the confirm's keys hint paints"
    );
    // Wave 1103 ties the flush eye to this path: the question is the
    // NEEDLE the loop extracts from the modal and looks for in the
    // backend's written bytes — here the needle and the frame agree, so
    // a live divergence (bytes without the question under a paint claim)
    // is the diff's lie, not the state's.
    let Some(Modal::Confirm { question, .. }) = &ui.modal else {
        panic!("the confirm is still up after the draw");
    };
    assert!(
        frame.contains(question.as_str()),
        "the flush eye's needle reads back from the frame"
    );
    // And this exact open is a transition — the anti-diff-blind guard
    // must have re-armed the baseline before the frame that painted it.
    assert!(
        paint_watch::repaint_on_modal_transition(false, ui.modal.is_some()),
        "x opening the confirm is an opening transition"
    );
}

/// The flush eye pinned against the REAL byte layout (wave 1103): the
/// live open frame said `carried=false` on 4883 bytes while the capture
/// showed the question — the diff skips cells equal to the baseline
/// (a default-styled space equals a blank), so the question's spaces
/// never reach the bytes and the words arrive separated by cursor moves.
/// This renders the REAL confirm through the real backend+watch and
/// pins the whole chain: raw bytes do NOT carry the question, the
/// squashed match DOES — the instrument's `carried` is true exactly
/// when the words went out the door.
#[test]
fn the_flush_eye_reads_the_confirm_through_the_real_backend_bytes() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let now = drover_core::now_ms();
    let wf = drover_core::workflow::Workflow {
        id: "w1103".into(),
        name: "w1104".into(),
        sources: Vec::new(),
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        prompt: "p".into(),
        verify: None,
        max_iterations: 1,
        require_gate: true,
        state: "needs_human".into(),
        iterations: 0,
        fired_task: None,
        note: None,
        created_at: now,
        state_changed_at: now,
        wake_at: None,
        fired_task_status: None,
    };
    {
        let mut b = ui.board.blocking_write();
        b.workflows = vec![wf];
    }
    ui.view = View::Workflows;
    let board = ui.board.blocking_read().clone();
    ui.record_wf_sel(&board, 0);
    handle_key(&mut ui, &board, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
    let watch = paint_watch::FrameWatch::new();
    let backend = ratatui::backend::CrosstermBackend::new(paint_watch::WatchWriter::new(
        std::io::sink(),
        watch.clone(),
    ));
    let mut term = ratatui::Terminal::new(backend).unwrap();
    term.draw(|f| render(f, &board, &mut ui)).unwrap();
    let (bytes, text) = watch.drain();
    let Some(Modal::Confirm { question, .. }) = &ui.modal else {
        panic!("the confirm is up after the draw");
    };
    let plain = paint_watch::strip_ansi(&text);
    assert!(bytes > 1000, "a full-frame paint wrote {bytes} bytes");
    assert!(
        !plain.contains(question.as_str()),
        "precondition: the RAW stripped stream lost the question's spaces"
    );
    assert!(
        paint_watch::carries(&plain, question),
        "the squashed match carries the question the terminal really received"
    );
}

/// The trace's short word (wave 1104): the per-frame/swallow traces must
/// name the modal without printing its payload — the help body flooded
/// the log 6.9MB a minute during the 1103 hunt and trim_log evicted the
/// hunt's own evidence. The exhaustive match itself (no wildcard arm) is
/// the structural guard: a future variant must name itself to compile.
#[test]
fn the_modal_trace_names_are_short_and_explicit() {
    let named = |m: &Modal| modal_name(m);
    // The hunt's protagonists, by their exact words.
    let confirm = Modal::Confirm {
        question: "cancel workflow 'w1104'?".into(),
        then_do: Box::new(Action::CancelWorkflow {
            id: "id".into(),
            name: "w1104".into(),
        }),
        restore: None,
    };
    assert_eq!(named(&confirm), "confirm");
    let info = Modal::Info {
        title: " help ".into(),
        body: "the whole help body would flood here".into(),
        scroll: 0,
        filter: None,
        applied: String::new(),
    };
    assert_eq!(named(&info), "info");
    // Every name is a lowercase word — greppable, no Debug noise.
    for name in [named(&confirm), named(&info), modal_name(&Modal::Settings)] {
        assert!(!name.is_empty());
        assert!(
            name.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
            "the name {name} is a short word, not Debug"
        );
        assert!(name.len() < 24, "the name {name} stays short");
    }
    // And none of the names carries the payload it replaced.
    assert!(!named(&info).contains("help body"));
}

/// The approve verdict's ERROR leg, live through the REAL board key
/// handler: a store that cannot write (a corrupt file — sqlite's own
/// words) must speak `approve failed: …` and the console must STAY. The
/// old board path `?`-ed the store error into the run loop, which ends
/// the process — one transient sqlite hiccup (the 5 s busy timeout
/// exhausted, a disk error) was a farewell, not a verdict.
#[test]
fn a_broken_store_speaks_its_approve_error_and_the_console_stays() {
    let mut ui = bare_ui();
    let broken = std::env::temp_dir().join("drover-approve-broken.db");
    std::fs::write(&broken, b"not a sqlite database at all").unwrap();
    ui.store = std::sync::Arc::new(Store::load(broken));
    let wf = Workflow {
        id: "w1125".into(),
        name: "w1125".into(),
        sources: vec![],
        join: drover_core::Join::All,
        dst_agent: "local".into(),
        prompt: "p".into(),
        verify: None,
        max_iterations: 1,
        require_gate: true,
        state: "needs_human:no sources — the join is vacuously met: approve to dispatch".into(),
        iterations: 0,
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
    ui.record_wf_sel(&board, 0);
    let res = handle_key(&mut ui, &board, key(KeyCode::Char('y'), KeyModifiers::NONE));
    assert!(
        res.is_ok(),
        "a store error is a verdict now, not a quit: {res:?}"
    );
    let t = ui.toasts.last().expect("the verdict spoke").text.clone();
    assert!(
        t.starts_with("approve failed: "),
        "the error names itself: {t}"
    );
    assert!(
        !t.contains("not parked"),
        "an error never claims the refusal: {t}"
    );
    assert!(
        !t.contains("approved"),
        "an error never claims the release: {t}"
    );
}

/// The detail card's `y` ERROR leg: the old `_` arm turned "the write
/// failed" into "not parked at a gate" — a lie about a row that may well
/// be parked. The same broken store now speaks its own words through the
/// shared verdict, and the contract stays open (a reading surface never
/// closes itself).
#[test]
fn the_details_y_names_a_store_error_instead_of_the_refusal_lie() {
    let mut ui = bare_ui();
    let broken = std::env::temp_dir().join("drover-approve-broken.db");
    std::fs::write(&broken, b"not a sqlite database at all").unwrap();
    ui.store = std::sync::Arc::new(Store::load(broken));
    {
        let mut b = ui.board.blocking_write();
        b.workflows = Vec::new(); // the name falls through to the store, then the id8
    }
    let board = ui.board.blocking_read().clone();
    ui.view = View::Workflows;
    ui.detail = Some(Detail::Workflow("1125aa00".into()));
    handle_key(&mut ui, &board, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
    let t = ui.toasts.last().expect("the verdict spoke").text.clone();
    assert!(
        t.starts_with("approve failed: "),
        "the error names itself: {t}"
    );
    assert!(
        !t.contains("not parked"),
        "an error never claims the refusal (the old lie): {t}"
    );
    assert!(ui.detail.is_some(), "the contract stays open");
}
