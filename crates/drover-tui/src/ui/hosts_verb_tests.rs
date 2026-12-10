
//! Live find (wave 649 sweep): the hosts view had TWO sources of truth
//! about the host under the cursor — the card rendered `rows[tree_idx]`
//! while `m`/`K`/`d` acted on `ui.agent_idx`. The tree's SHAPE follows
//! the focus (pane children attach to the focused host only), so moving
//! onto a send-only host left the cursor on its row while the focus —
//! and therefore the verbs — stayed on the host the cursor had left:
//! the card said `drover` and `m` opened `local`'s model picker,
//! silently. The row is now the single source of truth, every verb
//! refuses honestly on a send-only host, and a focus move re-seats the
//! cursor (the historic "selection = row index" class, tree edition).

use super::key_close_tests::bare_ui;
use super::*;
use drover_core::models::Detected;
use drover_core::remote_agents_shared::PaneInfo;

fn host(id: &str, name: &str, accepts: bool) -> drover_core::AgentInfo {
    drover_core::AgentInfo {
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
        accepts_commands: accepts,
        connected_at: 0,
        connections: None,
        session_id: None,
        update_available: None,
    }
}

fn press(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
}

fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
    KeyEvent::new(code, mods)
}

/// kkk (drivable, opencode detected) + the send-only drover peer. The
/// ui.board gets the same roster: `focus_host` reads `ui.agents()`.
fn setup() -> (Ui, Board) {
    let mut b = Board {
        agents: vec![host("a1", "kkk", true), host("d1", "drover", false)],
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
    let mut ui = bare_ui();
    *ui.board.blocking_write() = b.clone();
    ui.view = View::Hosts;
    (ui, b)
}

fn bash_pane() -> PaneInfo {
    PaneInfo {
        target: "ra:bash.0".into(),
        pane_id: "%1".into(),
        session: "ra".into(),
        window: "bash".into(),
        command: "bash".into(),
        dead: false,
    }
}

/// Wave 853 moved the VIEW verbs (S/?/esc) before the empty-tree guard;
/// the ROW verbs stayed behind it and swallowed: on a drained roster
/// (the relay went away, every peer left) `⏎ open · m model · K key ·
/// d re-scan` are all silent — verbs the footer advertises. The 841
/// rule, tree edition: the verbs speak the situation's words. Movement
/// stays inert — an inert arrow is not a dead key (the 794 contract).
#[test]
fn the_tree_row_verbs_speak_on_an_empty_tree() {
    let mut ui = bare_ui();
    let b = Board::default();
    *ui.board.blocking_write() = b.clone();
    ui.view = View::Hosts;
    for (verb, code) in [
        ("⏎", KeyCode::Enter),
        ("m", KeyCode::Char('m')),
        ("K", KeyCode::Char('K')),
        ("d", KeyCode::Char('d')),
    ] {
        handle_key(&mut ui, &b, key(code, KeyModifiers::NONE)).unwrap();
        assert!(
            ui.toasts.iter().any(|t| t
                .text
                .contains("no hosts yet — the tree fills when peers join")),
            "{verb} on an empty tree speaks the situation's words: {:?}",
            ui.toasts
        );
        assert!(ui.modal.is_none(), "{verb} opens nothing on an empty tree");
    }
    // Movement stays inert: j speaks nothing (nothing to move through).
    let before = ui.toasts.len();
    handle_key(&mut ui, &b, key(KeyCode::Char('j'), KeyModifiers::NONE)).unwrap();
    assert_eq!(
        ui.toasts.len(),
        before,
        "movement on an empty tree stays silent"
    );
}

/// Wave 785: the ⏎ door on a pane row dives into the screen view with
/// the aim RECORDED (point_agent, the wave-746 invariant) — a raw
/// index write would be unrecorded, and the tick's roster re-aim
/// would snap the focus back under the dove-into pane's screen (the
/// alien-screen class, latent while pane rows only exist for the
/// focused host). The pin also holds the door's own contract: the
/// view lands on the pane, the pane is aimed, the aim agrees.
#[test]
fn the_pane_row_enter_door_records_the_aim_and_lands_on_the_pane() {
    let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
    let mut b = Board {
        agents: vec![host("a1", "kkk", true)],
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
    *ui.board.blocking_write() = b.clone();
    ui.record_sel(0);
    ui.panes = vec![bash_pane()];
    ui.expanded.insert("host:a1".into());
    ui.expanded.insert("cli:a1:shell".into());
    let rows = hosts_tree(&b, &ui);
    // The door's precondition, pinned: pane rows exist for the focused
    // host only — the raw write today could only ever be a no-op.
    assert!(
        rows.iter()
            .all(|r| r.kind != TreeKind::Pane || r.agent_idx == 0),
        "pane rows belong to the focused host"
    );
    let aim = rows
        .iter()
        .position(|r| r.kind == TreeKind::Pane)
        .expect("the pane row is in the tree");
    ui.tree_idx = aim;
    ui.tree_sel = Some(tree_key(&rows[aim], &b));
    ui.view = View::Hosts;

    handle_key(&mut ui, &b, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert_eq!(ui.view, View::Screen, "the door dives into the pane");
    assert_eq!(ui.agent_idx, 0, "the focus stays on the pane's host");
    assert_eq!(ui.sel_name, "kkk", "the aim is RECORDED (point_agent)");
    assert_eq!(
        ui.pane_sel.as_deref(),
        Some("ra:bash.0"),
        "the dove-into pane is aimed"
    );
    assert!(
        ui.screen.is_empty(),
        "the fresh screen lands from the worker"
    );
}

/// THE LIVE BUG: the card showed `drover` (the row under the cursor)
/// while the focus was still on `kkk` (the host the cursor had left).
/// `m`/`K`/`⏎`/`/` must refuse ON THE SEND-ONLY ROW — never reach for
/// another host's CLIs, providers or index.
#[test]
fn every_verb_on_a_send_only_row_refuses_on_that_host() {
    let (mut ui, b) = setup();
    // The divergent state, as found live: cursor on the send-only row,
    // focus left behind on kkk (which HAS an editable CLI).
    ui.agent_idx = 0;
    ui.tree_idx = 1;
    let rows = hosts_tree(&b, &ui);
    assert_eq!(rows[1].agent_idx, 1, "cursor sits on the drover row");

    handle_key(&mut ui, &b, press('m')).unwrap();
    assert!(
        ui.modal.is_none(),
        "m must not open a model picker for another host: {:?}",
        ui.modal
    );
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("drover") && t.text.contains("send-only")),
        "m names the send-only host: {:?}",
        ui.toasts
    );

    handle_key(&mut ui, &b, press('K')).unwrap();
    assert!(
        ui.modal.is_none(),
        "K must not open a key form for another host: {:?}",
        ui.modal
    );
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("drover") && t.text.contains("send-only")),
        "K names the send-only host: {:?}",
        ui.toasts
    );

    ui.toasts.clear();
    handle_key(&mut ui, &b, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(
        ui.modal.is_none(),
        "⏎ must not open the dialogs picker: {:?}",
        ui.modal
    );
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("send-only")),
        "⏎ refuses honestly: {:?}",
        ui.toasts
    );
    assert!(
        !ui.toasts.iter().any(|t| t.text.contains("indexing")),
        "a send-only peer never indexes — no forever-loader: {:?}",
        ui.toasts
    );

    handle_key(&mut ui, &b, press('/')).unwrap();
    assert!(
        !matches!(ui.modal, Some(Modal::SearchForm { .. })),
        "/ must not open the history search: {:?}",
        ui.modal
    );
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("send-only")),
        "/ refuses honestly: {:?}",
        ui.toasts
    );
}

