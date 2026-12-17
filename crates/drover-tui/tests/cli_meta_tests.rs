//! The meta surface is side-effect-free (the wave-1218 find, reproduced
//! live before the fix): `--help` used to route through the console
//! branch BEFORE clap parsed, and that branch's boot work created
//! `<data>/drover/` and `drover.log` — a "print and exit" path that wrote
//! to the disk (and would trim the owner's real log past 1 MB). Since the
//! wave-1219 reorder the PARSE happens first — nothing runs before clap —
//! so the meta exits are side-effect-free BY CONSTRUCTION; these tests
//! hold that contract with the REAL binary against a scratch XDG world:
//! help/version print their words, exit happy, and leave NOTHING behind.

use std::process::Command;

/// A throwaway XDG world per run — the assertion is about what the binary
/// CREATES in it.
fn scratch_xdg(tag: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "drover-meta-{}-{}-{}",
        std::process::id(),
        tag,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock is sane")
            .as_nanos()
    ));
    let data = dir.join("data");
    let cfg = dir.join("cfg");
    std::fs::create_dir_all(&data).expect("create scratch data dir");
    std::fs::create_dir_all(&cfg).expect("create scratch cfg dir");
    (data, cfg)
}

fn leftovers(root: &std::path::Path) -> usize {
    walkdir_count(root)
}

fn walkdir_count(dir: &std::path::Path) -> usize {
    let mut n = 0;
    let read = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => return 0,
    };
    for entry in read.flatten() {
        n += 1;
        if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            n += walkdir_count(&entry.path());
        }
    }
    n
}

fn meta_leaves_nothing(flag: &str, needle: &str) {
    let (data, cfg) = scratch_xdg(flag.trim_start_matches('-'));
    let output = Command::new(env!("CARGO_BIN_EXE_drover"))
        .arg(flag)
        .env("XDG_DATA_HOME", &data)
        .env("XDG_CONFIG_HOME", &cfg)
        .output()
        .expect("spawn the drover binary");
    assert_eq!(
        output.status.code(),
        Some(0),
        "{flag} exits happy; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let out = String::from_utf8_lossy(&output.stdout);
    assert!(
        out.contains(needle),
        "{flag} still speaks its words: {out:?}"
    );
    assert_eq!(
        leftovers(&data),
        0,
        "{flag} must not create anything under XDG_DATA_HOME"
    );
    assert_eq!(
        leftovers(&cfg),
        0,
        "{flag} must not create anything under XDG_CONFIG_HOME"
    );
    let _ = std::fs::remove_dir_all(data.parent().expect("scratch parent"));
}

/// Both spellings of help, both spellings of version: the words print, the
/// exit is 0, and the scratch world stays empty — no data dir, no log.
#[test]
fn the_meta_exits_print_and_leave_nothing_behind() {
    meta_leaves_nothing("--help", "Usage");
    meta_leaves_nothing("-h", "Usage");
    meta_leaves_nothing("--version", "drover");
    meta_leaves_nothing("-V", "drover");
}
