//! The board — drover's shared read-model, the single screen truth.
//!
//! The engine publishes snapshots after every tick ([`crate::engine::publish`]);
//! the console renders them; CLI `dump` serializes them. Nobody but the
//! engine writes; everybody reads `Arc<RwLock<Board>>`.

use crate::envelope::Envelope;
use crate::workflow::Workflow;
use remote_agents_shared::{AgentInfo, SessionMeta};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

#[derive(Debug, Default, Clone)]
pub struct Board {
    /// Room name (never the token).
    pub room: String,
    /// Relay roster (peers currently in the room, us included).
    pub agents: Vec<AgentInfo>,
    /// All workflows, newest first (history included).
    pub workflows: Vec<Workflow>,
    /// Fleet messages (envelopes), newest first — delivery state + replies.
    pub envelopes: Vec<Envelope>,
    /// Journal tail (peer events, newest first).
    pub journal: Vec<JournalLine>,
    /// Are we connected to the relay?
    pub connected: bool,
    /// Our agent id.
    pub me: String,
    /// Relay session id.
    pub session: String,
    /// Last snapshot time (Unix ms).
    pub updated_at: u64,
    /// Per-agent auto-scan (startup / on join): the CLIs found on the host.
    /// Nobody presses "detect" — the engine fills this over the wire.
    pub detected: HashMap<String, Vec<crate::models::Detected>>,
    /// Per-agent dialog index (the host's AI-chat history, via the remote
    /// agent's own `SessionList`) + which of those dialogs are live right now.
    pub sessions: HashMap<String, HostSessions>,
    /// Why the last dialog scan failed, per agent. Without it a broken host
    /// looked like one that was "still indexing", forever.
    pub scan_err: HashMap<String, String>,
    /// Other consoles' needs-you words (wave 1287), learned from the
    /// roster's self-tags. Ephemeral by design — presence, not a synced
    /// board: the peer leaves, the word dies with its roster row.
    pub foreign_needs: Vec<ForeignNeeds>,
}

/// Another console's needs-you word (wave 1287): the peer announced
/// `drover:needs-you=N` (+ parked rows) through its roster tags and the
/// relay re-broadcasts it on every info update. The header shouts it —
/// quieter than the local alarm, because the y lives over there.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ForeignNeeds {
    /// The announcing peer's roster name (e.g. `drover-a`).
    pub peer: String,
    /// How many workflows park on a human over there.
    pub count: usize,
    /// (id8, name) of up to three parked workflows, as announced.
    pub parked: Vec<(String, String)>,
}

/// Derive the foreign needs-you words from the roster: send-only peers
/// (consoles) that announce `drover:` tags. Self is skipped (our own
/// board is not foreign to us), hosts are skipped (their tags are
/// capabilities, never board words), quiet peers are skipped (absence is
/// the zero). Roster order (engine-sorted) is preserved.
#[must_use]
pub fn foreign_needs(roster: &[AgentInfo], me: &str) -> Vec<ForeignNeeds> {
    roster
        .iter()
        .filter(|a| a.id != me && !a.accepts_commands)
        .filter_map(|a| {
            let (count, parked) = crate::needs_you::foreign_needs_from_tags(&a.tags)?;
            Some(ForeignNeeds {
                peer: a.name.clone(),
                count,
                parked,
            })
        })
        .collect()
}

/// One host's indexed dialogs, as reported by its remote agent.
#[derive(Debug, Default, Clone)]
pub struct HostSessions {
    /// The host's provider sessions (claude / opencode / codex / …), newest
    /// first as the agent returns them.
    pub list: Vec<SessionMeta>,
    /// Ids of the sessions currently LIVE on the host (running right now).
    pub active: Vec<String>,
}

/// One orchestrator event in the console journal (P2 #9): connection
/// lifecycle, fleet hosts joining/leaving, task transitions, auto-scans.
/// The engine/peer push these; F3 in the console shows the tail; the
/// desktop's activity feed (0.6 slice 11) reads the same tail.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize)]
pub struct JournalLine {
    /// When the event happened (Unix ms, [`crate::now_ms`]).
    pub t: u64,
    /// The host the event is about — `None` = the relay/connection itself.
    pub agent: Option<String>,
    /// Short description, e.g. `task t-12 → Failed` or `host joined`.
    pub line: String,
}