/// Wave 858 (reading find, the 855 board lesson, tree edition): `m`
/// and its `K` twin DISAGREED on the same pane row. `K` edits the CLI
/// the pane runs under; `m` fell through to the host's FIRST editable
/// CLI — on a host with two editable CLIs, `m` on a claude pane row
/// opened opencode's picker while pointing at claude. The row leads
/// for both twins now: a row that carries a CLI edits THAT CLI; rows
/// without one (the host row) keep the first-editable fallback.
#[test]
fn m_on_a_pane_row_edits_the_panes_own_cli_like_its_k_twin() {
    let (mut ui, mut b) = setup();
    // Two EDITABLE CLIs on one host — the shape that exposed the
    // fall-through (with one CLI the fallback and the row agreed).
    b.detected.insert(
        "a1".into(),
        vec![
            Detected {
                kind: AgentKind::Opencode,
                home: "/home/kkk".into(),
                config_root: String::new(),
                data_root: String::new(),
            },
            Detected {
                kind: AgentKind::Claude,
                home: "/home/kkk".into(),
                config_root: String::new(),
                data_root: String::new(),
            },
        ],
    );
    *ui.board.blocking_write() = b.clone();
    let mut oc = bash_pane();
    oc.target = "ra:oc.0".into();
    oc.window = "oc".into();
    oc.command = "opencode".into();
    let mut cl = bash_pane();
    cl.target = "ra:cl.0".into();
    cl.window = "cl".into();
    cl.command = "claude".into();
    ui.panes = vec![oc, cl];
    ui.expanded.insert("host:a1".into());
    ui.expanded.insert("cli:a1:opencode".into());
    ui.expanded.insert("cli:a1:claude".into());
    let rows = hosts_tree(&b, &ui);
    let claude_row = rows
        .iter()
        .position(|r| r.kind == TreeKind::Pane && r.cli == Some(AgentKind::Claude))
        .expect("the claude pane row is in the tree");

    // `m` on the claude pane row: the ROW's CLI, not the first editable.
    ui.tree_idx = claude_row;
    ui.tree_sel = Some(tree_key(&rows[claude_row], &b));
    handle_key(&mut ui, &b, press('m')).unwrap();
    match ui.modal.take() {
        Some(Modal::ModelPicker(st)) => {
            assert_eq!(
                st.kind,
                AgentKind::Claude,
                "m edits the CLI the pane runs under"
            );
            assert_eq!(st.agent, "a1", "the picker speaks the row's host (by id)");
        }
        other => panic!("m on a claude pane row opens claude's picker, got {other:?}"),
    }

    // The twin agrees on the same row: `K` edits claude's key slot
    // (a non-opencode kind answers providers locally — no wire wait).
    handle_key(&mut ui, &b, press('K')).unwrap();
    match ui.modal.take() {
        Some(Modal::KeyForm { agent, kind, .. }) => {
            assert_eq!(kind, AgentKind::Claude, "K leads with the row's CLI");
            assert_eq!(agent, "kkk");
        }
        other => panic!("K on a claude pane row opens claude's key form, got {other:?}"),
    }

    // The opencode pane row leads the same way — the row decides, not
    // the detection order.
    let oc_row = rows
        .iter()
        .position(|r| r.kind == TreeKind::Pane && r.cli == Some(AgentKind::Opencode))
        .expect("the opencode pane row is in the tree");
    ui.tree_idx = oc_row;
    ui.tree_sel = Some(tree_key(&rows[oc_row], &b));
    handle_key(&mut ui, &b, press('m')).unwrap();
    match ui.modal.take() {
        Some(Modal::ModelPicker(st)) => {
            assert_eq!(
                st.kind,
                AgentKind::Opencode,
                "the opencode row stays itself"
            );
        }
        other => panic!("m on an opencode pane row opens opencode's picker, got {other:?}"),
    }

    // The host row has no CLI of its own — the first-editable fallback
    // stays (the wave-848 live contract, opencode first in the roster).
    ui.tree_idx = 0;
    ui.tree_sel = Some(tree_key(&rows[0], &b));
    handle_key(&mut ui, &b, press('m')).unwrap();
    match ui.modal.take() {
        Some(Modal::ModelPicker(st)) => {
            assert_eq!(
                st.kind,
                AgentKind::Opencode,
                "a CLI-less row keeps the first-editable fallback"
            );
        }
        other => panic!("m on the host row falls back to the first editable, got {other:?}"),
    }
}

