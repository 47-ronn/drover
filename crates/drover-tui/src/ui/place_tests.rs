//! The place's restore pins on the live machinery (wave 1153): the
//! boot's apply sets the aim and the memory, the roster's first tick
//! seats the restored agent by ID, the empty pre-publish roster holds
//! the restored place (and a NAMED selection on an empty roster still
//! resets — the 745 contract), the pane pin lands when the strip
//! arrives, and the capture reads the standing fields the keeper
//! writes.

#![cfg(test)]

use super::*;
use crate::place::Place;
use crate::ui::key_close_tests::bare_ui;

fn agent(id: &str, name: &str) -> drover_core::AgentInfo {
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
        accepts_commands: true,
        connected_at: 0,
        connections: None,
        session_id: None,
        update_available: None,
    }
}

fn join(ui: &mut Ui, agents: Vec<drover_core::AgentInfo>) {
    let board = ui.board.blocking_read().clone();
    *ui.board.blocking_write() = drover_core::Board {
        agents,
        ..board.clone()
    };
}

fn place(view: &str, id: &str, name: &str, pane: Option<&str>) -> Place {
    Place {
        view: view.into(),
        agent_id: id.into(),
        agent_name: name.into(),
        pane: pane.map(|p| p.into()),
        wf_id: String::new(),
        draft: String::new(),
        lines: Vec::new(),
    }
}

#[test]
fn the_apply_sets_the_aim_and_the_boot_keeps_today_for_a_bare_place() {
    let mut ui = bare_ui();
    ui.apply_restored(&place("hosts", "id-kkk", "kkk", Some("ra:0.1")));
    assert!(matches!(ui.view, View::Hosts), "the view lands");
    assert_eq!(ui.sel_id, "id-kkk");
    assert_eq!(ui.sel_name, "kkk");
    assert_eq!(ui.pane_sel.as_deref(), Some("ra:0.1"), "the pane pin lands");
    // The bare half: an empty agent id means the aim stays the boot's.
    let mut ui = bare_ui();
    ui.view = View::Screen; // the boot default
    ui.record_sel(0);
    ui.apply_restored(&place("", "", "", None));
    assert!(ui.sel_id.is_empty(), "a bare place does not invent an aim");
    assert!(matches!(ui.view, View::Screen), "the boot view stays");
}

#[test]
fn the_memory_half_rides_even_a_bare_place() {
    let mut ui = bare_ui();
    ui.apply_restored_memory(&Place {
        view: String::new(),
        agent_id: String::new(),
        agent_name: String::new(),
        pane: None,
        wf_id: String::new(),
        draft: "fix th".into(),
        lines: vec!["echo one".into()],
    });
    assert_eq!(ui.input.as_str(), "fix th", "the unsent draft survives");
    assert_eq!(ui.hist.lines(), vec!["echo one"], "the ring survives");
    assert_eq!(ui.sel_id, "", "and still no aim was invented");
}

#[test]
fn an_unknown_view_word_keeps_the_boot_default() {
    let mut ui = bare_ui();
    ui.view = View::Screen; // the boot default
    ui.apply_restored(&place("dashboard", "id-kkk", "kkk", None));
    assert!(matches!(ui.view, View::Screen), "never guess a view");
}

#[test]
fn the_first_roster_seats_the_restored_agent_by_id() {
    let mut ui = bare_ui();
    ui.apply_restored(&place("screen", "id-kkk", "kkk", None));
    // Pre-publish: the empty roster holds the place.
    let empty = ui.board.blocking_read().clone();
    ui.retarget_agent(&empty);
    assert_eq!(
        ui.sel_id, "id-kkk",
        "the boot does not clear a restored aim"
    );
    // The roster arrives — kkk sits at index 1 (managed first, then us).
    join(
        &mut ui,
        vec![agent("id-local", "local"), agent("id-kkk", "kkk")],
    );
    let board = ui.board.blocking_read().clone();
    ui.retarget_agent(&board);
    let at = ui
        .board
        .blocking_read()
        .agents
        .get(ui.agent_idx)
        .map(|a| a.id.clone())
        .unwrap_or_default();
    assert_eq!(at, "id-kkk", "the cursor lands on the restored agent");
    assert_eq!(ui.sel_id, "id-kkk");
}

#[test]
fn a_gone_agent_still_resets_and_speaks_when_the_roster_is_real() {
    let mut ui = bare_ui();
    ui.apply_restored(&place("screen", "id-vanished", "ghost", None));
    join(&mut ui, vec![agent("id-local", "local")]);
    let board = ui.board.blocking_read().clone();
    ui.retarget_agent(&board);
    assert!(
        ui.sel_id == "id-local" || ui.sel_id.is_empty() && ui.agent_idx == 0,
        "a real roster without the id falls back to today's boot"
    );
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("ghost left the roster")),
        "the gone words keep their name"
    );
}

#[test]
fn the_pane_pin_lands_when_the_strip_arrives() {
    let mut ui = bare_ui();
    ui.apply_restored(&place("screen", "id-kkk", "kkk", Some("ra:0.1")));
    ui.strip_host = Some("id-kkk".into());
    let panes = vec![
        drover_core::remote_agents_shared::PaneInfo {
            target: "ra:0.0".into(),
            pane_id: "%0".into(),
            session: "ra".into(),
            window: "0".into(),
            command: "bash".into(),
            dead: false,
        },
        drover_core::remote_agents_shared::PaneInfo {
            target: "ra:0.1".into(),
            pane_id: "%1".into(),
            session: "ra".into(),
            window: "1".into(),
            command: "bash".into(),
            dead: false,
        },
    ];
    ui.apply_pane_list(panes);
    assert_eq!(ui.pane_idx, 1, "the cursor lands on the pinned pane");
    assert_eq!(ui.pane_sel.as_deref(), Some("ra:0.1"));
}

#[test]
fn a_pane_gone_since_the_last_run_unpins_honestly() {
    let mut ui = bare_ui();
    ui.apply_restored(&place("screen", "id-kkk", "kkk", Some("ra:9.9")));
    ui.strip_host = Some("id-kkk".into());
    let panes = vec![drover_core::remote_agents_shared::PaneInfo {
        target: "ra:0.0".into(),
        pane_id: "%0".into(),
        session: "ra".into(),
        window: "0".into(),
        command: "bash".into(),
        dead: false,
    }];
    ui.apply_pane_list(panes);
    assert!(ui.pane_sel.is_none(), "the stale pin lets go");
    assert_eq!(ui.pane_idx, 0, "the cursor clamps in range");
}

#[test]
fn the_capture_reads_the_standing_fields() {
    let mut ui = bare_ui();
    ui.view = View::Workflows;
    ui.sel_id = "id-kkk".into();
    ui.sel_name = "kkk".into();
    ui.wf_sel_id = "wf-uuid".into();
    ui.input = crate::text_editor::TextEditor::new("fix the ", false);
    ui.hist.push("echo one");
    let p = ui.capture_place();
    assert_eq!(p.view, "workflows");
    assert_eq!(p.agent_id, "id-kkk");
    assert_eq!(p.agent_name, "kkk");
    assert_eq!(p.wf_id, "wf-uuid");
    assert_eq!(p.draft, "fix the ");
    assert_eq!(p.lines, vec!["echo one"]);
    assert_eq!(p.pane, None, "no panes held — no pane in the place");
}
