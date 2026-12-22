//! The pane cursor follows ITS pane through a strip refresh (the
//! wave-746 roster lesson, pane edition): a pane dying above the
//! aimed one, or a new pane starting above it, used to slide the bare
//! index onto a NEIGHBOR — the screen (and the typing) followed
//! without a keypress (the alien-screen class). The strip's merge
//! re-aims by the recorded target; a pane gone from the host unpins.

use super::*;
use crate::ui::direct_mode_tests::ui_with_engine;

fn pane(target: &str, window: &str) -> drover_core::remote_agents_shared::PaneInfo {
    drover_core::remote_agents_shared::PaneInfo {
        target: target.into(),
        pane_id: format!("%{}", window),
        session: "ra".into(),
        window: window.into(),
        command: "bash".into(),
        dead: false,
    }
}

fn ui_with_panes() -> Ui {
    let (mut ui, _cap) = ui_with_engine();
    ui.panes = vec![
        pane("ra:shell.0", "0"),
        pane("ra:shell.1", "1"),
        pane("ra:shell.2", "2"),
    ];
    ui
}

/// THE pin: aim at the middle pane; the first pane dies outside; the
/// fresh list merges — the cursor must still name ra:shell.1. The
/// bare clamp left it on ra:shell.2: the screen (and the typing)
/// followed onto a pane nobody aimed at.
#[test]
fn the_pane_cursor_follows_its_pane_when_one_above_dies() {
    let mut ui = ui_with_panes();
    ui.select_pane(1);
    assert_eq!(ui.pane_sel.as_deref(), Some("ra:shell.1"));
    let fresh = vec![pane("ra:shell.1", "1"), pane("ra:shell.2", "2")];
    ui.apply_pane_list(fresh);
    assert_eq!(
        ui.panes.get(ui.pane_idx).map(|p| p.target.as_str()),
        Some("ra:shell.1"),
        "the cursor stayed with the aimed pane"
    );
}

/// A pane STARTING above the selection slides the rows down — the
/// cursor stays with the aimed pane, never rides the newcomer.
#[test]
fn the_pane_cursor_stays_put_when_a_pane_starts_above() {
    let mut ui = ui_with_panes();
    ui.select_pane(1);
    let fresh = vec![
        pane("ra:new.9", "9"),
        pane("ra:shell.0", "0"),
        pane("ra:shell.1", "1"),
        pane("ra:shell.2", "2"),
    ];
    ui.apply_pane_list(fresh);
    assert_eq!(
        ui.panes.get(ui.pane_idx).map(|p| p.target.as_str()),
        Some("ra:shell.1"),
        "the newcomer above did not steal the cursor"
    );
    assert_eq!(ui.pane_idx, 2, "the cursor moved WITH the aimed pane");
}

/// The aimed pane gone from the host: the pin clears, the cursor
/// clamps into what remains; the merge stays idempotent after that.
#[test]
fn an_aimed_pane_gone_unpins_and_clamps() {
    let mut ui = ui_with_panes();
    ui.select_pane(1);
    let fresh = vec![pane("ra:shell.0", "0"), pane("ra:shell.2", "2")];
    ui.apply_pane_list(fresh);
    assert!(ui.pane_sel.is_none(), "the gone pane unpins");
    assert_eq!(ui.pane_idx, 1, "clamped into what remains");
    ui.apply_pane_list(vec![pane("ra:shell.0", "0"), pane("ra:shell.2", "2")]);
    assert_eq!(
        ui.panes.get(ui.pane_idx).map(|p| p.target.as_str()),
        Some("ra:shell.2"),
        "post-unpin merges keep the range honest"
    );
}

/// A pending start wins and records the pin when it resolves (the
/// operator asked for THAT pane); while unresolved the selection is
/// left alone.
#[test]
fn a_pending_start_resolves_and_records_the_pin() {
    let mut ui = ui_with_panes();
    // The verdict consumes the ask on the pane's OWN host's list: the
    // fixture's aimed host is local, the ask lives there too.
    ui.strip_host = Some("id-local".into()); // the strip speaks ids (wave 912)
    ui.pending_pane = Some(PendingStart {
        agent: "id-local".into(), // the ask canonizes to the host's id (wave 912)
        name: "3".into(),
        was_listed: false,
        polls: 0,
    });
    ui.apply_pane_list(vec![
        pane("ra:shell.0", "0"),
        pane("ra:shell.1", "1"),
        pane("ra:shell.2", "2"),
        pane("ra:shell.3", "3"),
    ]);
    assert_eq!(
        ui.panes.get(ui.pane_idx).map(|p| p.target.as_str()),
        Some("ra:shell.3"),
        "the started pane took the cursor"
    );
    assert_eq!(ui.pane_sel.as_deref(), Some("ra:shell.3"), "pin recorded");
}

