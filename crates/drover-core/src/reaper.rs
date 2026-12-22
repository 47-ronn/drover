//! The boot-time reaper (BACKLOG #72, our half): the console cleans up
//! after ITS OWN consoles that died WITHOUT their teardown (SIGKILL,
//! abort) — the windows Drop cannot cover. The live lesson (1310): an
//! orphan companion holds the pinned agent-id, the relay's dedup hides
//! the twin, and dispatches land on the dead console's zombie instead of
//! the fresh join.
//!
//! The law of the kill — every leg verifiable, never a guess:
//! - only what THIS store's console recorded as its own spawn (the ledger);
//! - the /proc identity must still match (exe link + start ticks — pid
//!   reuse changes both, a respawned identity changes the pid);
//! - the recording console must be DEAD (a live console's child is its
//!   property — two consoles may share one db);
//! - never this process itself.
//!
//! Everything else is left alone with an honest word.

use crate::store::{SpawnLedger, Store};
use std::time::Duration;

/// The ledger kind this module owns: the local companion.
pub const COMPANION: &str = "companion";

/// The /proc identity of a live process: what it runs and when it started
/// (clock ticks since boot — stable under pid reuse).
#[derive(Debug, Clone, PartialEq)]
pub struct ProcFacts {
    pub exe: String,
    pub start_ticks: u64,
}

#[cfg(unix)]
pub fn proc_facts(pid: u32) -> Option<ProcFacts> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // field 22 (starttime) sits AFTER the comm field, which may contain
    // spaces and parens — split after the LAST ')' and count from state.
    let after_comm = stat.rsplit_once(')')?.1;
    let mut fields = after_comm.split_whitespace();
    // A ZOMBIE is a dead process whose parent has not waited yet: it holds
    // no room, no socket, no identity — for the reaper it is already gone
    // (the live parent reaps it in its own time).
    if fields.next()? == "Z" {
        return None;
    }
    let start_ticks = fields
        .nth(18)? // state was field 3 → starttime (field 22) is 18 tokens later
        .parse::<u64>()
        .ok()?;
    let exe = std::fs::read_link(format!("/proc/{pid}/exe"))
        .ok()?
        .to_string_lossy()
        .into_owned();
    Some(ProcFacts { exe, start_ticks })
}

#[cfg(not(unix))]
pub fn proc_facts(_pid: u32) -> Option<ProcFacts> {
    None
}

/// What the reaper may do with one ledger row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReapVerdict {
    /// Dead console, live child, identity proven — kill it.
    Reap,
    /// Nothing at that pid — the row is stale.
    Gone,
    /// The pid lives, but not as the recorded process (pid reuse, or a
    /// respawned identity) — never kill on a guess.
    IdentityDrift,
    /// The recording console still runs — the child is its property.
    ConsoleLives,
    /// The record carries no /proc identity (or the owner's identity is
    /// unrecorded) — never kill without identity.
    NoFacts,
}

/// The truth table — pure, so the tests can pin every leg of the law.
pub fn verdict(
    rec: &SpawnLedger,
    child: Option<ProcFacts>,
    console: Option<ProcFacts>,
) -> ReapVerdict {
    if rec.exe.is_empty() || rec.proc_start_ticks == 0 {
        return ReapVerdict::NoFacts;
    }
    if rec.console_start_ticks == 0 {
        // The owner's identity was never recorded — the child is nobody's
        // proven orphan. Spare.
        return ReapVerdict::ConsoleLives;
    }
    let Some(child) = child else {
        return ReapVerdict::Gone;
    };
    if child.exe != rec.exe || child.start_ticks != rec.proc_start_ticks {
        return ReapVerdict::IdentityDrift;
    }
    match console {
        Some(c) if c.start_ticks == rec.console_start_ticks => ReapVerdict::ConsoleLives,
        // console gone, or its pid now belongs to someone else — either way
        // the console that recorded this child is dead.
        _ => ReapVerdict::Reap,
    }
}

