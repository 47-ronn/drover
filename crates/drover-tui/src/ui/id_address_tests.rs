
//! Wave 912 — the console's spine addresses the fleet by ID: the
//! switch's list ask, the typing, the canon of name-spawned jobs, the
//! words' name. The wave-909 rule made state: two same-named hosts are
//! two hosts, and every wire ask goes to the one the id names.

use super::direct_mode_tests::{agent, ui_with_engine, FAKE_WIRE_ASKS};

fn twin(id: &str) -> drover_core::AgentInfo {
    let mut a = agent("local");
    a.id = id.into();
    a
}

fn pane(target: &str, window: &str) -> drover_core::remote_agents_shared::PaneInfo {
    drover_core::remote_agents_shared::PaneInfo {
        target: target.into(),
        pane_id: format!("%{window}"),
        session: "ra".into(),
        window: window.into(),
        command: "bash".into(),
        dead: false,
    }
}

/// Wait (bounded) until the fake wire saw a pane ask of `kind` FROM
/// `agent`, and return it. The spawned workers race the test — the
/// poll is the capture discipline; the unique twin ids make the ask
/// unmistakably ours (a name-addressed ask would carry `local` and
/// never surface).
fn wait_ask(kind: &str, agent: &str, from: std::time::Instant) -> (String, String) {
    let deadline = from + std::time::Duration::from_secs(5);
    loop {
        let asks = FAKE_WIRE_ASKS.lock().unwrap().clone();
        if let Some(hit) = asks
            .iter()
            .find(|(a, k, _)| a == agent && *k == kind)
            .map(|(a, _, t)| (a.clone(), t.clone()))
        {
            return hit;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the {kind} ask never reached the wire as {agent:?}: {asks:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn the_switch_asks_the_aimed_id_not_the_shared_name() {
    let (mut ui, _cap) = ui_with_engine();
    {
        let mut b = ui.board.blocking_write();
        b.agents = vec![twin("twin-b-912"), twin("twin-a-912")];
    }
    // The operator aims at the SECOND row — a same-named twin.
    ui.select_agent(1);
    assert_eq!(ui.agent_id(), "twin-a-912");
    let t0 = std::time::Instant::now();
    ui.switch_refresh();
    let (addr, _) = wait_ask("pl", "twin-a-912", t0);
    assert_eq!(
        addr, "twin-a-912",
        "the list ask carries the aimed TWIN's id — a name would refuse ambiguous on the wire"
    );
}

#[test]
fn typing_rides_the_aimed_id() {
    let (mut ui, _cap) = ui_with_engine();
    {
        let mut b = ui.board.blocking_write();
        b.agents = vec![twin("twin-a-912"), twin("twin-b-912")];
    }
    ui.select_agent(0); // the first row — still a twin, not "first local"
    ui.panes = vec![pane("ra:b.0", "0")];
    ui.pane_idx = 0;
    ui.direct_buf.push_str("hi twin");
    let t0 = std::time::Instant::now();
    ui.flush_direct();
    let (addr, text) = wait_ask("psend", "twin-a-912", t0);
    assert_eq!(text, "hi twin", "the typed text arrived whole");
    assert_eq!(
        addr, "twin-a-912",
        "the keys went to the aimed twin's id — never to a name"
    );
}

#[test]
fn canon_normalizes_a_name_job_to_its_id() {
    let (ui, _cap) = ui_with_engine();
    {
        let mut b = ui.board.blocking_write();
        b.agents = vec![agent("local"), agent("kkk")];
    }
    assert_eq!(ui.canon("local"), "id-local", "a unique name resolves");
    assert_eq!(ui.canon("id-local"), "id-local", "an id passes through");
    assert_eq!(
        ui.canon("ghost"),
        "ghost",
        "an unknown rides (the relay names the miss)"
    );
    // Twins: the name is NOT an address — canon keeps the raw string
    // (the wire refuses it with the resolver's words; ambiguous jobs
    // never enter the caches because Err outcomes skip every drain's
    // cache write).
    {
        let mut b = ui.board.blocking_write();
        b.agents = vec![twin("twin-a"), twin("twin-b")];
    }
    assert_eq!(
        ui.canon("local"),
        "local",
        "an ambiguous name stays raw — the wire judges"
    );
}

#[test]
fn display_name_prefers_the_roster_and_falls_back_to_the_id() {
    let (ui, _cap) = ui_with_engine();
    {
        let mut b = ui.board.blocking_write();
        b.agents = vec![agent("local"), agent("kkk")];
    }
    assert_eq!(ui.display_name("id-kkk"), "kkk", "the roster's name");
    assert_eq!(
        ui.display_name("gone-id"),
        "gone-id",
        "a departed id still speaks — honestly, as the id"
    );
}
