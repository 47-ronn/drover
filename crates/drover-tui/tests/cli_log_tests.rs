//! The log lands next to the store — for EVERY spelling of `--db` (the
//! wave-1219 root, reproduced live before the fix): the log path used to
//! be re-derived from RAW argv, and the argv scan only knew `--db X` — so
//! `drover --db=X …` sent the console's log to the DATA DEFAULT while F4
//! promised the store's dir. On the owner's machine a scratch-store
//! script verb trimmed and appended THE OWNER'S log. Since the parse
//! moved before the routing (nothing runs before clap), the path comes
//! from the parsed store — both spellings behave identically, and a verb
//! writes no log anywhere at all.
//!
//! These pins spawn the REAL binary against a scratch XDG world: the
//! default data dir must stay EMPTY (before the fix `--db=X` grew
//! `drover/drover.log` in exactly that world).

use std::process::Command;

fn scratch_data(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "drover-logpath-{}-{}-{}",
        std::process::id(),
        tag,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock is sane")
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).expect("create scratch data dir");
    dir
}

fn entries(dir: &std::path::Path) -> usize {
    std::fs::read_dir(dir).map(|r| r.count()).unwrap_or(0)
}

fn wait_in_scratch(prefix: &[String], tag: &str) {
    let data = scratch_data(tag);
    // The prefix carries the db in ITS OWN spelling: the equals form is
    // ONE argv word (`--db=/path`); the space form is the flag and the
    // path as two words — the two spellings clap takes.
    let output = Command::new(env!("CARGO_BIN_EXE_drover"))
        .args(prefix)
        .arg("wait")
        .arg("nope")
        .arg("--until")
        .arg("done")
        .arg("--timeout")
        .arg("1")
        .env("XDG_DATA_HOME", &data)
        .output()
        .expect("spawn the drover binary");
    assert_eq!(
        output.status.code(),
        Some(3),
        "the wait refuses on a nonexistent reference (the exit-code family); stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        entries(&data),
        0,
        "{tag}: the default data world must stay EMPTY — no log may land there"
    );
    let _ = std::fs::remove_dir_all(&data);
}

/// The equals form — the one the argv scan never knew (the defect): the
/// wait verb must not leave a log in the data default.
#[test]
fn the_equals_form_leaves_the_default_world_alone() {
    let db = std::env::temp_dir().join("drover-logpath-equals.db");
    wait_in_scratch(&[format!("--db={}", db.display())], "equals");
    let _ = std::fs::remove_file(&db);
}

/// The space form — the honest neighbour the scan always knew; both
/// spellings must behave identically.
#[test]
fn the_space_form_leaves_the_default_world_alone() {
    let db = std::env::temp_dir().join("drover-logpath-space.db");
    wait_in_scratch(&["--db".into(), db.display().to_string()], "space");
    let _ = std::fs::remove_file(&db);
}
