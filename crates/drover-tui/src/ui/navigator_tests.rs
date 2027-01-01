//! The fleet navigator's pins (ctrl+g): the pure rows/filter layer, the
//! real-router round-trip (open → filter → land), and the painted frame.

#![cfg(test)]

use super::*;
use crate::navigator::{nav_filter, nav_rows};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drover_core::agent_state::AgentState;
use key_close_tests::bare_ui;

fn pane(target: &str, command: &str, dead: bool) -> drover_core::remote_agents_shared::PaneInfo {
    drover_core::remote_agents_shared::PaneInfo {
        target: target.into(),
        pane_id: "%1".into(),
        session: "ra".into(),
        window: "1".into(),
        command: command.into(),
        dead,
    }
}

fn agent(id: &str, name: &str, accepts: bool) -> drover_core::AgentInfo {
    drover_core::AgentInfo {
        id: id.into(),
        name: name.into(),
        mode: drover_core::remote_agents_shared::AgentMode::Bypass,
        os: "linux".into(),
        arch: "x86_64".into(),
        hostname: "h".into(),
        tags: Vec::new(),
        platform: Default::default(),
        version: "0.1.52".into(),
        autonomous: true,
        accepts_commands: accepts,
        connected_at: 0,
        connections: None,
        session_id: None,
        update_available: None,
    }
}

/// Two agents: `kkk` (runs things, cached panes) and `drover` (send-only —
/// its cache is empty BY CAPABILITY). The rows speak roster order: an
/// agent row, then its live panes; dead panes are skipped (the navigator
/// jumps to living surfaces); the send-only host carries no pane rows and
/// says why.
#[test]
fn rows_build_roster_order_skip_dead_and_speak_send_only() {
    let agents = vec![agent("id-k", "kkk", true), agent("id-d", "drover", false)];
    let mut cache = std::collections::HashMap::new();
    cache.insert(
        "id-k".to_string(),
        vec![
            pane("ra:0.0", "bash", false),
            pane("ra:0.1", "opencode", true),
        ],
    );
    let states = |_: &str, _: &str| None;
    let rows = nav_rows(&agents, 9, &[], &cache, None, &states);
    assert_eq!(rows.len(), 3, "kkk agent+pane, drover agent only: {rows:?}");
    // Roster order: kkk's group, then drover's.
    assert_eq!(rows[0].host, "kkk");
    assert_eq!(rows[0].target, None);
    assert_eq!(rows[0].label(), "kkk · 1 pane");
    assert_eq!(rows[1].target.as_deref(), Some("ra:0.0"));
    assert_eq!(rows[1].command, "bash");
    // Unseen state reads idle (the strip's own default).
    assert_eq!(rows[1].state, Some(AgentState::Idle));
    // The dead pane (ra:0.1) is NOT a row.
    assert!(
        rows.iter().all(|r| r.target.as_deref() != Some("ra:0.1")),
        "dead panes are not jumpable: {rows:?}"
    );
    // Send-only: honest words, no pane rows.
    assert_eq!(rows[2].host, "drover");
    assert!(rows[2].send_only);
    assert_eq!(rows[2].label(), "drover · send-only");
}

/// The aimed agent's rows come from the LIVE strip (own_idx), the others
/// from the cache — the same merge the tree speaks. A command-capable
/// host with a COLD cache says so — "0 panes" would lie.
#[test]
fn rows_read_the_aimed_strip_and_the_foreign_cache() {
    let agents = vec![agent("id-a", "local", true), agent("id-b", "kkk", true)];
    let own = vec![pane("ra:9.0", "bash", false)];
    let mut cache = std::collections::HashMap::new();
    cache.insert("id-b".to_string(), vec![pane("ra:1.0", "opencode", false)]);
    let states = |_: &str, _: &str| None;
    let rows = nav_rows(&agents, 0, &own, &cache, None, &states);
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[1].target.as_deref(), Some("ra:9.0"), "the aimed strip");
    assert_eq!(rows[3].target.as_deref(), Some("ra:1.0"), "the cache");
    cache.clear();
    let rows = nav_rows(&agents, 0, &own, &cache, None, &states);
    // local agent + own pane + kkk agent (its cache went cold).
    assert_eq!(rows.len(), 3, "{rows:?}");
    assert_eq!(rows[2].label(), "kkk · no panes seen yet");
}

