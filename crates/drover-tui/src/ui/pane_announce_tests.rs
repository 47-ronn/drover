//! The pane-state announce family, verbatim from key_close_tests.rs
//! (the 1285 slice): note_pane_text tracks pane text into agent state,
//! a waiting transition announces once and quietly, deaths announce
//! loud and never repeat — and a typed marker is never a question.

use super::*;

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
