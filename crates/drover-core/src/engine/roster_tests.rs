//! The roster-order tests (`crate::engine::roster_tests` — the same
//! module the inline mod used to be; managed hosts first, by name).

use super::*;

fn peer(id: &str, name: &str, accepts: bool) -> crate::AgentInfo {
    crate::AgentInfo {
        id: id.into(),
        name: name.into(),
        mode: crate::remote_agents_shared::AgentMode::Bypass,
        os: "linux".into(),
        arch: "x86_64".into(),
        hostname: "h".into(),
        tags: Vec::new(),
        platform: Default::default(),
        version: "0.1.52".into(),
        autonomous: false,
        accepts_commands: accepts,
        connected_at: 0,
        connections: None,
        session_id: None,
        update_available: None,
    }
}

#[test]
fn the_roster_is_stable_drivable_first_self_last() {
    // The README contract: "drivable hosts first, this orchestrator
    // last" — and the order never shuffles on re-connect (equal keys
    // keep join order: the sort is stable).
    let mut roster = vec![
        peer("z", "zeta", false),   // send-only
        peer("a", "alpha", true),   // drivable
        peer("d", "drover", false), // THIS orchestrator
        peer("b", "beta", true),    // drivable
        peer("y", "zeta", false),   // send-only, same name as zeta
    ];
    sort_roster_stably(&mut roster);
    let order: Vec<String> = roster.iter().map(|p| p.id.clone()).collect();
    assert_eq!(
        order,
        vec!["a", "b", "d", "y", "z"],
        "drivable by name first, send-only after; the id breaks name ties"
    );
    // Re-sorting the already-sorted roster is a no-op (deterministic).
    sort_roster_stably(&mut roster);
    let again: Vec<String> = roster.iter().map(|p| p.id.clone()).collect();
    assert_eq!(order, again);
}
