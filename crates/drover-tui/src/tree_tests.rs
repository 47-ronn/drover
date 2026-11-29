//! The hosts tree (the compozy session-list lesson): a host's CLIs nest under
//! it, a CLI's live panes under that, all collapsed until asked. Pure builder
//! → no console, no wire.

#![cfg(test)]

use crate::ui::{build_tree, TreeKind};
use drover_core::remote_agents_shared::{PaneInfo, SessionMeta};
use drover_core::{AgentInfo, Board, HostSessions};
use std::collections::{HashMap, HashSet};

fn agent(id: &str, name: &str) -> AgentInfo {
    AgentInfo {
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

fn pane(window: &str, command: &str) -> PaneInfo {
    PaneInfo {
        target: format!("ra:{window}.0"),
        pane_id: format!("%{window}"),
        session: "ra".into(),
        window: window.into(),
        command: command.into(),
        dead: false,
    }
}

fn board_fixture() -> Board {
    let mut b = Board {
        agents: vec![agent("a1", "kkk"), agent("a2", "local")],
        ..Default::default()
    };
    b.detected.insert(
        "a1".into(),
        vec![drover_core::models::Detected {
            kind: drover_core::AgentKind::Opencode,
            home: "/home/kkk".into(),
        }],
    );
    b.detected.insert("a2".into(), Vec::new());
    b.sessions.insert(
        "a1".into(),
        HostSessions {
            list: vec![SessionMeta {
                provider: "opencode".into(),
                id: "ses_1".into(),
                title: "t".into(),
                updated: 0,
                cwd: None,
                resumable: true,
            }],
            active: Vec::new(),
        },
    );
    b
}

#[test]
fn collapsed_by_default_only_hosts() {
    let b = board_fixture();
    let rows = build_tree(&b, 0, &[], &HashSet::new());
    assert_eq!(rows.len(), 2, "two hosts, nothing expanded");
    assert!(rows.iter().all(|r| r.kind == TreeKind::Host));
    // A host with CLIs wears a closed caret; one without, none.
    assert_eq!(rows[0].caret.trim(), "▸");
    // No CLIs → no caret at all (two spaces keep the label column aligned).
    assert_eq!(rows[1].caret, "  ");
}

#[test]
fn expanding_a_host_drops_its_clis_with_tree_rails() {
    let b = board_fixture();
    let mut open = HashSet::new();
    open.insert("host:a1".to_string());
    let rows = build_tree(&b, 0, &[], &open);
    let clis: Vec<_> = rows.iter().filter(|r| r.kind == TreeKind::Cli).collect();
    assert_eq!(clis.len(), 1);
    assert_eq!(clis[0].label, "opencode");
    // Last child of its parent → a closing elbow, not a tee.
    assert!(
        clis[0].prefix.starts_with("  └─"),
        "got {:?}",
        clis[0].prefix
    );
    // The relative path counts dialogs — what the CLI row is worth opening for.
    assert!(
        clis[0].detail.contains("1 dialogs"),
        "got {:?}",
        clis[0].detail
    );
}

#[test]
fn panes_nest_under_the_cli_that_runs_them() {
    let b = board_fixture();
    let panes = vec![pane("opencode", "opencode"), pane("bash", "bash")];
    let mut open = HashSet::new();
    open.insert("host:a1".to_string());
    open.insert("cli:a1:opencode".to_string());
    open.insert("cli:a1:shell".to_string());
    let rows = build_tree(&b, 0, &panes, &open);
    let labels: Vec<(&str, &str)> = rows
        .iter()
        .map(|r| (r.prefix.as_str(), r.label.as_str()))
        .collect();
    // opencode CLI, its pane, the shell bucket (bash panes), its pane.
    assert!(rows.iter().any(|r| r.label == "opencode:opencode"));
    assert!(
        rows.iter().any(|r| r.label == "bash:bash"),
        "shell bucket holds bash panes: {rows:#?}"
    );
    let opencode_cli = rows
        .iter()
        .position(|r| r.kind == TreeKind::Cli && r.label == "opencode")
        .expect("opencode cli row");
    let pane_row = &rows[opencode_cli + 1];
    assert_eq!(pane_row.kind, TreeKind::Pane);
    assert_eq!(pane_row.pane_idx, Some(0));
    // The pane rail is one level deeper than its CLI's rail.
    assert!(pane_row.prefix.starts_with("     └─") || pane_row.prefix.starts_with("  │  "));
    assert_eq!(labels.len(), rows.len());
}

#[test]
fn panes_of_another_host_never_leak_into_this_one() {
    // The console only holds panes for the SELECTED host; the tree must not
    // show them under a different host.
    let b = board_fixture();
    let panes = vec![pane("opencode", "opencode")];
    let mut open = HashSet::new();
    open.insert("host:a1".to_string());
    open.insert("host:a2".to_string());
    open.insert("cli:a1:opencode".to_string());
    let rows = build_tree(&b, 1, &panes, &open);
    assert!(
        !rows.iter().any(|r| r.kind == TreeKind::Pane),
        "a2 has no fetched panes: {rows:#?}"
    );
    // And the host that owns them does show them.
    let rows_own = build_tree(&b, 0, &panes, &open);
    assert_eq!(
        rows_own.iter().filter(|r| r.kind == TreeKind::Pane).count(),
        1
    );
}

#[test]
fn detail_counts_group_headers_are_not_rows() {
    // Guards the click mapping: every row is exactly one line.
    let b = board_fixture();
    let mut open = HashSet::new();
    open.insert("host:a1".to_string());
    open.insert("cli:a1:opencode".to_string());
    let rows = build_tree(&b, 0, &[pane("opencode", "opencode")], &open);
    assert!(rows.iter().all(|r| !r.label.is_empty()));
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for r in &rows {
        *seen.entry(r.caret).or_default() += 1;
    }
    assert!(seen.contains_key("▾ "), "open branches keep their caret");
}

fn opencode_panes(n: usize) -> Vec<PaneInfo> {
    (0..n)
        .map(|i| pane(&format!("op{i}"), "opencode"))
        .collect()
}

fn open_opencode_cli() -> HashSet<String> {
    let mut open = HashSet::new();
    open.insert("host:a1".to_string());
    open.insert("cli:a1:opencode".to_string());
    open
}

#[test]
fn over_cap_panes_collapse_behind_a_show_all_row() {
    // P2 #8: a CLI with more than TREE_PANE_CAP panes shows the cap, then a
    // synthetic "… N more · ⏎ show all" row — the tree stays usable at 30 panes.
    let b = board_fixture();
    let rows = build_tree(&b, 0, &opencode_panes(12), &open_opencode_cli());
    let shown = rows.iter().filter(|r| r.kind == TreeKind::Pane).count();
    assert_eq!(shown, 8, "only the cap is shown: {rows:#?}");
    let more = rows
        .iter()
        .find(|r| r.kind == TreeKind::More)
        .expect("over-cap shows a More row");
    assert_eq!(more.label, "… 4 more");
    assert!(more.detail.contains("show all"), "got {:?}", more.detail);
    // The More row is railed like the last child of the branch.
    assert!(more.prefix.contains("└─"), "got {:?}", more.prefix);
}

#[test]
fn show_all_key_reveals_every_pane_and_drops_the_more_row() {
    // P2 #8: adding "more:<cli>" to the expanded set is what ⏎/click on the
    // More row does — it must show all panes and remove the synthetic row.
    let b = board_fixture();
    let mut open = open_opencode_cli();
    open.insert("more:a1:opencode".to_string());
    let rows = build_tree(&b, 0, &opencode_panes(12), &open);
    assert_eq!(
        rows.iter().filter(|r| r.kind == TreeKind::Pane).count(),
        12,
        "show-all reveals every pane: {rows:#?}"
    );
    assert!(
        !rows.iter().any(|r| r.kind == TreeKind::More),
        "no More row once everything is shown"
    );
}

#[test]
fn at_the_cap_no_show_all_row_appears() {
    // P2 #8: the cap is not a tax on exactly-cap-sized CLIs.
    let b = board_fixture();
    let rows = build_tree(&b, 0, &opencode_panes(8), &open_opencode_cli());
    assert_eq!(rows.iter().filter(|r| r.kind == TreeKind::Pane).count(), 8);
    assert!(!rows.iter().any(|r| r.kind == TreeKind::More));
}