/// The console's own session's panes are NOT rows (the strip's rule: the
/// pane you sit in is not a destination — jumping there would land
/// "gone"). The rule matches the foreign peek's own filter.
#[test]
fn own_session_panes_are_not_rows() {
    let agents = vec![agent("id-k", "kkk", true)];
    let mut cache = std::collections::HashMap::new();
    cache.insert(
        "id-k".to_string(),
        vec![
            pane("e2e:bash.0", "bash", false), // the console's own pane
            pane("ra:0.0", "bash", false),     // a real hosted pane
        ],
    );
    let states = |_: &str, _: &str| None;
    let rows = nav_rows(&agents, 9, &[], &cache, Some("e2e"), &states);
    assert_eq!(rows.len(), 2, "agent row + the hosted pane only: {rows:?}");
    assert_eq!(rows[0].label(), "kkk · 1 pane");
    assert_eq!(rows[1].target.as_deref(), Some("ra:0.0"));
    // No own session known (a bare console): nothing to filter.
    let rows = nav_rows(&agents, 9, &[], &cache, None, &states);
    assert_eq!(rows.len(), 3, "without the session word both panes show");
}

/// The herdr contract: tokens match INDEPENDENTLY (order-free), each a
/// case-insensitive substring of the haystack; a state word is an
/// ordinary token; an empty query shows everything.
#[test]
fn filter_matches_tokens_independently_and_state_words() {
    let agents = vec![agent("id-k", "kkk", true), agent("id-l", "local", true)];
    let mut cache = std::collections::HashMap::new();
    cache.insert(
        "id-k".to_string(),
        vec![
            pane("ra:0.op", "opencode", false),
            pane("ra:0.sh", "bash", false),
        ],
    );
    cache.insert("id-l".to_string(), vec![pane("ra:1.sh", "bash", false)]);
    let states = |a: &str, t: &str| match (a, t) {
        ("id-k", "ra:0.op") => Some(AgentState::Waiting),
        ("id-l", "ra:1.sh") => Some(AgentState::Working),
        _ => None,
    };
    let rows = nav_rows(&agents, 9, &[], &cache, None, &states);
    let q = |s: &str| nav_filter(&rows, s);
    // Everything on empty.
    assert_eq!(q("").len(), rows.len());
    // Order-free tokens: host + command, either order.
    assert_eq!(q("kkk opencode"), vec![1], "kkk's opencode pane");
    assert_eq!(q("opencode kkk"), vec![1], "the same, reversed");
    // Case-insensitive.
    assert_eq!(q("KKK OPEN"), vec![1]);
    // AND across tokens: `local bash` narrows to local's pane.
    assert_eq!(q("local bash"), vec![4]);
    // `local opencode` matches NOTHING (the tokens must all hit ONE row).
    assert!(q("local opencode").is_empty(), "AND, not OR");
    // The state word narrows the fleet to the holders.
    assert_eq!(q("waiting"), vec![1], "kkk's opencode holds the question");
    assert_eq!(q("working"), vec![4]);
    // No match: empty (the render speaks the honest zero).
    assert!(q("zzzqqq").is_empty());
}

/// The painted agent words are findable (the 884 law on the navigator):
/// the popup paints `host · send-only`, `host · no panes seen yet` and
/// `host · 2 panes` — and the wave-1445 live walk caught the filter
/// refusing the very words it was showing (`send-only` typed against the
/// painted `drover · send-only` row → `no panes match`). The haystack
/// carries the agent row's own phrase now: the word you see is the word
/// you search. Red by construction on the old haystack.
#[test]
fn the_painted_agent_words_are_findable() {
    let agents = vec![
        agent("id-k", "kkk", true),
        agent("id-g", "ghost", true),
        agent("id-d", "drover", false),
    ];
    let mut cache = std::collections::HashMap::new();
    cache.insert(
        "id-k".to_string(),
        vec![
            pane("ra:0.op", "opencode", false),
            pane("ra:0.sh", "bash", false),
        ],
    );
    // ghost has no cache entry (the list never arrived) — unseen.
    let rows = nav_rows(&agents, 9, &[], &cache, None, &|_, _| None);
    let q = |s: &str| nav_filter(&rows, s);
    // 0 kkk agent · 1 op pane · 2 bash pane · 3 ghost agent · 4 drover agent
    // The capability word finds the capability row.
    assert_eq!(
        q("send-only"),
        vec![4],
        "the send-only row answers its own word"
    );
    // The cold-cache phrase finds the unseen row — whole or in tokens.
    assert_eq!(q("no panes seen yet"), vec![3]);
    assert_eq!(
        q("no panes"),
        vec![3],
        "a prefix token narrows to the unseen row"
    );
    // The count phrase: the word and the digit are honest needles; the
    // unseen row shares the word `panes` but not the digit.
    assert!(q("panes").contains(&0) && q("panes").contains(&3));
    assert_eq!(q("2 panes"), vec![0], "both tokens must hit ONE row");
    assert_eq!(q("2"), vec![0], "the painted count is searchable");
}

