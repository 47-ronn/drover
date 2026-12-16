//! The jump-back pins (`ctrl+o`, pure layer): the truth table of `plan` —
//! nowhere, already-there, gone-but-held, and the landings — plus the
//! snap's emptiness rule.

#![cfg(test)]

use crate::jump_back::{plan, Plan, PrevAim};

fn prev(agent: &str, pane: Option<&str>) -> Option<PrevAim> {
    PrevAim::snap(agent, "word", pane)
}

/// The roster the table runs against: two hosts, ids and words. A record
/// resolves by ID — a name-twin of another host never receives a jump.
fn roster() -> Vec<(String, String)> {
    vec![
        ("id-a".to_string(), "local".to_string()),
        ("id-b".to_string(), "kkk".to_string()),
    ]
}

/// First press on a fresh console: nothing is recorded yet — the honest
/// zero, no churn.
#[test]
fn no_record_speaks_nowhere() {
    let r = roster();
    assert_eq!(plan(None, "id-a", Some("ra:0.0"), &r), Plan::Nowhere);
}

/// The record IS the current place: refuse with words, no move. Both the
/// agent-level place and the pane-level one are the same-place verdict.
#[test]
fn the_current_place_refuses_as_already_there() {
    let r = roster();
    let p = prev("id-a", Some("ra:0.0"));
    assert_eq!(
        plan(p.as_ref(), "id-a", Some("ra:0.0"), &r),
        Plan::AlreadyThere,
        "same host, same pane"
    );
    let p = prev("id-a", None);
    assert_eq!(plan(p.as_ref(), "id-a", None, &r), Plan::AlreadyThere);
    // A record WITH a pane while the console stands on the host with no
    // pane aimed: a different place — the landing may aim the pane.
    let p = prev("id-a", Some("ra:0.0"));
    assert_eq!(
        plan(p.as_ref(), "id-a", None, &r),
        Plan::Land {
            idx: 0,
            pane: Some("ra:0.0".into())
        }
    );
}

/// The plain flip: the recorded host is in the roster — land at its
/// roster index with the recorded pane (or the agent-level place).
#[test]
fn a_live_record_lands_at_the_roster_index() {
    let r = roster();
    let p = prev("id-b", Some("ra:1.0"));
    assert_eq!(
        plan(p.as_ref(), "id-a", Some("ra:0.0"), &r),
        Plan::Land {
            idx: 1,
            pane: Some("ra:1.0".into())
        }
    );
    let p = prev("id-b", None);
    assert_eq!(
        plan(p.as_ref(), "id-a", Some("ra:0.0"), &r),
        Plan::Land { idx: 1, pane: None }
    );
}

/// The recorded host left the roster: the verdict names it (the words ride
/// in the record) and the router holds the record — hosts rejoin.
#[test]
fn a_gone_host_names_itself_and_holds() {
    let r = roster();
    let mut p = prev("id-x", Some("ra:9.9")).unwrap();
    p.name = "ghost".to_string();
    assert_eq!(
        plan(Some(&p), "id-a", Some("ra:0.0"), &r),
        Plan::HostGone {
            name: "ghost".to_string()
        }
    );
}

/// The address speaks ids: a record whose id is not in the roster stays
/// gone even when ANOTHER host carries the same display word (the wave-912
/// twin rule — a name-match would jump onto the first twin).
#[test]
fn the_record_resolves_by_id_never_by_name() {
    let mut r = roster();
    r[1] = ("id-c".to_string(), "word".to_string()); // same word, new id
    let p = prev("id-b", Some("ra:1.0"));
    assert!(
        matches!(
            plan(p.as_ref(), "id-a", Some("ra:0.0"), &r),
            Plan::HostGone { .. }
        ),
        "the old id is gone — the word-twin must not receive the jump"
    );
}

/// Snap: an empty agent id is no place (boot, or the roster just lost the
/// watched host) — no record, and the previous record must survive the
/// empty moment (the router's snap is skipped, the record stays).
#[test]
fn an_empty_agent_snaps_to_nothing() {
    assert_eq!(PrevAim::snap("", "local", Some("ra:0.0")), None);
    let p = PrevAim::snap("id-a", "local", Some("ra:0.0")).unwrap();
    assert_eq!(p.agent, "id-a");
    assert_eq!(p.name, "local");
    assert_eq!(p.pane.as_deref(), Some("ra:0.0"));
    let p = PrevAim::snap("id-a", "local", None).unwrap();
    assert_eq!(p.pane, None, "a host-level place records no pane");
}
