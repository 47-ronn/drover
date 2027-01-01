//! The hosts tree (the drover session-list lesson): a host's CLIs nest under
//! it, a CLI's live panes under that, all collapsed until asked. Pure builder
//! → no console, no wire.

#![cfg(test)]

use crate::ui::tree::{build_tree, TreeKind, TreeRow};
use drover_core::remote_agents_shared::{PaneInfo, SessionMeta};
use drover_core::{AgentInfo, Board, HostSessions};
use std::collections::{HashMap, HashSet};

/// The empty aggregate map: rows speak nothing when the console has seen
/// no pane (honest absence) — the fixture for every pre-1411 shape pin.
fn empty_agg() -> HashMap<String, Option<drover_core::agent_state::AgentState>> {
    HashMap::new()
}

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
            config_root: String::new(),
            data_root: String::new(),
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
    let rows = build_tree(&b, 0, &[], &empty_agg(), &HashSet::new());
    assert_eq!(rows.len(), 2, "two hosts, nothing expanded");
    assert!(rows.iter().all(|r| r.kind == TreeKind::Host));
    // A host with CLIs wears a closed caret; one without, none.
    assert_eq!(rows[0].caret.trim(), "▸");
    // No CLIs → no caret at all (two spaces keep the label column aligned).
    assert_eq!(rows[1].caret, "  ");
}

/// Wave 914: twin host rows are tellable apart ON the tree — the label
/// carries the id8 when the name is ambiguous in the roster; a unique name
/// stays clean. Neutralize build_tree's label back to the plain name and
/// the twin legs fail.
#[test]
fn twin_host_rows_speak_the_id8_and_unique_names_stay_clean() {
    let mut b = board_fixture();
    b.agents.push(agent("a3", "local")); // the second local → ambiguous
    let rows = build_tree(&b, 0, &[], &empty_agg(), &HashSet::new());
    let hosts: Vec<&str> = rows
        .iter()
        .filter(|r| r.kind == TreeKind::Host)
        .map(|r| r.label.as_str())
        .collect();
    assert!(
        hosts.contains(&"kkk"),
        "a unique name stays clean on the tree: {hosts:?}"
    );
    assert!(
        hosts.contains(&"local (a2)") && hosts.contains(&"local (a3)"),
        "twins carry their id8 on the tree rows: {hosts:?}"
    );
}

