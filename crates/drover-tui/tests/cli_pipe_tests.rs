//! The machine mouth keeps the Unix pipe contract (BACKLOG #67, the wave-1201
//! live find): `drover --db … list | head` used to die in a panic — Rust
//! ignores SIGPIPE by default, so the first write into the dead pipe raised
//! EPIPE and `println!` turned it into "failed printing to stdout" (rc 101,
//! panic text plus a tracing-subscriber complaint on stderr). The route arm
//! in `main` restores SIG_DFL for the CLI verbs only: the verb dies by the
//! pipe (rc 141, silent) — the way cat/grep behave, and what every scripting
//! README pattern (`dump/send for scripts`) assumes.
//!
//! These tests spawn the REAL binary (`CARGO_BIN_EXE_drover`) against a real
//! store seeded through the real `Store` boundary — the contract is the
//! process's, not a function's: no in-process test can hold a broken stdout
//! without holding the whole test harness hostage to it.

use std::io::{BufRead as _, BufReader, Read as _};
use std::os::unix::process::ExitStatusExt as _;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use drover_core::workflow::{Join, Workflow};

/// A fresh store path per test — sibling suites share /tmp's tempdir.
/// The base is tmpfs (/dev/shm) when the machine has it: the seed below
/// pays one commit per workflow through the real Store boundary, and on
/// ext4 every commit is an fsync — the 600-row fixture alone cost the
/// gate ~9 s (the wave-1220 class: bulk seeding hates per-commit
/// fsyncs). tmpfs keeps every byte of the boundary real — the child
/// binary still reads a true file — and drops only the disk round-trips.
/// No /dev/shm (exotic container): falls back to temp_dir, just slower.
fn seeded_store(tag: &str, rows: usize) -> (std::path::PathBuf, std::path::PathBuf) {
    let shm = std::path::PathBuf::from("/dev/shm");
    let base = if shm.is_dir() {
        shm
    } else {
        std::env::temp_dir()
    };
    let dir = base.join(format!(
        "drover-pipe-{}-{}-{}",
        std::process::id(),
        tag,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock is sane")
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let db = dir.join("pipe.db");
    let store = drover_core::Store::load(db.clone());
    for i in 0..rows {
        let wf = Workflow {
            id: format!("pipe-{tag}-{i:04}-1111-2222-3333-444444444444"),
            name: format!("{tag}{i}"),
            sources: vec![],
            join: Join::All,
            dst_agent: "local".into(),
            prompt: "echo seeded".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: "armed".into(),
            iterations: 0,
            fired_task: None,
            // A fat note: every list row rides ~160 bytes, so `rows` decides
            // whether the output can cross a 64 KiB pipe buffer at all.
            note: Some("seed note filler for the pipe buffer overflow — aaa aaa aaa".into()),
            created_at: 1_700_000_000_000 + i as u64,
            state_changed_at: 1_700_000_000_000 + i as u64,
            wake_at: None,
            fired_task_status: None,
        };
        store.insert(&wf).expect("seed workflow");
    }
    (dir, db)
}

/// Wait out a child that must die on its own — a hang here IS the regression
/// (a stdout that ignores EPIPE would block forever once the pipe fills).
fn wait_with_deadline(
    child: &mut std::process::Child,
    deadline: Duration,
) -> std::process::ExitStatus {
    let started = Instant::now();
    loop {
        match child.try_wait().expect("poll the child") {
            Some(status) => return status,
            None if started.elapsed() > deadline => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("the verb never finished — the dead pipe did not stop it");
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

fn stderr_of(child: &mut std::process::Child) -> String {
    let mut buf = String::new();
    if let Some(mut err) = child.stderr.take() {
        let _ = err.read_to_string(&mut buf);
    }
    buf
}

/// The contract, for real: 600 rows × ~160 B ≈ 96 KiB of `list` output cannot
/// fit a 64 KiB pipe, so the verb is guaranteed to still be writing when the
/// reader quits — and with the SIG_DFL route it dies by the pipe: quiet
/// stderr (no panic text, no tracing complaint), death by SIGPIPE (shell rc
/// 141), NOT the old panic-101.
#[test]
fn a_verb_piped_into_a_dead_pipe_dies_the_unix_death_not_a_panic() {
    let (dir, db) = seeded_store("big", 600);
    let mut child = Command::new(env!("CARGO_BIN_EXE_drover"))
        .arg("--db")
        .arg(&db)
        .arg("list")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn the drover binary");

    // Read ONE row (the `head -3` world: the reader quits early), then close
    // the read end — the verb's next write meets the dead pipe.
    let stdout = child.stdout.take().expect("pipe the stdout");
    let mut reader = BufReader::new(stdout);
    let mut first = String::new();
    reader
        .read_line(&mut first)
        .expect("read the first list row");
    assert!(
        first.contains("dst local"),
        "the first row read before the quit is a real list row: {first:?}"
    );
    drop(reader); // the pipe is now dead on the reading side

    let status = wait_with_deadline(&mut child, Duration::from_secs(15));
    let err = stderr_of(&mut child);
    assert_eq!(
        status.signal(),
        Some(libc::SIGPIPE),
        "the verb dies by the pipe (rc 141 to a shell), got {status}; stderr: {err}"
    );
    assert!(
        !err.contains("panicked"),
        "no panic text reaches a script's stderr: {err}"
    );
    assert!(
        !err.contains("Unable to write an event"),
        "no tracing-subscriber complaint on stderr: {err}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The other half of the contract: a FULL write into a live pipe keeps the
/// documented codes — `list` that fits the buffer exits 0 with its words
/// whole. Guards the fix against overreach (a writer that swallows EPIPE by
/// pretending success would break the small-pipe path next).
#[test]
fn a_verb_whose_pipe_stays_live_exits_zero_with_its_words() {
    let (dir, db) = seeded_store("small", 3);
    let child = Command::new(env!("CARGO_BIN_EXE_drover"))
        .arg("--db")
        .arg(&db)
        .arg("list")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn the drover binary");

    // wait_with_output drains both pipes concurrently — the verb's own
    // finish, not a reader's early quit.
    let output = child
        .wait_with_output()
        .expect("the verb finishes on its own");
    assert_eq!(output.status.code(), Some(0), "a live pipe exits happy");
    let err = String::from_utf8_lossy(&output.stderr);
    assert!(
        !err.contains("panicked") && !err.contains("Unable to write"),
        "stderr stays clean on the happy path: {err}"
    );
    let out = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        out.lines().count(),
        3,
        "every row survives a live pipe: {out:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The boot's documented route (the `main` comment): verbs & headless speak
/// tracing to STDERR — "a script's stdout stays clean either way", and a
/// DETACHED daemon's voice must survive its stdout pipe closing. The fmt()
/// default writer is stdout, so before the wave-1425 fix every headless warn
/// died in `Broken pipe` the moment the reader went away (the live find: the
/// daemon's log file stayed empty while tracing's complaint spam filled
/// stderr). The pin holds the contract on the REAL binary: an unreachable
/// relay makes the engine warn deterministically (`connect failed`), and the
/// words must land on stderr while stdout carries nothing at all.
#[test]
fn headless_tracing_speaks_stderr_and_keeps_stdout_clean() {
    let dir = std::env::temp_dir().join(format!(
        "drover-headless-route-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock is sane")
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let db = dir.join("headless.db");
    let cfg = dir.join("cfg");

    // A dead port on loopback: the connect refuses in place, the engine
    // speaks its warn on the first pass — no room, no companion needed
    // (--no-local-agent keeps the boot free of child processes).
    let mut child = Command::new(env!("CARGO_BIN_EXE_drover"))
        .args([
            "--headless",
            "--no-local-agent",
            "--relay",
            "ws://127.0.0.1:1",
            "--room",
            "probe",
            "--token",
            "t",
            "--db",
        ])
        .arg(&db)
        .arg("--config-dir")
        .arg(&cfg)
        .env("RUST_LOG", "warn")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn the headless daemon");

    // One generous beat for the first dial to refuse and speak; the retry
    // backoff starts at 1 s, so the first warn is long since out.
    std::thread::sleep(Duration::from_millis(1500));
    let _ = child.kill();
    let output = child.wait_with_output().expect("the daemon reaps");
    let err = String::from_utf8_lossy(&output.stderr);
    let out = String::from_utf8_lossy(&output.stdout);

    assert!(
        err.contains("connect failed"),
        "the engine's warn lands on stderr: {err}"
    );
    assert!(
        out.trim().is_empty(),
        "a script's stdout stays clean — no tracing on it: {out:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