/// Wave 859: the shell subtree refuses HONESTLY, on every row of it.
/// The 851 design note said "m/K would refuse there" — but only the
/// shell CLI row did (851 live): `m` on a shell PANE row and `K` on
/// any shell row silently fell back to the first editable CLI,
/// opening another CLI's editor while pointing at bash (the
/// aim-off-the-row lie, the 649/855 class). The row leads, or it
/// refuses — a bash row has no model and no key slot. Host rows keep
/// the first-editable fallback (THE HOST is the aim there, wave 848).
#[test]
fn m_and_k_refuse_on_every_shell_row_instead_of_aiming_off_the_row() {
    let (mut ui, b) = setup();
    *ui.board.blocking_write() = b.clone();
    ui.panes = vec![bash_pane()];
    ui.expanded.insert("host:a1".into());
    ui.expanded.insert("cli:a1:shell".into());
    let rows = hosts_tree(&b, &ui);
    let shell_cli = rows
        .iter()
        .position(|r| r.kind == TreeKind::Cli && r.label == "shell")
        .expect("the shell CLI row is in the tree");
    let shell_pane = rows
        .iter()
        .position(|r| r.kind == TreeKind::Pane && r.cli.is_none())
        .expect("the bash pane row is in the tree");

    // m on the shell CLI row: the 851 live contract, now pinned.
    ui.tree_idx = shell_cli;
    ui.tree_sel = Some(tree_key(&rows[shell_cli], &b));
    handle_key(&mut ui, &b, press('m')).unwrap();
    assert!(
        ui.modal.is_none(),
        "m must not open a picker from a shell row: {:?}",
        ui.modal
    );
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("no model")),
        "m refuses in words on the shell CLI row: {:?}",
        ui.toasts
    );

    // m on a shell PANE row: the same words, the same refusal (was:
    // opencode's picker opened from bash).
    ui.toasts.clear();
    ui.tree_idx = shell_pane;
    ui.tree_sel = Some(tree_key(&rows[shell_pane], &b));
    handle_key(&mut ui, &b, press('m')).unwrap();
    assert!(
        ui.modal.is_none(),
        "m must not open a picker from a bash pane row: {:?}",
        ui.modal
    );
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("no model")),
        "m refuses in words on the bash pane row: {:?}",
        ui.toasts
    );

    // K on the shell CLI row: no key slot there either (was: the
    // first editable CLI's key form opened from bash).
    ui.toasts.clear();
    ui.tree_idx = shell_cli;
    ui.tree_sel = Some(tree_key(&rows[shell_cli], &b));
    handle_key(&mut ui, &b, press('K')).unwrap();
    assert!(
        ui.modal.is_none(),
        "K must not open a key form from a shell row: {:?}",
        ui.modal
    );
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("no key")),
        "K refuses in words on the shell CLI row: {:?}",
        ui.toasts
    );

    // K on the shell pane row: the same words (was: the key form).
    ui.toasts.clear();
    ui.tree_idx = shell_pane;
    ui.tree_sel = Some(tree_key(&rows[shell_pane], &b));
    handle_key(&mut ui, &b, press('K')).unwrap();
    assert!(
        ui.modal.is_none(),
        "K must not open a key form from a bash pane row: {:?}",
        ui.modal
    );
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("no key")),
        "K refuses in words on the bash pane row: {:?}",
        ui.toasts
    );

    // The host row still falls back to the first editable — THE HOST
    // is the aim there (the 848 live contract, unchanged).
    ui.tree_idx = 0;
    ui.tree_sel = Some(tree_key(&rows[0], &b));
    handle_key(&mut ui, &b, press('m')).unwrap();
    match ui.modal.take() {
        Some(Modal::ModelPicker(st)) => {
            assert_eq!(
                st.kind,
                AgentKind::Opencode,
                "the host row keeps the first-editable fallback"
            );
        }
        other => panic!("m on the host row still falls back, got {other:?}"),
    }
}

