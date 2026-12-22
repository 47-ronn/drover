//! The documented words stay real (the wave-1341/1342 class): the
//! companion paragraph called the off-switch `--no-local`, but the real
//! flag is `--no-local-agent` — an operator copying the README hit clap's
//! "unexpected argument". The docs are hand-written prose beside a
//! hand-written surface; these tests pin them together. EVERY `--flag`,
//! `drover <verb>` and `DROVER_ENV` that README.md names — and every flag
//! and verb the AGENTS.md TEMPLATE names (the DSL self-description the
//! binary writes into config dirs) — must be a word the REAL binary
//! answers to (`--help` over the root and every subcommand). A rename in
//! clap now breaks the guard instead of rotting the docs silently.
//!
//! Like the pipe suite, this spawns the REAL binary (`CARGO_BIN_EXE_drover`)
//! — the contract is the process's help text, not a function's idea of it.

use std::collections::BTreeSet;
use std::process::Command;

use drover_core::declare::AGENTS_MD;

/// The `--word` tokens one line names: `--` followed by lowercase/dash
/// letters, taken whole (a bare `--` separator yields nothing; a leading
/// dash — a markdown table's `|---|` — is no flag word). Prose is
/// multibyte — the scan rides `find`, never byte offsets (the 738 law).
fn flag_tokens(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(pos) = line[from..].find("--") {
        let start = from + pos + 2;
        let word: String = line[start..]
            .chars()
            .take_while(|c| c.is_ascii_lowercase() || *c == '-')
            .collect();
        let takes = word.chars().next().is_some_and(|c| c.is_ascii_lowercase());
        if takes {
            out.push(word.clone());
        }
        let step = word
            .len()
            .max(line[start..].chars().next().map_or(1, |c| c.len_utf8()));
        from = start + step;
    }
    out
}

/// The `drover <word>` tokens a line names: the binary's name followed by
/// whitespace and a lowercase word — a command position. Prose reads as
/// words too ("the running drover also re-scans"), so the callers carry a
/// frozen English whitelist next to their scan.
fn verb_tokens(line: &str) -> Vec<String> {
    let lower = line.to_lowercase();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(pos) = lower[from..].find("drover ") {
        let at = from + pos;
        let start = at + 7;
        let word: String = lower[start..]
            .chars()
            .take_while(|c| c.is_ascii_lowercase())
            .collect();
        let prev_alpha = lower[..at]
            .chars()
            .last()
            .is_some_and(|c| c.is_alphabetic());
        if !word.is_empty() && !prev_alpha {
            out.push(word.clone());
        }
        let step = word
            .len()
            .max(lower[start..].chars().next().map_or(1, |c| c.len_utf8()));
        from = at + step;
    }
    out
}

/// The `DROVER_*` env names a line names.
fn env_tokens(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(pos) = line[from..].find("DROVER_") {
        let start = from + pos + 7;
        let word: String = line[start..]
            .chars()
            .take_while(|c| c.is_ascii_uppercase() || *c == '_')
            .collect();
        // A bare `DROVER_` (the README's `DROVER_*` glob) names no env.
        if !word.is_empty() {
            out.push(format!("DROVER_{word}"));
        }
        let step = word
            .len()
            .max(line[start..].chars().next().map_or(1, |c| c.len_utf8()));
        from = start + step;
    }
    out
}

/// The words the REAL binary answers to: the root help plus every
/// subcommand's help (the Commands: block is parsed from the binary
/// itself, so a new verb is swept without touching these tests).
fn real_words(bin: &str) -> (BTreeSet<String>, BTreeSet<String>, BTreeSet<String>) {
    let (mut flags, mut verbs, mut envs) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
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
                verbs.insert(word.to_string());
                subs.push(word.to_string());
            }
        }
        for tok in flag_tokens(line) {
            flags.insert(tok);
        }
        for tok in env_tokens(line) {
            envs.insert(tok);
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
    (flags, verbs, envs)
}

fn readme() -> String {
    std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../README.md"))
        .expect("README.md beside the workspace root")
}