/// The real router: ctrl+g opens the navigator from a list view; typing
/// narrows (the query rides the MODAL state); ⏎ lands the cursor on the
/// pane of another host (pending jump after the switch — a manual move
/// outranks a jump, so the order matters); esc closes ALWAYS.
#[test]
fn the_router_opens_filters_lands_and_closes_for_real() {
    let mut ui = bare_ui();
    let board = ui.board.blocking_read().clone();
    let mut agents = board.agents.clone();
    agents.push(agent("id-k", "kkk", true));
    *ui.board.blocking_write() = drover_core::Board {
        agents,
        ..board.clone()
    };
    ui.fleet.pending_jump = Some(("x".into(), "y".into())); // a stale jump
    ui.view = View::Hosts;

    // ctrl+g opens.
    let ctrl_g = KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL);
    handle_key(&mut ui, &board, ctrl_g).unwrap();
    assert!(
        matches!(ui.modal, Some(Modal::Navigator { .. })),
        "ctrl+g opens the navigator"
    );

    // A pane of the OTHER host is a row; typing narrows; ⏎ lands with the
    // pending jump (the stale one died with select_agent — the jump set
    // AFTER the move, the ctrl+n order). The needle names the command
    // whole: a bare letter rides the agent rows too now that the painted
    // count phrase is searchable (the 1445 law).
    ui.panes.clear();
    let mut cache = std::collections::HashMap::new();
    cache.insert("id-k".to_string(), vec![pane("ra:7.0", "opencode", false)]);
    ui.fleet.panes = cache;
    for ch in "opencode".chars() {
        handle_key(
            &mut ui,
            &board,
            KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE),
        )
        .unwrap();
    }
    let Modal::Navigator { query, cursor } = ui.modal.clone().unwrap() else {
        panic!("navigator still open");
    };
    assert_eq!(
        query.as_str(),
        "opencode",
        "typing rides the modal's editor"
    );
    assert_eq!(cursor, 0, "a filter change parks the cursor at the head");
    let enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
    handle_key(&mut ui, &board, enter).unwrap();
    assert!(ui.modal.is_none(), "landing closes the popup");
    assert_eq!(ui.view, View::Screen, "the landing is the screen");
    assert_eq!(
        ui.agent_name(),
        "kkk",
        "the console moved to the row's host"
    );
    assert_eq!(
        ui.fleet.pending_jump,
        Some(("id-k".to_string(), "ra:7.0".to_string())),
        "the pane jump rides the id keyspace"
    );

    // Esc closes ALWAYS (the guard family covers the variant; this is the
    // living leg).
    handle_key(&mut ui, &board, ctrl_g).unwrap();
    let esc = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
    handle_key(&mut ui, &board, esc).unwrap();
    assert!(ui.modal.is_none(), "esc closes the navigator");
}