impl Board {
    /// Header title: room + short session (no secrets ever).
    #[must_use]
    pub fn title(&self) -> String {
        let session = if self.session.is_empty() {
            String::new()
        } else {
            format!(
                " session {}",
                self.session.chars().take(8).collect::<String>()
            )
        };
        format!("room {}{}", self.room, session)
    }

    /// The per-host maps speak the room's keyspace (wave 913): every scan
    /// write lands under the host's ID, so a key the roster doesn't carry
    /// is a stale write — an old app-era scan keyed by NAME (two same-named
    /// hosts overwrote each other in it) or a host that left mid-session.
    /// It dies here, on every publish. Twins keep their distinct id-keyed
    /// rows: the shared NAME was never the key.
    pub fn retain_roster_hosts(&mut self, ids: &[String]) {
        let live = |k: &String| ids.contains(k);
        self.detected.retain(|k, _| live(k));
        self.sessions.retain(|k, _| live(k));
        self.scan_err.retain(|k, _| live(k));
    }
}

pub type SharedBoard = Arc<RwLock<Board>>;

/// A real event needs a free identity in the journal's dedup key
/// `(t, agent, line)` (see [`merge_journal`]): one engine tick steps EVERY
/// armed workflow, so two same-named gates park with the same `(agent,
/// line)` inside one millisecond — and the old code stamped both with the
/// same `now_ms()`, so the merge dropped the second: F3 spoke ONE park
/// where the store held two, and the header's `!! 2 needs you` disagreed
/// with the journal (live find, wave 1175 pass). The clock steps forward
/// until the identity is free — the events did arrive in order, one
/// millisecond of clock is finer than the arrival gap, and the age cell
/// cannot see the difference. A re-delivered window still dedupes: the
/// stepped stamp is baked into the object.
pub fn distinct_t<'a>(
    existing: impl IntoIterator<Item = &'a JournalLine>,
    agent: Option<&str>,
    line: &str,
    mut t: u64,
) -> u64 {
    let existing: Vec<&JournalLine> = existing.into_iter().collect();
    while existing
        .iter()
        .any(|e| e.t == t && e.agent.as_deref() == agent && e.line == line)
    {
        t += 1;
    }
    t
}

/// Merge the peer's fresh window into the board's accumulated journal:
/// events already present (same time/agent/line) are skipped, new ones
/// interleave newest-first, the tail beyond `cap` is dropped. This is what
/// makes the F3 journal survive reconnects — a fresh peer starts empty,
/// but the board remembers.
#[must_use]
pub fn merge_journal(
    existing: &[JournalLine],
    incoming: &[JournalLine],
    cap: usize,
) -> Vec<JournalLine> {
    let mut seen: std::collections::HashSet<(u64, &str, &str)> = existing
        .iter()
        .map(|e| (e.t, e.agent.as_deref().unwrap_or(""), e.line.as_str()))
        .collect();
    let mut out: Vec<JournalLine> = existing.to_vec();
    for e in incoming {
        let id = (e.t, e.agent.as_deref().unwrap_or(""), e.line.as_str());
        if seen.insert(id) {
            out.push(e.clone());
        }
    }
    out.sort_by_key(|e| std::cmp::Reverse(e.t));
    out.truncate(cap);
    out
}

/// How many journal lines the BOARD accumulates across reconnects (the
/// peer keeps 200 per connection; the board keeps twice that, so history
/// survives relay flaps).
pub const JOURNAL_BOARD_CAP: usize = 400;

/// The journal's delta: lines in `current` whose identity — the SAME key
/// [`merge_journal`] dedupes by, `(t, agent, line)` — is absent from
/// `prev`. Order preserved (`current` is newest-first, and a delta of a
/// newest-first list is newest-first). This is the desktop journal push's
/// whole math: the poller clones the board tail each beat and emits only
/// what moved; seeding (history is not news) is the caller's `Option`.
#[must_use]
pub fn journal_new_lines(prev: &[JournalLine], current: &[JournalLine]) -> Vec<JournalLine> {
    let seen: std::collections::HashSet<(u64, &str, &str)> = prev
        .iter()
        .map(|e| (e.t, e.agent.as_deref().unwrap_or(""), e.line.as_str()))
        .collect();
    current
        .iter()
        .filter(|e| !seen.contains(&(e.t, e.agent.as_deref().unwrap_or(""), e.line.as_str())))
        .cloned()
        .collect()
}