/// Another tool's build line owns its own words (`cargo run --release`,
/// `cargo tauri android build --apk`): a line that says cargo/tauri/bun
/// is not drover's contract.
fn other_tool_line(line: &str) -> bool {
    line.contains("cargo") || line.contains("tauri") || line.contains("bun")
}

#[test]
fn every_flag_the_readme_names_is_real() {
    let bin = env!("CARGO_BIN_EXE_drover");
    let (real, _, _) = real_words(bin);
    assert!(
        real.contains("no-local-agent"),
        "the sweep itself must see the off-switch --no-local-agent"
    );
    let mut lies: Vec<String> = Vec::new();
    for (n, line) in readme().lines().enumerate() {
        for tok in flag_tokens(line) {
            if !real.contains(tok.as_str()) && !other_tool_line(line) {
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

/// The verbs prose names too ("the running drover also re-scans") — the
/// whitelist is frozen English, and a NEW word fails the test loudly so
/// the author either fixes a lie or visibly extends the whitelist.
#[test]
fn every_verb_the_readme_names_is_real() {
    let bin = env!("CARGO_BIN_EXE_drover");
    let (_, verbs, _) = real_words(bin);
    const PROSE: [&str; 9] = [
        "is", "tracks", "stops", "moves", "asks", "and", "also", "alone", "https",
    ];
    let mut lies: Vec<String> = Vec::new();
    for (n, line) in readme().lines().enumerate() {
        for tok in verb_tokens(line) {
            if !verbs.contains(tok.as_str())
                && !PROSE.contains(&tok.as_str())
                && !other_tool_line(line)
            {
                lies.push(format!(
                    "README line {}: drover {tok} is no verb of this binary",
                    n + 1
                ));
            }
        }
    }
    assert!(
        lies.is_empty(),
        "the README names verbs the binary does not have:\n{}",
        lies.join("\n")
    );
}

/// The env names the README names must be the env names the binary
/// documents (`[env: DROVER_X=]`) — a renamed variable would leave an
/// export that silently does nothing.
#[test]
fn every_env_the_readme_names_is_real() {
    let bin = env!("CARGO_BIN_EXE_drover");
    let (_, _, envs) = real_words(bin);
    assert!(
        envs.contains("DROVER_RELAY"),
        "the sweep must see DROVER_RELAY"
    );
    let mut lies: Vec<String> = Vec::new();
    for (n, line) in readme().lines().enumerate() {
        for tok in env_tokens(line) {
            if !envs.contains(tok.as_str()) {
                lies.push(format!(
                    "README line {}: {tok} is no env of this binary",
                    n + 1
                ));
            }
        }
    }
    assert!(
        lies.is_empty(),
        "the README names env vars the binary does not have:\n{}",
        lies.join("\n")
    );
}

/// The AGENTS.md TEMPLATE (the DSL self-description the binary writes into
/// config dirs — the surface drover's own AGENTS read) names flags and
/// verbs too; a rename would rot it silently on every machine where the
/// constant has not changed. Same sweep, in-binary surface. The prose
/// whitelist carries the template's own English ("drover boot picks it
/// up", "drover creates the directory").
#[test]
fn every_word_the_agents_md_template_names_is_real() {
    let bin = env!("CARGO_BIN_EXE_drover");
    let (flags, verbs, _) = real_words(bin);
    const PROSE: [&str; 5] = ["boot", "creates", "config", "loads", "also"];
    let mut lies: Vec<String> = Vec::new();
    for line in AGENTS_MD.lines() {
        for tok in flag_tokens(line) {
            if !flags.contains(tok.as_str()) && !other_tool_line(line) {
                lies.push(format!(
                    "AGENTS.md template: --{tok} is no flag of this binary"
                ));
            }
        }
        for tok in verb_tokens(line) {
            if !verbs.contains(tok.as_str()) && !PROSE.contains(&tok.as_str()) {
                lies.push(format!(
                    "AGENTS.md template: drover {tok} is no verb of this binary"
                ));
            }
        }
    }
    assert!(
        lies.is_empty(),
        "the AGENTS.md template names words the binary does not have:\n{}",
        lies.join("\n")
    );
}