/// The root: a focus move RESHAPES the tree (pane children attach to the
/// focused host only), so after stepping onto a send-only host the row
/// under tree_idx is a different host. The cursor re-seats on the host
/// it now rests on — card, cursor and verbs agree again.
#[test]
fn stepping_onto_a_send_only_host_reseats_the_cursor_on_it() {
    let (mut ui, b) = setup();
    // Focused on kkk WITH a bash pane: its subtree carries opencode AND
    // a shell row — the shape that mutates when the focus moves.
    ui.agent_idx = 0;
    ui.panes = vec![bash_pane()];
    ui.expanded.insert("host:a1".into());
    ui.tree_idx = 0;

    handle_key(&mut ui, &b, press('j')).unwrap();
    assert_eq!(ui.tree_idx, 1, "j reaches the opencode CLI row");
    assert_eq!(ui.agent_idx, 0, "still on kkk — no focus change");

    handle_key(&mut ui, &b, press('j')).unwrap();
    assert_eq!(ui.tree_idx, 2, "j reaches the shell row");
    assert_eq!(ui.agent_idx, 0, "still on kkk");

    // Onto the send-only host: the focus moves, kkk's shell row
    // disappears (its panes followed the focus), and the cursor must
    // land on the row the card now shows.
    handle_key(&mut ui, &b, press('j')).unwrap();
    assert_eq!(ui.agent_idx, 1, "the focus is on drover now");
    let rows = hosts_tree(&b, &ui);
    assert_eq!(
        ui.tree_idx,
        rows.iter()
            .position(|r| r.agent_idx == ui.agent_idx)
            .expect("the cursor rests on the focused host"),
        "cursor, focus and card agree on drover"
    );
    assert!(
        rows.get(ui.tree_idx).is_some(),
        "tree_idx is a real row (no out-of-bounds cursor)"
    );

    // And the verb on that row refuses on DROVER, not on kkk.
    handle_key(&mut ui, &b, press('m')).unwrap();
    assert!(ui.modal.is_none(), "no picker rides in: {:?}", ui.modal);
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("drover") && t.text.contains("send-only")),
        "m refuses on the host the card shows: {:?}",
        ui.toasts
    );
}

