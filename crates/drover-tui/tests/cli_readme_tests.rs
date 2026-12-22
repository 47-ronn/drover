//! The README's flag words stay real (the wave-1341 class): the companion
//! paragraph called the off-switch `--no-local`, but the real flag is
//! `--no-local-agent` — an operator copying the README hit clap's
//! "unexpected argument". The README is hand-written prose beside a
//! hand-written flag surface; this suite pins them together: EVERY
//! `--word` the README names must be a flag the REAL binary answers to
//! (`--help` over the root and every subcommand), or prose about another
//! tool's build line (cargo/tauri own that line — `cargo run --release`,
//! `cargo tauri android build --apk`).
//!
//! Like the pipe suite, this spawns the REAL binary (`CARGO_BIN_EXE_drover`)
//! — the contract is the process's help text, not a function's idea of it.

use std::collections::BTreeSet;
use std::process::Command;

/// The `--word` tokens one line names: `--` followed by lowercase/dash
/// letters, taken whole (a bare `--` separator yields nothing).
fn flag_tokens(line: &str) -> Vec<String> {
    let bytes = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b'-' && bytes[i + 1] == b'-' {
            let start = i + 2;
            let mut end = start;
            while end < bytes.len() && (bytes[end].is_ascii_lowercase() || bytes[end] == b'-') {
                end += 1;
            }
            if end > start && bytes[start].is_ascii_lowercase() {
                out.push(line[start..end].to_string());
                i = end;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// The flags the REAL binary answers to: the root help plus every
/// subcommand's help (the Commands: block is parsed from the binary
/// itself, so a new verb is swept without touching this test).
fn real_flags(bin: &str) -> BTreeSet<String> {
    let mut flags = BTreeSet::new();
    let mut subs: Vec<String> = Vec::new();
    let out = Command::new(bin)
        .arg("--help")
        .output()
        .expect("root --help");
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let mut in_commands = false;
    for line in text.lines() {
        if line.trim() == "Commands:" {
            in_commands = true;
            continue;
        }
        if in_commands {
            let t = line.trim();
            if t.is_empty() {
                in_commands = false;
            } else if let Some(word) = t.split_whitespace().next() {
                subs.push(word.to_string());
            }
        }
        for tok in flag_tokens(line) {
            flags.insert(tok);
        }
    }
    for sub in subs {
        if let Ok(out) = Command::new(bin).args([sub.as_str(), "--help"]).output() {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                for tok in flag_tokens(line) {
                    flags.insert(tok);
                }
            }
        }
    }
    flags
}

#[test]
fn every_flag_the_readme_names_is_real() {
    let bin = env!("CARGO_BIN_EXE_drover");
    let real = real_flags(bin);
    assert!(
        real.contains("no-local-agent"),
        "the sweep itself must see the off-switch --no-local-agent"
    );
    let readme = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../README.md"))
        .expect("README.md beside the workspace root");
    let mut lies: Vec<String> = Vec::new();
    for (n, line) in readme.lines().enumerate() {
        for tok in flag_tokens(line) {
            let other_tool_line =
                line.contains("cargo") || line.contains("tauri") || line.contains("bun");
            if !real.contains(tok.as_str()) && !other_tool_line {
                lies.push(format!(
                    "README line {}: --{tok} is no flag of this binary",
                    n + 1
                ));
            }
        }
    }
    assert!(
        lies.is_empty(),
        "the README names flags the binary does not have:\n{}",
        lies.join("\n")
    );
}
