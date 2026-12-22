//! The stdin-letter law (the README's `git diff | drover send … -`): `-`
//! reads stdin, a MISSING `--payload` reads stdin too, a multi-line body
//! rides the spine whole, and an EMPTY stdin refuses with nothing queued.
//!
//! These tests spawn the REAL binary (`CARGO_BIN_EXE_drover`) against a real
//! store — the contract is the process's, not a function's: stdin is global
//! to the process, so no in-process test can hold it (the unit pin holds
//! only the blank EXPLICIT payload, `cli_send_refuses_an_empty_payload`).

use std::io::Write as _;
use std::process::{Command, Stdio};

/// A fresh store path per test (the pipe-suite's base: tmpfs when present —
/// no fixture rows here, so ext4 would do, but siblings stay symmetric).
fn scratch_db(tag: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let shm = std::path::PathBuf::from("/dev/shm");
    let base = if shm.is_dir() {
        shm
    } else {
        std::env::temp_dir()
    };
    let dir = base.join(format!(
        "drover-stdin-{}-{}-{}",
        std::process::id(),
        tag,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock is sane")
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let db = dir.join("stdin.db");
    (dir, db)
}

/// `drover send …` with the given stdin, drained to the end.
fn send(
    db: &std::path::Path,
    stdin_body: &str,
    payload_arg: Option<&str>,
) -> (Option<i32>, String, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_drover"));
    cmd.arg("--db")
        .arg(db)
        .arg("send")
        .arg("--to")
        .arg("local")
        .arg("--topic")
        .arg("t");
    if let Some(p) = payload_arg {
        cmd.arg("--payload").arg(p);
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn the drover binary");
    // Small body — fits the pipe buffer, the write cannot block.
    child
        .stdin
        .take()
        .expect("pipe the stdin")
        .write_all(stdin_body.as_bytes())
        .expect("write the stdin body");
    let output = child.wait_with_output().expect("the verb finishes");
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn inbox_full(db: &std::path::Path, handle: &str) -> (Option<i32>, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_drover"))
        .arg("--db")
        .arg(db)
        .arg("inbox")
        .arg("--full")
        .arg(handle)
        .output()
        .expect("spawn the drover binary");
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

/// The README's pipeline, for real: a multi-line body piped through `-`
/// lands in the store WHOLE — the spine carries the newlines — and the
/// `inbox --full` receipt reads it back verbatim (the id8 handle the
/// queue line prints is the reader's currency).
#[test]
fn a_dash_payload_reads_stdin_and_the_letter_rides_whole() {
    let (dir, db) = scratch_db("dash");
    let body = "first line of the diff\nsecond line\n\ntrailing chunk";
    let (code, out, err) = send(&db, body, Some("-"));
    assert_eq!(code, Some(0), "the piped letter queues: {err}");
    let handle = out
        .lines()
        .find_map(|l| l.strip_prefix("queued message "))
        .and_then(|l| l.split_whitespace().next())
        .map(str::to_string)
        .expect("the queue line speaks the id8 handle: {out:?}");
    let (code, full) = inbox_full(&db, &handle);
    assert_eq!(code, Some(0), "the handle resolves: {full}");
    assert!(
        full.contains(body),
        "the multi-line body arrives whole, not clipped or mangled: {full:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The doc-comment's other half: a MISSING `--payload` reads stdin too —
/// the README never says it, the verb does it (the natural `cat letter |
/// drover send --to local --topic t` shape).
#[test]
fn a_missing_payload_reads_stdin_too() {
    let (dir, db) = scratch_db("absent");
    let body = "piped with no --payload flag at all\nsecond line";
    let (code, out, err) = send(&db, body, None);
    assert_eq!(code, Some(0), "the flagless letter queues: {err}");
    let handle = out
        .lines()
        .find_map(|l| l.strip_prefix("queued message "))
        .and_then(|l| l.split_whitespace().next())
        .map(str::to_string)
        .expect("the queue line speaks the id8 handle: {out:?}");
    let (code, full) = inbox_full(&db, &handle);
    assert_eq!(code, Some(0));
    assert!(
        full.contains(body),
        "stdin arrived through the absent flag: {full:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// An EMPTY stdin is the honest refusal: the words speak (the same
/// sentence the blank explicit payload rides), the exit is the hard-error
/// class this grammar family rides (the arm's `--max-iter 0` behaves the
/// same), and NOTHING is queued — the next `inbox` answers `no messages`.
#[test]
fn an_empty_stdin_refuses_and_queues_nothing() {
    let (dir, db) = scratch_db("empty");
    let (code, out, err) = send(&db, "", Some("-"));
    assert_eq!(code, Some(1), "the empty stdin refuses: out={out:?}");
    assert!(
        err.contains("payload is empty"),
        "the refusal names its cause: {err:?}"
    );
    let output = Command::new(env!("CARGO_BIN_EXE_drover"))
        .arg("--db")
        .arg(&db)
        .arg("inbox")
        .output()
        .expect("spawn the drover binary");
    assert_eq!(output.status.code(), Some(0));
    let out = String::from_utf8_lossy(&output.stdout);
    assert!(
        out.contains("no messages"),
        "nothing was queued behind the refusal: {out:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// An EXPLICIT payload wins over piped stdin — the match arm takes the
/// flag verbatim and never touches stdin (a script that pipes context
/// AND passes `--payload 'go'` must not mail its pipe by accident).
#[test]
fn an_explicit_payload_beats_the_piped_stdin() {
    let (dir, db) = scratch_db("explicit");
    let (code, out, err) = send(&db, "FROM STDIN — must be ignored", Some("explicit text"));
    assert_eq!(code, Some(0), "the explicit letter queues: {err}");
    let handle = out
        .lines()
        .find_map(|l| l.strip_prefix("queued message "))
        .and_then(|l| l.split_whitespace().next())
        .map(str::to_string)
        .expect("the queue line speaks the id8 handle: {out:?}");
    let (code, full) = inbox_full(&db, &handle);
    assert_eq!(code, Some(0));
    assert!(
        full.contains("explicit text"),
        "the flag's text is the letter: {full:?}"
    );
    assert!(
        !full.contains("FROM STDIN"),
        "the pipe was never read: {full:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