/// Guard for the refactor: a CLI row keeps acting on ITS OWN host even
/// when the focus sits elsewhere — the row you point at is the thing
/// you mean (the pre-existing contract, now with a pin).
#[test]
fn m_on_a_cli_row_edits_that_rows_host_even_with_a_stale_focus() {
    let (mut ui, b) = setup();
    ui.expanded.insert("host:a1".into());
    // The stale focus on the send-only peer; the cursor on kkk's CLI.
    ui.agent_idx = 1;
    ui.tree_idx = 1;
    handle_key(&mut ui, &b, press('m')).unwrap();
    match ui.modal {
        Some(Modal::ModelPicker(p)) => {
            assert_eq!(p.agent, "a1", "the CLI row's host, not the focus");
        }
        other => panic!("m on a CLI row opens that CLI's picker: {other:?}"),
    }
}

/// Wave-7 honesty reaches the FRAME: the card's title must not
/// advertise the verbs a send-only host refuses — the frame tells the
/// truth before any key is pressed.
#[test]
fn the_send_only_card_title_advertises_no_verbs() {
    let (mut ui, b) = setup();
    ui.agent_idx = 1;
    ui.tree_idx = 1; // the drover row — the card the operator sees
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 44)).unwrap();
    let area = ratatui::layout::Rect::new(0, 0, 150, 44);
    term.draw(|f| crate::hosts::render_hosts(f, &b, &mut ui, area))
        .unwrap();
    let buf = term.backend().buffer();
    let s: String = (0..44)
        .map(|y| (0..150).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        s.contains("send-only: it runs nothing"),
        "the title says what the host is: {s}"
    );
    assert!(
        !s.contains("m model"),
        "no verb ad on a card whose verbs all refuse: {s}"
    );

    // The drivable host keeps its verb list.
    ui.agent_idx = 0;
    ui.tree_idx = 0;
    term.draw(|f| crate::hosts::render_hosts(f, &b, &mut ui, area))
        .unwrap();
    let buf = term.backend().buffer();
    let s: String = (0..44)
        .map(|y| (0..150).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        s.contains("m model"),
        "a drivable host advertises its verbs: {s}"
    );
}
