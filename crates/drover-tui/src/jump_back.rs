//! Jump back (ctrl+o) — the fleet's alternate screen.
//!
//! The herdr lesson (their `last_pane` action: the keybind help sells it as
//! "last pane", the config example says "bind e.g. prefix+tab for global
//! back-and-forth"): the operator's loop between screens is a PING-PONG —
//! check the pane a question announced on, return to what you were reading.
//! A jump list (ctrl+g) is the keyboard's way BETWEEN screens; the way BACK
//! is one chord, not a re-search. drover's moves all funnel through two
//! authoritative switches ([`crate::ui::Ui::select_agent`] /
//! [`crate::ui::Ui::select_pane`]), so the record costs one snapshot per
//! move. Pure decision layer — the routing pins live in
//! `jump_back_tests.rs` (the truth table) and `ui/jump_back_tests.rs` (the
//! real router round-trip).

/// The place the operator came FROM, recorded at every move ([`Plan::Land`]
/// walks back to it). The address speaks IDS (the wave-912 keyspace: two
/// same-named hosts must never trade places); the display word rides along
/// for the refusal's words only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrevAim {
    /// The roster address of the host (id, never a name).
    pub agent: String,
    /// The host's display word — words only, never an address.
    pub name: String,
    /// The full pane target the screen was aimed at, when one was aimed.
    /// `None` = the place was the host itself (a send-only host, or a
    /// strip with no panes yet).
    pub pane: Option<String>,
}

impl PrevAim {
    /// Snapshot the CURRENT place before a move overwrites it. An empty
    /// agent id is no place (boot, or the roster just lost the watched
    /// host) — nothing to remember.
    pub fn snap(agent: &str, name: &str, pane: Option<&str>) -> Option<PrevAim> {
        if agent.is_empty() {
            return None;
        }
        Some(PrevAim {
            agent: agent.to_string(),
            name: name.to_string(),
            pane: pane.map(str::to_string),
        })
    }
}

/// What ctrl+o should do, decided from pure inputs — the router only
/// translates the verdict into moves and words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// Nothing is recorded: the chord speaks the honest zero and keeps the
    /// place.
    Nowhere,
    /// The recorded place IS the current place (the flip already happened,
    /// or the move never changed anything): refuse with words, keep the
    /// record.
    AlreadyThere,
    /// The recorded host left the roster: refuse with words and KEEP the
    /// record — hosts rejoin, the way back holds (herdr's refusal keeps
    /// `previous_pane_id` too).
    HostGone {
        /// The display word for the refusal (the roster cannot resolve it).
        name: String,
    },
    /// Land on the recorded place: `idx` into the roster slice, `pane` =
    /// the recorded target (a missing pane resolves through the pending
    /// jump, the same honest "gone" words any landing speaks).
    Land { idx: usize, pane: Option<String> },
}

/// Decide the chord's verdict. `cur_agent`/`cur_pane` name where the
/// console stands NOW; `roster` is the live roster as (id, name) pairs in
/// board order — `idx` is a roster index, the landing's address.
pub fn plan(
    prev: Option<&PrevAim>,
    cur_agent: &str,
    cur_pane: Option<&str>,
    roster: &[(String, String)],
) -> Plan {
    let Some(p) = prev else {
        return Plan::Nowhere;
    };
    if p.agent == cur_agent && p.pane.as_deref() == cur_pane {
        return Plan::AlreadyThere;
    }
    match roster.iter().position(|(id, _)| id == &p.agent) {
        None => Plan::HostGone {
            name: p.name.clone(),
        },
        Some(idx) => Plan::Land {
            idx,
            pane: p.pane.clone(),
        },
    }
}
