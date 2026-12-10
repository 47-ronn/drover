
//! The guard's address is the resolver's truth (the wave-909 rule,
//! engine's `send_only_words` in the TUI edition): a UNIQUE send-only
//! name (or an exact id) refuses before the wire; a name that answers
//! to SEVERAL hosts proves nothing — one of the twins may run — so the
//! verb rides and the wire speaks the ambiguity words. The old guard
//! read the FIRST name-match: a send-only twin first in the roster
//! refused verbs that the roster itself could not address.

use crate::ui::direct_mode_tests::ui_with_engine;

fn t_agent(id: &str, name: &str, accepts: bool) -> drover_core::AgentInfo {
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

#[test]
fn an_ambiguous_name_is_not_a_proven_send_only_the_wire_judges() {
    let (ui, _cap) = ui_with_engine();
    {
        let mut b = ui.board.blocking_write();
        b.agents = vec![
            t_agent("twin-a", "amb", false),
            t_agent("twin-b", "amb", true),
        ];
    }
    assert!(
        ui.send_only_check("amb").is_ok(),
        "an ambiguous name is not a refusal — the wire judges"
    );
    // A UNIQUE send-only name still refuses before the wire.
    {
        let mut b = ui.board.blocking_write();
        b.agents.push(t_agent("solo-id", "solo", false));
    }
    let err = ui.send_only_check("solo").unwrap_err().to_string();
    assert!(err.contains("send-only"), "{err}");
    // An exact id keeps its host's verdict through the resolver.
    assert!(
        ui.send_only_check("twin-a").is_err(),
        "the exact id answers its send-only host"
    );
    assert!(
        ui.send_only_check("twin-b").is_ok(),
        "the drivable twin rides"
    );
    // Unknown names ride — the relay names the miss.
    assert!(ui.send_only_check("ghost-host").is_ok());
}