/// The aimed agent's pane row lands DIRECTLY (select_pane — no re-clear,
/// the 917 rule: a verb that cannot move switches nothing).
#[test]
fn a_pane_of_the_aimed_agent_lands_the_cursor_directly() {
    let mut ui = bare_ui();
    let board = ui.board.blocking_read().clone();
    let mut agents = board.agents.clone();
    agents.push(agent("id-a", "local", true));
    *ui.board.blocking_write() = drover_core::Board {
        agents,
        ..board.clone()
    };
    let board = ui.board.blocking_read().clone();
    ui.view = View::Screen;
    ui.panes = vec![
        pane("ra:0.0", "bash", false),
        pane("ra:0.1", "opencode", false),
    ];
    let mut cache = std::collections::HashMap::new();
    cache.insert(ui.agent_id(), ui.panes.clone());
    ui.fleet.panes = cache;

    let ctrl_g = KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL);
    handle_key(&mut ui, &board, ctrl_g).unwrap();
    // The rows: agent row, then two pane rows. Down to the SECOND pane.
    let down = KeyEvent::new(KeyCode::Down, KeyModifiers::NONE);
    handle_key(&mut ui, &board, down).unwrap();
    handle_key(&mut ui, &board, down).unwrap();
    let Modal::Navigator { cursor, .. } = ui.modal.clone().unwrap() else {
        panic!("open");
    };
    assert_eq!(cursor, 2, "the arrows walk the filtered rows");
    let enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
    handle_key(&mut ui, &board, enter).unwrap();
    assert!(ui.modal.is_none());
    assert_eq!(ui.agent_idx, 0, "no re-switch");
    assert_eq!(ui.pane_idx, 1, "the cursor dropped on the row's pane");
    assert_eq!(ui.fleet.pending_jump, None, "no jump needed");
}

/// The agent row lands on the host itself (the roster's head when the
/// popup opens — no pane rows between).
#[test]
fn an_agent_row_lands_on_the_host() {
    let mut ui = bare_ui();
    let board = ui.board.blocking_read().clone();
    let mut agents = board.agents.clone();
    agents.push(agent("id-k", "kkk", true));
    *ui.board.blocking_write() = drover_core::Board {
        agents,
        ..board.clone()
    };
    ui.view = View::Workflows;
    let ctrl_g = KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL);
    handle_key(&mut ui, &board, ctrl_g).unwrap();
    // Head row = the first agent row. ⏎ lands there.
    let enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
    handle_key(&mut ui, &board, enter).unwrap();
    assert!(ui.modal.is_none());
    assert_eq!(ui.view, View::Screen);
    assert_eq!(ui.agent_idx, 0, "the head row is the roster's head");
}

/// The popup paints: title, query line with its counter, the rows with
/// their state icons, the hint — and the honest empty when nobody
/// matches.
#[test]
fn the_frame_paints_rows_counter_and_selection() {
    let mut ui = bare_ui();
    let board = ui.board.blocking_read().clone();
    let mut agents = board.agents.clone();
    agents.push(agent("id-k", "kkk", true));
    *ui.board.blocking_write() = drover_core::Board {
        agents,
        ..board.clone()
    };
    let board = ui.board.blocking_read().clone();
    ui.view = View::Screen;
    ui.panes = vec![pane("ra:0.op", "opencode", false)];
    ui.fleet
        .panes
        .insert(ui.agent_id(), vec![pane("ra:0.op", "opencode", false)]);
    // The pane holds a question — the detector's own word.
    let id = ui.agent_id();
    ui.note_pane_text(&id, "ra:0.op", "opencode", "Continue? (y/n)", false);
    ui.modal = Some(Modal::Navigator {
        query: crate::text_editor::TextEditor::new("", true),
        cursor: 1,
    });
    let (w, h) = (80u16, 24u16);
    let backend = ratatui::backend::TestBackend::new(w, h);
    let mut term = ratatui::Terminal::new(backend).unwrap();
    term.draw(|f| render(f, &board, &mut ui)).unwrap();
    let buf = term.backend().buffer();
    let frame: String = (0..h)
        .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(frame.contains("fleet navigator"), "the title: {frame}");
    assert!(
        frame.contains("2 of 2"),
        "the counter (agent + pane): {frame}"
    );
    assert!(frame.contains("· 1 pane"), "the agent row's count: {frame}");
    assert!(frame.contains("◐"), "the waiting pane's icon: {frame}");
    assert!(frame.contains("ra:0.op"), "the pane row: {frame}");
    assert!(frame.contains("type to filter"), "the hint: {frame}");

    // A query nobody matches speaks the honest empty (the family rule).
    ui.modal = Some(Modal::Navigator {
        query: crate::text_editor::TextEditor::from("zzz"),
        cursor: 0,
    });
    let backend = ratatui::backend::TestBackend::new(w, h);
    let mut term = ratatui::Terminal::new(backend).unwrap();
    term.draw(|f| render(f, &board, &mut ui)).unwrap();
    let buf = term.backend().buffer();
    let frame: String = (0..h)
        .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(frame.contains("no panes match"), "the empty state: {frame}");
    assert!(frame.contains("0 of"), "the honest counter: {frame}");
}