/// TERM the recorded spawn's process group, then prove the death; KILL if
/// TERM alone will not end it. Own-group spawn (process_group(0)) makes
/// the group id == pid, the same hand the clean quit uses. True = death
/// proven by /proc.
fn terminate_spawn(pid: u32) -> bool {
    // NB: dash's kill builtin REJECTS `--` before a negative pid ("Illegal
    // number: -") — the group hand must be `kill -TERM -PID` (verified in
    // the reaper tests, which kill a real own-group process).
    let signal = |sig: &str| {
        let _ = std::process::Command::new("sh")
            .arg("-c")
            .arg(format!("kill {sig} -{pid} 2>/dev/null"))
            .status();
    };
    signal("-TERM");
    for _ in 0..20 {
        if proc_facts(pid).is_none() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    signal("-KILL");
    for _ in 0..10 {
        if proc_facts(pid).is_none() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// Read the ledger, clean up what the law allows, speak what happened.
/// Every word is for the boot mouth (pre-TUI stdout) and the log; a live
/// console's rows stay in the ledger for their own console's next boot.
pub fn reap_previous(store: &Store) -> Vec<String> {
    let rows = match store.spawn_rows(COMPANION) {
        Ok(rows) => rows,
        Err(e) => {
            return vec![format!("spawn ledger unreadable: {e:#} — nothing reaped")];
        }
    };
    let mut words = Vec::new();
    for rec in rows {
        if rec.pid == std::process::id() {
            continue; // never myself
        }
        let child = proc_facts(rec.pid);
        let console = proc_facts(rec.console_pid);
        let kind_word = if rec.kind == COMPANION {
            "companion".to_string()
        } else {
            rec.kind.clone()
        };
        match verdict(&rec, child, console) {
            ReapVerdict::Reap => {
                if terminate_spawn(rec.pid) {
                    words.push(format!(
                        "reaped orphan {kind_word} (pid {}) left by a dead console (pid {})",
                        rec.pid, rec.console_pid
                    ));
                    // The second hand: the engine reads this moment to end
                    // fired rows whose executor died with the orphan —
                    // hygiene must never break a boot, failures warn.
                    if let Err(e) = store.record_boot_reap(rec.pid, crate::now_ms()) {
                        tracing::warn!("drover: boot-reap record failed: {e:#}");
                    }
                    let _ = store.forget_spawn(&rec.kind, &rec.boot_id);
                } else {
                    words.push(format!(
                        "orphan {kind_word} (pid {}) survived TERM and KILL — left alive, the ledger row stays",
                        rec.pid
                    ));
                }
            }
            ReapVerdict::Gone => {
                words.push(format!(
                    "previous {kind_word} record (pid {}) is stale — the process is gone, ledger cleaned",
                    rec.pid
                ));
                let _ = store.forget_spawn(&rec.kind, &rec.boot_id);
            }
            ReapVerdict::IdentityDrift => {
                words.push(format!(
                    "previous {kind_word} record (pid {}) now belongs to another process — never killed on a guess, ledger cleaned",
                    rec.pid
                ));
                let _ = store.forget_spawn(&rec.kind, &rec.boot_id);
            }
            ReapVerdict::ConsoleLives => {
                words.push(format!(
                    "a {kind_word} (pid {}) from a live console (pid {}) — left alone",
                    rec.pid, rec.console_pid
                ));
            }
            ReapVerdict::NoFacts => {
                // No identity to verify — keep the row, say nothing at boot.
            }
        }
    }
    words
}

/// The ledger row for a spawn that just happened: this console's identity
/// plus the child's /proc facts (missing facts are honest zeroes — the
/// verdict spares what it cannot prove).
pub fn ledger_row(kind: &str, pid: u32) -> SpawnLedger {
    let console = proc_facts(std::process::id()).unwrap_or(ProcFacts {
        exe: String::new(),
        start_ticks: 0,
    });
    let child = proc_facts(pid).unwrap_or(ProcFacts {
        exe: String::new(),
        start_ticks: 0,
    });
    SpawnLedger {
        kind: kind.to_string(),
        boot_id: format!("{}-{}", console.start_ticks, std::process::id()),
        pid,
        exe: child.exe,
        proc_start_ticks: child.start_ticks,
        console_pid: std::process::id(),
        console_start_ticks: console.start_ticks,
        created_at: crate::now_ms(),
    }
}

/// Record a spawn (hygiene must never break a boot — failures warn).
pub fn record_spawn(store: &Store, kind: &str, pid: u32) {
    let rec = ledger_row(kind, pid);
    if let Err(e) = store.record_spawn(&rec) {
        tracing::warn!("drover: spawn ledger write failed: {e:#}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory_store() -> Store {
        Store::load(std::path::PathBuf::from(":memory:"))
    }

    #[cfg(unix)]
    fn spawn_grouped_sleeper() -> (std::process::Child, ProcFacts) {
        use std::os::unix::process::CommandExt;
        let mut cmd = std::process::Command::new("sleep");
        cmd.arg("30")
            .process_group(0)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        let child = cmd.spawn().expect("spawn a grouped sleeper");
        let pid = child.id();
        let facts = proc_facts(pid).expect("a fresh child has /proc facts");
        (child, facts)
    }

    #[cfg(unix)]
    fn row_for(pid: u32, facts: &ProcFacts, console_ticks: u64) -> SpawnLedger {
        SpawnLedger {
            kind: COMPANION.to_string(),
            boot_id: format!("boot-{}", crate::now_ms()),
            pid,
            exe: facts.exe.clone(),
            proc_start_ticks: facts.start_ticks,
            console_pid: std::process::id(),
            console_start_ticks: console_ticks,
            created_at: crate::now_ms(),
        }
    }

    /// The verdict table: every leg of the law, pinned.
    #[test]
    fn the_verdict_table_speaks_every_leg_of_the_law() {
        let rec = SpawnLedger {
            kind: COMPANION.to_string(),
            boot_id: "b".into(),
            pid: 4242,
            exe: "/bin/remote-agent".into(),
            proc_start_ticks: 777,
            console_pid: 17,
            console_start_ticks: 55,
            created_at: 1,
        };
        let child = ProcFacts {
            exe: "/bin/remote-agent".into(),
            start_ticks: 777,
        };
        let console = ProcFacts {
            exe: "/bin/drover".into(),
            start_ticks: 55,
        };
        // dead console + proven identity → reap
        assert_eq!(verdict(&rec, Some(child.clone()), None), ReapVerdict::Reap);
        // live console (same ticks) → its property
        assert_eq!(
            verdict(&rec, Some(child.clone()), Some(console.clone())),
            ReapVerdict::ConsoleLives
        );
        // the pid now runs someone else → never a guess
        let stranger = ProcFacts {
            exe: "/bin/other".into(),
            start_ticks: 777,
        };
        assert_eq!(
            verdict(&rec, Some(stranger), None),
            ReapVerdict::IdentityDrift
        );
        let moved = ProcFacts {
            exe: "/bin/remote-agent".into(),
            start_ticks: 778,
        };
        assert_eq!(verdict(&rec, Some(moved), None), ReapVerdict::IdentityDrift);
        // nothing at that pid → stale
        assert_eq!(verdict(&rec, None, None), ReapVerdict::Gone);
        // no recorded identity → spare regardless
        let blind = SpawnLedger {
            exe: String::new(),
            proc_start_ticks: 0,
            ..rec.clone()
        };
        assert_eq!(
            verdict(&blind, Some(child.clone()), None),
            ReapVerdict::NoFacts
        );
        // unrecorded owner identity → spare
        let orphan_owner = SpawnLedger {
            console_start_ticks: 0,
            ..rec.clone()
        };
        assert_eq!(
            verdict(&orphan_owner, Some(child), None),
            ReapVerdict::ConsoleLives
        );
    }

    /// The flagship leg: a dead console's recorded companion is reaped,
    /// the ledger row served its purpose, /proc proves the death.
    #[cfg(unix)]
    #[test]
    fn a_dead_consoles_recorded_companion_is_reaped() {
        let store = memory_store();
        let (mut sleeper, facts) = spawn_grouped_sleeper();
        let pid = sleeper.id();
        // console recorded with WRONG ticks = that console is gone
        let rec = row_for(pid, &facts, facts.start_ticks.wrapping_add(9_999));
        store.record_spawn(&rec).expect("seed the ledger");
        let words = reap_previous(&store);
        assert!(
            words.iter().any(|w| w.contains("reaped orphan companion")),
            "the reap word is spoken: {words:?}"
        );
        for _ in 0..30 {
            if proc_facts(pid).is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(
            proc_facts(pid).is_none(),
            "the orphan is really dead after the reap"
        );
        assert!(
            store.spawn_rows(COMPANION).expect("rows").is_empty(),
            "the served row is forgotten"
        );
        let _ = sleeper.wait(); // no zombie left behind
    }

    /// The guard leg: a LIVE console's child is its property — the reaper
    /// leaves it alone and the row stays for its own console's next boot.
    #[cfg(unix)]
    #[test]
    fn a_live_consoles_companion_is_left_alone() {
        let store = memory_store();
        let (mut sleeper, facts) = spawn_grouped_sleeper();
        let pid = sleeper.id();
        let my_facts = proc_facts(std::process::id()).expect("our own facts");
        let rec = row_for(pid, &facts, my_facts.start_ticks);
        store.record_spawn(&rec).expect("seed the ledger");
        let words = reap_previous(&store);
        assert!(
            words.iter().any(|w| w.contains("left alone")),
            "the spare word is spoken: {words:?}"
        );
        assert!(
            proc_facts(pid).is_some(),
            "the live console's child survives the boot"
        );
        assert_eq!(
            store.spawn_rows(COMPANION).expect("rows").len(),
            1,
            "the row stays — its own console will serve it"
        );
        // cleanup: never leave a sleeper behind (same spell the reaper
        // speaks — dash's builtin takes no `--` before a negative pid)
        let _ = std::process::Command::new("sh")
            .arg("-c")
            .arg(format!("kill -TERM -{pid} 2>/dev/null"))
            .status();
        for _ in 0..30 {
            if proc_facts(pid).is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(proc_facts(pid).is_none(), "sleeper cleaned up");
        let _ = sleeper.wait(); // no zombie left behind
    }

    /// The ledger roundtrip: one row per boot, upsert replaces, forget
    /// removes — the reading list stays exact.
    #[test]
    fn the_ledger_roundtrip_is_exact() {
        let store = memory_store();
        let mut a = SpawnLedger {
            kind: COMPANION.into(),
            boot_id: "boot-a".into(),
            pid: 11,
            exe: "/bin/x".into(),
            proc_start_ticks: 1,
            console_pid: 2,
            console_start_ticks: 3,
            created_at: 100,
        };
        let b = SpawnLedger {
            boot_id: "boot-b".into(),
            created_at: 200,
            ..a.clone()
        };
        store.record_spawn(&a).expect("insert a");
        store.record_spawn(&b).expect("insert b");
        let rows = store.spawn_rows(COMPANION).expect("rows");
        assert_eq!(rows.len(), 2, "one row per boot");
        assert_eq!(rows[0].boot_id, "boot-a", "ordered by created_at");
        a.pid = 99;
        store.record_spawn(&a).expect("upsert a");
        let rows = store.spawn_rows(COMPANION).expect("rows");
        assert_eq!(rows.len(), 2, "upsert replaces, no duplicate");
        assert_eq!(
            rows.iter().find(|r| r.boot_id == "boot-a").expect("a").pid,
            99
        );
        store.forget_spawn(COMPANION, "boot-a").expect("forget");
        let rows = store.spawn_rows(COMPANION).expect("rows");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].boot_id, "boot-b");
    }
}