#[test]
fn expanding_a_host_drops_its_clis_with_tree_rails() {
    let b = board_fixture();
    let mut open = HashSet::new();
    open.insert("host:a1".to_string());
    let rows = build_tree(&b, 0, &[], &empty_agg(), &open);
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
        clis[0].detail.contains("1 dialog"),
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
    let rows = build_tree(&b, 0, &panes, &empty_agg(), &open);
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
    let rows = build_tree(&b, 1, &panes, &empty_agg(), &open);
    assert!(
        !rows.iter().any(|r| r.kind == TreeKind::Pane),
        "a2 has no fetched panes: {rows:#?}"
    );
    // And the host that owns them does show them.
    let rows_own = build_tree(&b, 0, &panes, &empty_agg(), &open);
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
    let rows = build_tree(&b, 0, &[pane("opencode", "opencode")], &empty_agg(), &open);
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
fn a_pane_running_no_known_cli_lands_in_the_other_bucket() {
    // Wave 1108 (live find): a pane whose CURRENT command is neither a
    // detected CLI nor a shell (`yes` streaming in a bash pane) matched no
    // node and was dropped from the tree SILENTLY — the strip kept it, the
    // map lost it. The tree is the map of what the host's agent hosts: the
    // rest get their own honest bucket, and the count never lies.
    let b = board_fixture();
    let mut open = open_opencode_cli();
    open.insert("cli:a1:shell".to_string());
    open.insert("cli:a1:other".to_string());
    let panes = vec![
        pane("bash", "bash"),    // the shell bucket
        pane("w08k", "yes"),     // a streaming program — was DROPPED
        pane("w08m", "vim"),     // another no-CLI command
        pane("op0", "opencode"), // the detected CLI's own pane
    ];
    let rows = build_tree(&b, 0, &panes, &empty_agg(), &open);
    let shell = rows
        .iter()
        .find(|r| r.kind == TreeKind::Cli && r.label == "shell")
        .expect("the shell bucket renders");
    assert_eq!(
        shell.detail, "1 pane",
        "the bucket counts its own: {rows:#?}"
    );
    let other = rows
        .iter()
        .find(|r| r.kind == TreeKind::Cli && r.label == "other")
        .expect("the no-CLI panes land in an honest bucket");
    assert_eq!(
        other.detail, "2 panes",
        "yes and vim are on the map: {rows:#?}"
    );
    // Both buckets' panes are real pane rows (jumpable), and the tree now
    // accounts for every pane the host hosts — none dropped.
    let pane_rows = rows.iter().filter(|r| r.kind == TreeKind::Pane).count();
    assert_eq!(pane_rows, 4, "every pane is on the map: {rows:#?}");
}

#[test]
fn over_cap_panes_collapse_behind_a_show_all_row() {
    // P2 #8: a CLI with more than TREE_PANE_CAP panes shows the cap, then a
    // synthetic "… N more · ⏎ show all" row — the tree stays usable at 30 panes.
    let b = board_fixture();
    let rows = build_tree(
        &b,
        0,
        &opencode_panes(12),
        &empty_agg(),
        &open_opencode_cli(),
    );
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
    let rows = build_tree(&b, 0, &opencode_panes(12), &empty_agg(), &open);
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
    let rows = build_tree(
        &b,
        0,
        &opencode_panes(8),
        &empty_agg(),
        &open_opencode_cli(),
    );
    assert_eq!(rows.iter().filter(|r| r.kind == TreeKind::Pane).count(), 8);
    assert!(!rows.iter().any(|r| r.kind == TreeKind::More));
}

// === wave 784: the tree cursor follows ITS row ===========================
// The rows rebuild on every publish and pane poll; a bare `tree_idx`
// pointed at a PLACE — a pane dying above the aimed row slid the cursor
// onto a neighbor and the card and the verbs spoke a row nobody aimed at.
// The re-aim finds the aimed row's key; a row that is gone keeps the
// cursor's clamped PLACE and re-keys it (the eye keeps its row).

use crate::ui::{retarget_tree_idx, tree_key};

fn two_pane_rows() -> (Vec<TreeRow>, Board) {
    let b = board_fixture();
    let panes = vec![pane("one", "opencode"), pane("two", "opencode")];
    let rows = build_tree(&b, 0, &panes, &empty_agg(), &open_opencode_cli());
    (rows, b)
}

#[test]
fn the_tree_cursor_follows_its_pane_row_when_one_above_dies() {
    let (rows, b) = two_pane_rows();
    let one = rows.iter().position(|r| r.label == "one:opencode").unwrap();
    let two = rows.iter().position(|r| r.label == "two:opencode").unwrap();
    assert!(one < two, "one sits above two: {one} < {two}");
    // The cursor is aimed at `two` (its key).
    let key = tree_key(&rows[two], &b);
    // `one` dies outside: the fresh rows lost it, `two` moved up.
    let fresh = build_tree(
        &b,
        0,
        &[pane("two", "opencode")],
        &empty_agg(),
        &open_opencode_cli(),
    );
    let (idx, sel) = retarget_tree_idx(&fresh, &b, two, Some(&key));
    assert_eq!(
        fresh[idx].label, "two:opencode",
        "the cursor followed the aimed pane row"
    );
    assert_eq!(sel.as_deref(), Some(key.as_str()));
}

#[test]
fn the_tree_cursor_follows_when_a_pane_starts_above() {
    let (rows, b) = two_pane_rows();
    let two = rows.iter().position(|r| r.label == "two:opencode").unwrap();
    let key = tree_key(&rows[two], &b);
    // A new pane lands ABOVE `two` (tmux order): rows slide down.
    let fresh = build_tree(
        &b,
        0,
        &[
            pane("zero", "opencode"),
            pane("one", "opencode"),
            pane("two", "opencode"),
        ],
        &empty_agg(),
        &open_opencode_cli(),
    );
    let (idx, sel) = retarget_tree_idx(&fresh, &b, two, Some(&key));
    assert_eq!(fresh[idx].label, "two:opencode", "the aim, not the place");
    assert_eq!(sel.as_deref(), Some(key.as_str()));
}

/// The 784 word, same-host form (amended 1397): the aimed pane is gone
/// entirely and the row that slides into its place belongs to the SAME
/// host (a sibling pane) — the cursor keeps its clamped PLACE (the eye
/// keeps its row among the siblings) and the place's row becomes the new
/// aim. The FOREIGN-host landing is its own pin below (the 1397 live
/// find): there the eye walks to its host.
#[test]
fn a_row_that_is_gone_keeps_the_clamped_place_and_rekeys() {
    let (rows, b) = two_pane_rows();
    let two = rows.iter().position(|r| r.label == "two:opencode").unwrap();
    let key = tree_key(&rows[two], &b);
    // The aimed pane is gone entirely; the neighbor host is OUT of the
    // roster too, so the clamped place lands on the sibling pane row.
    let mut bare = b.clone();
    bare.agents.pop();
    let fresh = build_tree(
        &bare,
        0,
        &[pane("one", "opencode")],
        &empty_agg(),
        &open_opencode_cli(),
    );
    let (idx, sel) = retarget_tree_idx(&fresh, &bare, two, Some(&key));
    assert_eq!(
        idx,
        two.min(fresh.len() - 1),
        "clamped, no jump to the ends"
    );
    assert_eq!(sel.as_deref(), Some(tree_key(&fresh[idx], &bare).as_str()));
}

/// The 1397 live find (the 784 law's blind spot): the aimed row's whole
/// SUBTREE collapsed (a transient empty pane list blinked the shell CLI
/// and its panes away) and the row that slid into the place belonged to a
/// NEIGHBOR host — the card, the cursor and the screen aim started
/// speaking a host the operator never walked to. The eye keeps its HOST:
/// the re-aim walks up to the aimed host's own row. A same-host place
/// (the 784 pin above) never fires this arm; a host that LEFT has no row
/// and still keeps the place (the next pin).
#[test]
fn a_subtree_collapse_keeps_the_eye_on_its_host_not_the_neighbor() {
    let (rows, b) = two_pane_rows();
    let two = rows.iter().position(|r| r.label == "two:opencode").unwrap();
    let key = tree_key(&rows[two], &b);
    // The aimed host's subtree is GONE (its pane list answered empty) and
    // a neighbor host's row slid into the place: `a1` keeps only its host
    // row, `a2` follows at the clamped index.
    let mut fresh_b = b.clone();
    fresh_b.agents.push(agent("a2", "neighbor"));
    let fresh = build_tree(&fresh_b, 0, &[], &empty_agg(), &HashSet::new());
    assert!(
        fresh
            .iter()
            .any(|r| r.agent_idx == 1 && r.kind == TreeKind::Host),
        "the neighbor's host row is in the fresh tree: {fresh:?}"
    );
    let (idx, sel) = retarget_tree_idx(&fresh, &fresh_b, two, Some(&key));
    assert_eq!(
        fresh[idx].kind,
        TreeKind::Host,
        "the eye landed on a host row, not mid-neighbor"
    );
    assert_eq!(
        fresh[idx].agent_idx, 0,
        "the eye keeps ITS host (a1), never the neighbor"
    );
    assert_eq!(
        sel.as_deref(),
        Some("host:a1"),
        "the aim re-keys to the host"
    );
}

/// The 784 host-departure word stands: the aimed host LEFT the roster —
/// no row of its survives to walk to — and the place wins (clamped,
/// re-keyed to whatever row now lives there).
#[test]
fn a_host_that_left_still_keeps_the_clamped_place() {
    let (rows, b) = two_pane_rows();
    let two = rows.iter().position(|r| r.label == "two:opencode").unwrap();
    let key = tree_key(&rows[two], &b);
    // The aimed host a1 left entirely: the board holds only the neighbor,
    // so no aimed-host row survives to walk to — the place wins.
    let mut left_b = b.clone();
    left_b.agents = vec![agent("a2", "neighbor")];
    let fresh = build_tree(&left_b, 0, &[], &empty_agg(), &HashSet::new());
    let (idx, sel) = retarget_tree_idx(&fresh, &left_b, two, Some(&key));
    assert_eq!(
        idx,
        two.min(fresh.len() - 1),
        "no ancestor to walk to: clamped, no jump to the ends"
    );
    let want = fresh
        .get(idx)
        .map(|r| tree_key(r, &left_b))
        .map(|k| k.to_string());
    assert_eq!(
        sel.as_deref(),
        want.as_deref(),
        "the place's row becomes the new aim (the 784 law)"
    );
}

#[test]
fn no_aim_yet_keeps_the_clamped_place() {
    let (rows, b) = two_pane_rows();
    let (idx, sel) = retarget_tree_idx(&rows, &b, 1, None);
    assert_eq!(idx, 1, "nothing aimed: nothing moves");
    assert_eq!(sel, None, "and no aim is invented");
}

/// Wave 1411: the host row speaks its panes' aggregate word — a held
/// question is visible on the fleet tree without unfolding (pane rows
/// render only for the aimed host, so a folded foreign host was silent
/// even with a question live). The map the console computes rides in as
/// data; an agent the console has not seen says NOTHING (no fake `✓`).
#[test]
fn the_host_row_carries_its_panes_aggregate_word() {
    use drover_core::agent_state::AgentState;
    let b = board_fixture();
    let mut agg: HashMap<String, Option<AgentState>> = HashMap::new();
    agg.insert("a1".to_string(), Some(AgentState::Waiting));
    let rows = build_tree(&b, 0, &[], &agg, &HashSet::new());
    let host = rows
        .iter()
        .find(|r| r.kind == TreeKind::Host && r.label == "kkk")
        .expect("the a1 host row exists");
    assert_eq!(
        host.agg,
        Some(AgentState::Waiting),
        "the word the panes say rides the host row"
    );
    let other = rows
        .iter()
        .find(|r| r.kind == TreeKind::Host && r.label == "local")
        .expect("the a2 host row exists");
    assert_eq!(
        other.agg, None,
        "an agent with no seen pane says NOTHING — honest absence"
    );
}

/// The console's OWN record is one of the roster's rows (the relay
/// delivers it — wave 1294's "send-only = me", 1456's live re-hearing
/// keeps it fresh): the row says so. `Board.me` was filled by the engine
/// since forever and read by nobody — this word is its first reader.
#[test]
fn the_consoles_own_row_says_self_and_foreign_rows_stay_clean() {
    let mut b = board_fixture();
    b.me = "s1".into();
    let mut self_console = agent("s1", "lonely");
    self_console.accepts_commands = false;
    b.agents.push(self_console);
    let rows = build_tree(&b, 0, &[], &empty_agg(), &HashSet::new());
    let mine = rows
        .iter()
        .find(|r| r.kind == TreeKind::Host && r.label == "lonely")
        .expect("the self row exists");
    assert_eq!(
        mine.detail, "send-only · self",
        "the console's own row names itself: {:?}",
        mine.detail
    );
    let foreign = rows
        .iter()
        .find(|r| r.kind == TreeKind::Host && r.label == "kkk")
        .expect("a foreign row exists");
    assert!(
        !foreign.detail.contains("self"),
        "a foreign row carries no self word: {:?}",
        foreign.detail
    );
}

/// The self word rides BEFORE the identity marker: `send-only · self ·
/// identity ×2` — a victim console reading its own row gets both words,
/// the marker still the loudest tail, `self` never crowding it out.
#[test]
fn the_self_word_and_the_marker_share_the_victims_row() {
    let mut b = board_fixture();
    b.me = "t1".into();
    let mut twin = agent("t1", "drover");
    twin.accepts_commands = false;
    twin.connections = Some(2);
    b.agents.push(twin);
    let rows = build_tree(&b, 0, &[], &empty_agg(), &HashSet::new());
    let row = rows
        .iter()
        .find(|r| r.kind == TreeKind::Host && r.label == "drover")
        .expect("the self twin's row exists");
    assert_eq!(
        row.detail, "send-only · self · identity ×2",
        "both words on the victim's own row: {:?}",
        row.detail
    );
}

/// One slot per kind: pane rows speak their own state (read off the
/// aimed strip), cli/more rows are furniture — the aggregate is the
/// HOST row's word alone.
#[test]
fn the_aggregate_is_the_host_rows_word_alone() {
    use drover_core::agent_state::AgentState;
    let b = board_fixture();
    let panes = vec![pane("ra0", "bash")];
    let mut open = HashSet::new();
    open.insert("host:a1".into());
    open.insert("cli:a1:shell".into());
    let mut agg: HashMap<String, Option<AgentState>> = HashMap::new();
    agg.insert("a1".to_string(), Some(AgentState::Dead));
    let rows = build_tree(&b, 0, &panes, &agg, &open);
    let non_host = rows.iter().filter(|r| r.kind != TreeKind::Host);
    for r in non_host {
        assert_eq!(r.agg, None, "a {:?} row carries no aggregate", r.kind);
    }
    let host = rows.iter().find(|r| r.kind == TreeKind::Host).unwrap();
    assert_eq!(host.agg, Some(AgentState::Dead), "the host row does");
}

/// The relay counts connections per agent-id; a foreign record answered
/// by more than one connection is the twin-identity fault (#85 — two
/// consoles on one default id blind each other). The send-only row says
/// the count: the fault is readable from any healthy console. Neutralize
/// the derivation and every leg here goes red.
#[test]
fn a_shared_identity_is_said_on_the_send_only_row() {
    let mut b = board_fixture();
    let mut twin = agent("t1", "drover");
    twin.accepts_commands = false;
    twin.connections = Some(2);
    b.agents.push(twin);
    let rows = build_tree(&b, 0, &[], &empty_agg(), &HashSet::new());
    let row = rows
        .iter()
        .find(|r| r.kind == TreeKind::Host && r.label == "drover")
        .expect("the send-only peer's row exists");
    assert_eq!(
        row.detail, "send-only · identity ×2",
        "the shared id speaks its count: {:?}",
        row.detail
    );
}

/// The marker is the duplicate's word, not decoration: a solo record
/// (None or one connection) stays clean, and a COMMAND-CAPABLE host is
/// out of scope — the class is console twins; a host-side marker waits
/// for its own live pain.
#[test]
fn a_solo_or_command_capable_record_never_says_identity() {
    let mut b = board_fixture();
    let mut solo = agent("s1", "lonely");
    solo.accepts_commands = false;
    solo.connections = Some(1);
    let mut uncounted = agent("u1", "quiet");
    uncounted.accepts_commands = false;
    uncounted.connections = None;
    let mut loud_host = agent("h9", "kkk-two");
    loud_host.connections = Some(3);
    b.agents.push(solo);
    b.agents.push(uncounted);
    b.agents.push(loud_host);
    let rows = build_tree(&b, 0, &[], &empty_agg(), &HashSet::new());
    for (id, name) in [("s1", "lonely"), ("u1", "quiet"), ("h9", "kkk-two")] {
        let row = rows
            .iter()
            .find(|r| r.kind == TreeKind::Host && r.label == name)
            .unwrap_or_else(|| panic!("the {name} row exists"));
        assert!(
            !row.detail.contains("identity"),
            "{name} ({id}) carries no identity marker: {:?}",
            row.detail
        );
    }
}