#[must_use]
pub fn shared() -> SharedBoard {
    Arc::new(RwLock::new(Board::default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(t: u64, agent: Option<&str>, line: &str) -> JournalLine {
        JournalLine {
            t,
            agent: agent.map(std::string::ToString::to_string),
            line: line.to_string(),
        }
    }

    fn peer(id: &str, name: &str, accepts: bool, tags: &[&str]) -> AgentInfo {
        AgentInfo {
            id: id.into(),
            name: name.into(),
            mode: remote_agents_shared::AgentMode::Plan,
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "h".into(),
            tags: tags.iter().map(|t| (*t).to_string()).collect(),
            platform: Default::default(),
            version: "0.1".into(),
            autonomous: false,
            accepts_commands: accepts,
            connected_at: 0,
            connections: None,
            session_id: None,
            update_available: None,
        }
    }

    /// The foreign-needs derivation (1287): a send-only peer's `drover:`
    /// tags become the word; hosts (their tags are capabilities) and
    /// quiet peers are skipped; self is skipped; roster order stands.
    #[test]
    fn foreign_needs_reads_only_console_announcements() {
        let roster = vec![
            peer("h1", "kkk", true, &["orchestrator", "backend"]),
            peer(
                "c-a",
                "drover-a",
                false,
                &[
                    "orchestrator",
                    "drover:needs-you=2",
                    "drover:parked=a1b2c3d4 fix the gate",
                ],
            ),
            peer("c-b", "drover-b", false, &["orchestrator"]),
            peer("me", "drover-me", false, &["drover:needs-you=9"]),
        ];
        let got = foreign_needs(&roster, "me");
        assert_eq!(got.len(), 1, "one announcing console: {got:?}");
        assert_eq!(got[0].peer, "drover-a");
        assert_eq!(got[0].count, 2);
        assert_eq!(
            got[0].parked,
            vec![("a1b2c3d4".to_string(), "fix the gate".to_string())]
        );
    }

    /// P2 #9 dobór: the board ACCUMULATES the journal across reconnects —
    /// a replayed event dedupes, new ones interleave newest-first, the cap
    /// drops the oldest tail. A fresh peer's empty window no longer wipes
    /// the F3 history.
    /// The desktop journal push's math (0.6 slice 11): a delta against the
    /// previous tail speaks only what moved — new lines ride, replays and
    /// steady state stay quiet — and the newest-first order survives.
    #[test]
    fn journal_new_lines_speaks_only_what_moved() {
        let prev = vec![
            ev(300, Some("kkk"), "scanned · 1 clis"),
            ev(100, None, "connected · s1"),
        ];
        // One new line between beats; the rest is steady state.
        let current = vec![
            ev(500, Some("local"), "host joined"),
            ev(300, Some("kkk"), "scanned · 1 clis"),
            ev(100, None, "connected · s1"),
        ];
        let fresh = journal_new_lines(&prev, &current);
        assert_eq!(fresh.len(), 1, "only the new line rides");
        assert_eq!(fresh[0].t, 500);
        assert_eq!(fresh[0].line, "host joined");
        // No previous tail (a fresh board) — everything is a delta; the
        // SEED (first beat is silent) is the caller's Option, not here.
        assert_eq!(journal_new_lines(&[], &current).len(), 3);
        // Steady state: identical tails say nothing.
        assert!(journal_new_lines(&current, &current).is_empty());
        // A line outside prev — however old (a cap trim, then a replay) —
        // IS a delta; harmless: their feed dedupes by the same id.
        assert_eq!(journal_new_lines(&current[..1], &current[1..]).len(), 2);
    }

    #[test]
    fn merge_journal_dedupes_interleaves_and_caps() {
        // The board remembers the pre-reconnect history…
        let existing = vec![
            ev(300, Some("kkk"), "scanned · 1 clis"),
            ev(100, None, "connected · s1"),
        ];
        // …the fresh peer replays part of it (dedupe) plus new events…
        let incoming = vec![
            ev(300, Some("kkk"), "scanned · 1 clis"), // duplicate
            ev(500, None, "reconnected · s2"),        // new, newest
            ev(400, Some("local"), "host joined"),    // new, middle
        ];
        let merged = merge_journal(&existing, &incoming, 400);
        assert_eq!(merged.len(), 4, "duplicate dropped, 3 unique stay");
        assert_eq!(merged[0].t, 500, "newest first");
        assert_eq!(merged[3].t, 100);
        // …and the cap drops the OLDEST tail.
        let many: Vec<JournalLine> = (0..500usize)
            .rev()
            .map(|t| ev(t as u64, None, "e"))
            .collect();
        let merged2 = merge_journal(&many, &[], 400);
        assert_eq!(merged2.len(), 400);
        assert_eq!(merged2[0].t, 499);
        assert_eq!(merged2[399].t, 100);
    }

    /// The push-side half of the identity law: `distinct_t` hands out free
    /// identities in the `(t, agent, line)` key. A fresh key passes through
    /// untouched, a clash steps one millisecond forward, consecutive clashes
    /// keep stepping (N same-ms parks get N clocks), and a different agent
    /// at the same stamp is already a different identity. The merge stays
    /// key-equality — the PUSHES speak distinct identities (the peer pin
    /// drives the real push end to end).
    #[test]
    fn distinct_t_hands_out_free_identities() {
        let line = |t: u64, a: &str, l: &str| JournalLine {
            t,
            agent: Some(a.into()),
            line: l.into(),
        };
        let win = [
            line(5, "local", "workflow a parked at gate: r"),
            line(9, "local", "workflow a parked at gate: r"),
        ];
        // A fresh key passes through untouched.
        assert_eq!(distinct_t(win.iter(), Some("local"), "host joined", 5), 5);
        // A clash steps one millisecond forward.
        assert_eq!(
            distinct_t(win.iter(), Some("local"), "workflow a parked at gate: r", 9),
            10
        );
        // A different agent at the same stamp is already a free identity.
        assert_eq!(
            distinct_t(win.iter(), Some("kkk"), "workflow a parked at gate: r", 9),
            9
        );
        // Consecutive clashes keep stepping: N parks get N clocks.
        let mut stepped = vec![line(9, "local", "workflow a parked at gate: r")];
        let mut t = distinct_t(
            stepped.iter(),
            Some("local"),
            "workflow a parked at gate: r",
            9,
        );
        for _ in 0..3 {
            stepped.push(line(t, "local", "workflow a parked at gate: r"));
            t = distinct_t(
                stepped.iter(),
                Some("local"),
                "workflow a parked at gate: r",
                t,
            );
        }
        let stamps: Vec<u64> = stepped.iter().map(|e| e.t).collect();
        assert_eq!(
            stamps,
            vec![9, 10, 11, 12],
            "four same-ms parks hold four clocks (vec order, oldest first)"
        );
        // And the merged journal speaks every one of them.
        let merged = merge_journal(&[], &stepped.iter().rev().cloned().collect::<Vec<_>>(), 400);
        assert_eq!(merged.len(), 4, "no park collapses into its sibling");
    }

    /// The per-host maps speak the room's keyspace (wave 913): a key the
    /// roster doesn't carry is a stale write — an old app-era scan keyed
    /// by NAME (two same-named hosts overwrote each other in it, and no
    /// reader ever read it: readers read ids) — it dies on every publish.
    /// Twins keep BOTH their id-keyed rows: the shared name was never the
    /// key. Neutralize `retain_roster_hosts` to a no-op and the stale
    /// keys survive — this pin fails.
    #[test]
    fn retain_roster_hosts_dies_the_stale_keys_and_keeps_the_room() {
        let mut b = Board::default();
        let dialogs = HostSessions {
            list: vec![],
            active: vec![],
        };
        // An old name-keyed write (the app's pre-913 rescan)…
        b.sessions.insert("local".into(), dialogs.clone());
        b.detected.insert("local".into(), Vec::new());
        b.scan_err.insert("local".into(), "stale".into());
        // …and the room's truth: two twins (same NAME, distinct ids).
        b.sessions.insert("id-a".into(), dialogs.clone());
        b.sessions.insert("id-b".into(), dialogs);
        b.detected.insert("id-a".into(), Vec::new());
        b.retain_roster_hosts(&["id-a".into(), "id-b".into()]);
        assert!(
            !b.sessions.contains_key("local")
                && !b.detected.contains_key("local")
                && !b.scan_err.contains_key("local"),
            "a stale name key is nobody's address — it dies"
        );
        assert!(
            b.sessions.contains_key("id-a")
                && b.sessions.contains_key("id-b")
                && b.detected.contains_key("id-a"),
            "the room's hosts keep their id-keyed rows — twins included"
        );
    }
}