/// An agent switch drops the pin with the strip: the same target
/// name on another host must not resurrect the old selection.
#[test]
fn an_agent_switch_drops_the_pin() {
    let (mut ui, _cap) = ui_with_engine();
    {
        let mut b = ui.board.blocking_write();
        b.agents = vec![
            crate::ui::direct_mode_tests::agent("kkk"),
            crate::ui::direct_mode_tests::agent("local"),
        ];
    }
    ui.panes = vec![pane("ra:shell.0", "0")];
    ui.select_pane(0);
    assert!(ui.pane_sel.is_some());
    ui.select_agent(1);
    assert!(ui.pane_sel.is_none(), "the pin died with the host's list");
}

/// An agent round-trip hands the aim BACK: the operator leaves kkk
/// aiming ra:shell.0, wanders to local, comes home — the fresh strip
/// lands on ra:shell.0, not on index 0 (a phantom pane or a neighbor
/// nobody called — the typing follows the landing). The 784/1324 law
/// family, pane edition across switches.
#[test]
fn an_agent_round_trip_restores_the_pane_the_operator_aimed() {
    let (mut ui, _cap) = ui_with_engine();
    {
        let mut b = ui.board.blocking_write();
        b.agents = vec![
            crate::ui::direct_mode_tests::agent("kkk"),
            crate::ui::direct_mode_tests::agent("local"),
        ];
    }
    ui.select_agent(0);
    ui.panes = vec![pane("ra:bash.0", "0"), pane("ra:shell.0", "1")];
    ui.select_pane(1);
    assert_eq!(ui.pane_sel.as_deref(), Some("ra:shell.0"));
    assert_eq!(
        ui.last_pane_sel.get("id-kkk").map(String::as_str),
        Some("ra:shell.0"),
        "the aim is remembered under its host"
    );
    ui.select_agent(1);
    assert!(ui.pane_sel.is_none(), "the pin died with the host's list");
    ui.select_agent(0);
    assert!(ui.pane_sel.is_none(), "the return starts unpinned");
    ui.apply_pane_list(vec![pane("ra:bash.0", "0"), pane("ra:shell.0", "1")]);
    assert_eq!(
        ui.panes.get(ui.pane_idx).map(|p| p.target.as_str()),
        Some("ra:shell.0"),
        "the landing restored the left aim, not index 0"
    );
    assert_eq!(ui.pane_sel.as_deref(), Some("ra:shell.0"));
    assert!(
        !ui.last_pane_sel.contains_key("id-kkk"),
        "the pin took over from the memory"
    );
}

/// The remembered pane died while away: the landing speaks the truth
/// of the LIST — the entry drops, the cursor clamps at the head, no
/// ghost resurrects.
#[test]
fn a_pane_dying_while_away_lands_honestly_at_the_head() {
    let (mut ui, _cap) = ui_with_engine();
    {
        let mut b = ui.board.blocking_write();
        b.agents = vec![
            crate::ui::direct_mode_tests::agent("kkk"),
            crate::ui::direct_mode_tests::agent("local"),
        ];
    }
    ui.select_agent(0);
    ui.panes = vec![pane("ra:bash.0", "0"), pane("ra:shell.0", "1")];
    ui.select_pane(1);
    ui.select_agent(1);
    ui.select_agent(0);
    ui.apply_pane_list(vec![pane("ra:bash.0", "0")]);
    assert_eq!(
        ui.panes.get(ui.pane_idx).map(|p| p.target.as_str()),
        Some("ra:bash.0"),
        "the dead aim clamps to the head"
    );
    assert!(ui.pane_sel.is_none(), "no pin without the pane");
    assert!(
        !ui.last_pane_sel.contains_key("id-kkk"),
        "the dead memory dropped"
    );
}

/// The memory never crosses hosts: kkk's remembered pane must not aim
/// local's strip — a same-named target on another host is a DIFFERENT
/// pane (the 746 hygiene at the memory's door).
#[test]
fn the_pane_memory_never_crosses_hosts() {
    let (mut ui, _cap) = ui_with_engine();
    {
        let mut b = ui.board.blocking_write();
        b.agents = vec![
            crate::ui::direct_mode_tests::agent("kkk"),
            crate::ui::direct_mode_tests::agent("local"),
        ];
    }
    ui.select_agent(0);
    ui.panes = vec![pane("ra:bash.0", "0"), pane("ra:shell.0", "1")];
    ui.select_pane(1);
    ui.select_agent(1);
    // local's own pane coincidentally carries the same target string.
    ui.apply_pane_list(vec![pane("ra:shell.0", "0")]);
    assert_eq!(
        ui.pane_sel.as_deref(),
        None,
        "local lands unpinned — kkk's memory is not consulted here"
    );
    assert_eq!(ui.pane_idx, 0);
    assert!(
        ui.last_pane_sel.contains_key("id-kkk"),
        "kkk's memory survives the local visit"
    );
}
