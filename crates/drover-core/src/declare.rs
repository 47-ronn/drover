//! Workflow definitions as files — Herdr's config-as-files + AGENTS.md.
//!
//! `~/.config/drover/workflows.d/*.toml` holds declarative workflow
//! definitions. On every start drover creates the directory, writes an
//! `AGENTS.md` into `~/.config/drover/` describing the DSL (so any agent — or
//! human — can read it and add workflows by editing files), and loads each
//! `*.toml` whose `name` is not yet in the store (idempotent per name).
//!
//! Files can be synced fleet-wide with remote-agent's own `sync_dir` — the
//! orchestrator's config is just files, editable by the same agents it
//! orchestrates.

use crate::store::Store;
use crate::workflow::wake_deadline;
use crate::workflow::{Join, SourceRef, VerifyStep, Workflow};
use anyhow::{Context, Result};
use serde::Deserialize;

/// `~/.config/drover/AGENTS.md` — the self-description of the workflow DSL.
pub const AGENTS_MD: &str = r#"# Drover — workflows as files

`~/.config/drover/workflows.d/*.toml` defines fleet workflows. Drover loads
every file on start; a file whose `name` already exists in the store is
skipped (idempotent — restart re-arms nothing that is already armed, and
never re-runs a finished name unless you rename it). A file that fails to
parse or violates the contract (an empty name/dst/prompt or an empty
verify command) is skipped too —
a warning lands in the log and the console boots without it.

## Schema

The schema is closed: an unknown key refuses the whole file — it is skipped
with a warning (the console's toast names it), so a stray `enabled = false`
never half-arms a workflow.

```toml
# ~/.config/drover/workflows.d/<anything>.toml
name     = "release-checks"            # required, unique — the load key
dst      = "web-1"                      # required: host that runs the follow-up
prompt   = "bump the version and commit" # required: the follow-up itself

join     = "all"                       # "all" (default): fire when EVERY source
                                      # is terminal; "any": fire on the FIRST
sources  = [{ agent = "web-1", task = "t1" }]  # or [[sources]] blocks (0+)
gate     = false                       # park at NEEDS YOU until a human approves
verify   = "cargo test --workspace"     # optional: shell command on dst (or
verify_on = "web-1"                    #   verify_on — verify_on alone refuses
                                       #   the file: add the verify command);
                                       #   exit 0 ends the workflow
                                       #   done, a failure re-dispatches up to
                                       #   max_iter, then ends exhausted
max_iter = 3                           # dispatch budget ≥ 1 (default 1)
wake_in  = 3600                        # optional: seconds after arming — fire
                                       #   even if the join is not met yet (a
                                       #   pure timer when no sources are set).
                                       #   The deadline escapes the JOIN, never
                                       #   the HUMAN: a gated workflow parked
                                       #   at NEEDS YOU holds past its wake
                                       #   deadline until approved
```

`[[sources]]` may be repeated:

```toml
[[sources]]
agent = "web-1"
task  = "t1"
[[sources]]
agent = "web-2"
task  = "t2"
```

## Endings

Every workflow ends in exactly one named ending:
`done`, `blocked` (an ALL source failed), `failed` (the destination
failed), `exhausted` (verify kept failing), `stalled` (no progress for 6 h —
a gated workflow never stalls, a human holds it), `cancelled`.
(`no-op` is reserved: the parser accepts it, no engine path ends with it
today.)

## Operating

```bash
drover arm --name checks --dst web-1 --prompt 'bump the version and commit' \
    [--gate] [--verify 'cargo test --workspace'] [--verify-on web-1] \
    [--src web-1:t1]... \
    [--join all|any] [--max-iter 3] [--wake-in 3600] [--from-file f.toml]
                                 # arm one from the command line — stored
                                 #   immediately, the running drover (console
                                 #   or headless daemon) picks it up;
                                 #   --from-file takes the TOML shape
                                 #   from the schema above, flags override it
drover list                      # states + notes
drover log <workflow-id|name>    # recorded events: every fire, verify, ending
drover log <task-id>             # a fired or resumed task's own log — a
                                 #   resumed dialog's task prints what the
                                 #   work actually said (the full output
                                 #   the end-line gist clips)
drover log <handle>              # the 8-char handle the journal lines and
                                 #   board cards speak (4+ chars; a unique
                                 #   prefix resolves, an ambiguous one
                                 #   refuses naming the rows — never guesses)
drover tasks                     # resumed tasks the engine tracks — live and
                                 #   ended, newest first (the fleet's running
                                 #   surface)
drover dump                      # everything as JSON (for scripts) — each
                                 #   row carries the holder arrow
drover send --to web-2 --topic review --payload '…'   # message a WORKING agent
drover inbox                     # the message conversation + replies
drover approve <id|name>         # release a gated workflow (or y in the console)
drover cancel <id|name>          # end one (or x in the console)
drover wait <id|name> --until needs_human [--timeout 600]   # BLOCK until the
                                 #   workflow reaches a state — the coordination
                                 #   verb for scripts: arm gated, wait for the
                                 #   park, then ask the human; states: armed |
                                 #   needs_human | fired | done | failed |
                                 #   cancelled | ended (any ending); timeout
                                 #   exits 3 with the state named; 0 = no deadline
drover send --to web-2 --topic patch --payload -   # `-` reads stdin (pipes welcome)
```

The console (`drover --room … --token …`) shows the board: every host, every
workflow, who holds the next step. NEEDS YOU is the loud red — and while the
relay link is down, `○ offline` joins it in the header.

## Conductor recipe (parallel delivery)

Split a spec across hosts, each in its own git worktree, then merge:

1. `drover send --to <planner> --topic spec --payload '<the spec + "split into
   N independent slices, reply JSON [{title, prompt}]">'` — read the slices
   from `drover inbox`.
2. For each slice, arm a workflow with `dst` = one host, `prompt` including
   `git worktree add …` + the slice prompt, `verify` = the tests.
3. Arm a final workflow whose `sources` are the slice follow-up tasks
   (`join = "all"`), `prompt` = merge the worktrees + open a PR.

Files here are plain TOML — edit freely, drop a new one in, and the next
drover start picks it up (the running drover ALSO re-scans the directory
every ~10 s — the console's tick, the headless daemon's engine tick — so a
dropped file arms without a restart; a broken file is skipped with a
boot/live toast, or in the daemon's log).
"#;

/// One TOML workflow definition (the on-disk shape; see [`AGENTS_MD`]).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Declared {
    pub name: String,
    pub dst: String,
    pub prompt: String,
    #[serde(default)]
    pub join: Option<String>,
    #[serde(default)]
    pub sources: Vec<DeclaredSource>,
    #[serde(default)]
    pub gate: bool,
    #[serde(default)]
    pub max_iter: Option<u32>,
    #[serde(default)]
    pub verify: Option<String>,
    #[serde(default)]
    pub verify_on: Option<String>,
    /// Seconds after arming — wake even if the join is not met.
    #[serde(default)]
    pub wake_in: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeclaredSource {
    pub agent: String,
    pub task: String,
}

impl Declared {
    /// Parse one definition from TOML text.
    pub fn from_toml(text: &str) -> Result<Self> {
        toml::from_str(text).context("workflow file")
    }

    /// Convert to a live `Workflow` (armed, fresh id, now-stamped).
    pub fn into_workflow(self) -> Result<Workflow> {
        let join = match self.join.as_deref() {
            None => Join::All,
            Some(s) => {
                Join::parse(s).with_context(|| format!("join must be all|any, got '{s}'"))?
            }
        };
        let verify = match (&self.verify, &self.verify_on) {
            (Some(command), host) => Some(VerifyStep {
                agent: host.clone().unwrap_or_else(|| self.dst.clone()),
                command: command.clone(),
            }),
            (None, Some(_)) => {
                return Err(anyhow::anyhow!(
                    "verify_on without verify — drop it or add verify"
                ))
            }
            (None, None) => None,
        };
        let now = crate::now_ms();
        // The budget is ≥ 1 everywhere (the form refuses 0 with words,
        // the CLI refuses it): a silent `.max(1)` armed a workflow
        // different from the one the file described — a broken file with
        // the reason is the loader's honest shape (143/146).
        let max_iter = match self.max_iter {
            None => 1u32,
            Some(0) => {
                return Err(anyhow::anyhow!(
                    "max_iter expects a number ≥ 1 — omit it for a single pass"
                ))
            }
            Some(n) => n,
        };
        Ok(Workflow {
            id: uuid::Uuid::new_v4().to_string(),
            name: self.name.clone(),
            sources: self
                .sources
                .into_iter()
                .map(|s| SourceRef {
                    agent: s.agent,
                    task: s.task,
                })
                .collect(),
            join,
            dst_agent: self.dst,
            prompt: self.prompt,
            verify,
            max_iterations: max_iter,
            require_gate: self.gate,
            state: "armed".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: now,
            state_changed_at: now,
            wake_at: self.wake_in.map(|s| wake_deadline(now, s)),
            fired_task_status: None,
        })
    }
}

/// Create `~/.config/drover/` + `workflows.d/`, write `AGENTS.md` if missing.
/// Returns the workflows directory.
pub fn ensure_config_dir(config_dir: &std::path::Path) -> Result<std::path::PathBuf> {
    let wf_dir = config_dir.join("workflows.d");
    std::fs::create_dir_all(&wf_dir).context("create drover config dir")?;
    let agents_md = config_dir.join("AGENTS.md");
    // The doc is GENERATED from the DSL constant — refresh it whenever the
    // constant differs from what is on disk. A stale contract lies to the
    // agents that read it (a hand edit is clobbered by design: the source
    // of truth is the code, and drift is how the lie starts).
    if std::fs::read_to_string(&agents_md).map_or(true, |s| s != AGENTS_MD) {
        std::fs::write(&agents_md, AGENTS_MD).context("write AGENTS.md")?;
    }
    Ok(wf_dir)
}

/// Load every `*.toml` in `dir` and insert those whose `name` is new.
/// Returns (armed, skipped-known count, BROKEN files with reasons) — the
/// idempotent skips are normal operation (quiet), a broken file is a
/// warning the OPERATOR should see (the console surfaces it as a boot
/// toast), never a failure (one bad file must not take the orchestrator
/// down).
pub fn load_declared(store: &Store, dir: &std::path::Path) -> Result<(usize, usize, Vec<String>)> {
    let mut armed = 0usize;
    let mut skipped = 0usize;
    let mut broken: Vec<String> = Vec::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return Ok((0, 0, Vec::new())), // no dir → nothing declared
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("toml") {
            continue;
        }
        let fname = path.file_name().map_or_else(
            || path.display().to_string(),
            |f| f.to_string_lossy().to_string(),
        );
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => {
                tracing::warn!("drover: skip {}: {e:#}", path.display());
                broken.push(format!("{fname}: {e:#}"));
                continue;
            }
        };
        let wf = match Declared::from_toml(&text).and_then(Declared::into_workflow) {
            Ok(w) => w,
            Err(e) => {
                // The CAUSE rides BOTH mouths in the chain form (`{e:#}`):
                // the log's warn AND the operator's toast. A parse refusal
                // that only says "workflow file" names the file but not the
                // reason — the operator would re-drop the same broken file
                // blind (the unknown key lives one chain level deeper; wave
                // 1299 live find: the toast said the bare context while the
                // log's chain carried "TOML parse error at line 4, column 1").
                tracing::warn!("drover: skip {}: {e:#}", path.display());
                broken.push(format!("{fname}: {e:#}"));
                continue;
            }
        };
        if store.find_by_name(&wf.name)?.is_some() {
            skipped += 1;
            continue;
        }
        // The spine is checked HERE with the same helper the boundary uses:
        // a parsable file with an empty contract (a hand edit: `dst = ""`)
        // is a skipped FILE with a warning, not a dead boot — one bad file
        // must not take the whole fleet console down.
        if let Err(e) = crate::workflow::validate_spine(&wf) {
            tracing::warn!("drover: skip {}: {e:#}", path.display());
            broken.push(format!("{fname}: {e:#}"));
            skipped += 1;
            continue;
        }
        store.insert(&wf).context("insert declared workflow")?;
        tracing::info!("drover: armed '{}' from {}", wf.name, path.display());
        armed += 1;
    }
    Ok((armed, skipped, broken))
}

/// One pass of the workflows.d re-scan from the ENGINE's tick — the headless
/// daemon's live reload (wave 1115). The console's tick owned the re-scan
/// since wave 199, but it lives in the UI loop: the always-on daemon (the
/// deployment the declarative files exist for) never picked a dropped file
/// up — a restart was the only loader. The engine now runs the same loader
/// every ~10 s when given the directory; `None` = the caller owns the scan
/// (the console's tick, whose toasts read their own result — the loop never
/// double-scans). The words ride the loader's own voice (`tracing::info` per
/// armed file, `tracing::warn` per broken one every scan — the 706 decision:
/// the repeated warn IS the log's proof the condition still lives), and the
/// arm lands in the store journal like any arm. Idempotent per name: a
/// steady directory costs one `read_dir`. Pure over (store, dir): a missing
/// directory is a quiet no-op.
pub fn rescan_declared(store: &Store, dir: &std::path::Path) -> usize {
    match load_declared(store, dir) {
        Ok((armed, _known, _broken)) => armed,
        Err(e) => {
            tracing::warn!("drover: workflows.d re-scan: {e}");
            0
        }
    }
}

#[cfg(test)]
mod tests {
    /// The AGENTS.md example is EXECUTED: both ```toml blocks are pulled
    /// out of the doc and run through the parser — the documentation
    /// cannot drift from the DSL (a doc change that breaks the parse
    /// fails here; a parser change that breaks the doc fails here too).
    #[test]
    fn the_headless_rescan_arms_a_dropped_file_and_is_idempotent() {
        // Wave 1115: the live re-scan hung on the console's tick only — the
        // always-on headless daemon never picked a dropped file up (a restart
        // was the only loader). The engine's tick now runs the same loader
        // through rescan_declared; the contract: a dropped file arms, a
        // second pass is a no-op (the idempotence the 10 s cadence leans
        // on), a broken file is skipped while the healthy one still arms,
        // and a missing directory is a quiet no-op.
        let dir = std::env::temp_dir().join(format!(
            "drover-rescan-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir).unwrap();
        // The store rides memory (the wave-1220 rule); the DIR is the
        // loader's subject — the tomls it scans must be real files.
        let store = Store::load(":memory:".into());
        std::fs::write(
            dir.join("gated.toml"),
            "name = \"hrescan\"\ndst = \"local\"\nprompt = \"declared\"\ngate = true\n",
        )
        .unwrap();
        assert_eq!(rescan_declared(&store, &dir), 1, "the dropped file arms");
        let wf = store
            .find_by_name("hrescan")
            .unwrap()
            .expect("the row is in the store");
        assert_eq!(wf.state, "armed", "a declared row arms");
        assert_eq!(
            rescan_declared(&store, &dir),
            0,
            "the second pass is a no-op (idempotent per name)"
        );
        // A broken file rides along without killing the pass (the spine's
        // own 143/146 contract: one bad file must not take the loader down).
        std::fs::write(dir.join("broken.toml"), "name = {{{{").unwrap();
        assert_eq!(
            rescan_declared(&store, &dir),
            0,
            "broken skipped, known skipped — nothing new arms"
        );
        // A missing directory is a quiet no-op, not an error.
        assert_eq!(rescan_declared(&store, &dir.join("nope")), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_agents_md_examples_parse() {
        let doc = AGENTS_MD;
        let mut blocks = Vec::new();
        let mut rest = doc;
        while let Some(i) = rest.find("```toml") {
            let body = &rest[i + 7..];
            let close = body.find("```").expect("an unterminated toml block");
            blocks.push(body[..close].to_string());
            rest = &body[close + 3..];
        }
        assert_eq!(blocks.len(), 2, "both examples are in the doc");
        // Block 1: the full schema — parses standalone, every field lands.
        let declared = Declared::from_toml(&blocks[0])
            .unwrap_or_else(|e| panic!("the schema example must parse: {e}"));
        assert_eq!(declared.name, "release-checks");
        assert_eq!(declared.dst, "web-1");
        assert!(!declared.gate);
        assert_eq!(declared.max_iter, Some(3));
        assert_eq!(declared.wake_in, Some(3600));
        let wf = declared
            .into_workflow()
            .unwrap_or_else(|e| panic!("the schema example must build: {e}"));
        assert!(!wf.prompt.is_empty());
        // Block 2: the [[sources]] FRAGMENT (no name/dst/prompt by design
        // — the doc says "may be repeated"): appended to the required
        // keys, it parses with BOTH sources.
        let fragment = format!(
            "name = \"frag\"\ndst = \"y\"\nprompt = \"p\"\n{}",
            blocks[1]
        );
        let declared = Declared::from_toml(&fragment)
            .unwrap_or_else(|e| panic!("the sources fragment must parse: {e}"));
        assert_eq!(
            declared.sources.len(),
            2,
            "the repeated [[sources]] blocks both land"
        );
        let wf = declared
            .into_workflow()
            .unwrap_or_else(|e| panic!("the fragment must build: {e}"));
        assert_eq!(wf.sources.len(), 2);
    }

    /// Wave 1024 (the 1000 sweep's rule on the agents' own file): the doc
    /// must speak the machine verbs an agent can act on — `drover arm` (the
    /// one-shot CLI arm, 706-era) and `drover log`'s TASK + handle legs
    /// (815/814-era: the journal hands out task ids and id8 handles; an
    /// agent reading only this file never learned it could read the task's
    /// full output). Words stale = verbs invisible to the audience the file
    /// exists for.
    #[test]
    fn the_agents_md_speaks_the_machine_verbs_the_agent_can_act() {
        let doc = AGENTS_MD;
        assert!(doc.contains("drover arm --name"), "the arm verb is spoken");
        assert!(
            doc.contains("--from-file"),
            "the file-shape arm rides the same verb"
        );
        assert!(
            doc.contains("drover log <task-id>"),
            "a task's own log is reachable from the doc"
        );
        assert!(
            doc.contains("8-char handle"),
            "the board/journal currency is named"
        );
        assert!(
            doc.contains("refuses naming the rows"),
            "the ambiguity contract is the honest one (never guesses)"
        );
        assert!(
            doc.contains("dispatch budget ≥ 1"),
            "the budget's floor is spoken to the agents reading the DSL"
        );
        // And the OLD legs stay spoken (no regression to a shorter promise).
        assert!(doc.contains("drover log <workflow-id|name>"));
    }

    use super::*;

    const TOML_FULL: &str = r#"
name = "release-checks"
dst = "web-1"
prompt = "bump the version and commit"
join = "any"
gate = true
max_iter = 3
verify = "cargo test --workspace"
verify_on = "web-2"
wake_in = 3600

[[sources]]
agent = "web-1"
task = "t1"
[[sources]]
agent = "web-2"
task = "t2"
"#;

    #[test]
    fn parses_and_converts_full_definition() {
        let d = Declared::from_toml(TOML_FULL).unwrap();
        let wf = d.into_workflow().unwrap();
        assert_eq!(wf.name, "release-checks");
        assert_eq!(wf.dst_agent, "web-1");
        assert_eq!(wf.join, Join::Any);
        assert!(wf.require_gate);
        assert_eq!(wf.max_iterations, 3);
        assert_eq!(wf.sources.len(), 2);
        assert_eq!(wf.verify.as_ref().unwrap().agent, "web-2");
        assert_eq!(
            wf.verify.as_ref().unwrap().command,
            "cargo test --workspace"
        );
        assert!(
            wf.wake_at.is_some(),
            "wake_in converts to an absolute deadline"
        );
        assert_eq!(wf.state, "armed");
    }

    #[test]
    fn minimal_definition_defaults_to_all_join_no_gate() {
        let d = Declared::from_toml("name = \"x\"\ndst = \"a\"\nprompt = \"go\"\n").unwrap();
        let wf = d.into_workflow().unwrap();
        assert_eq!(wf.join, Join::All);
        assert!(!wf.require_gate);
        assert_eq!(wf.max_iterations, 1);
        assert!(wf.verify.is_none());
        assert!(wf.sources.is_empty());
        assert!(wf.wake_at.is_none());
    }

    #[test]
    fn unknown_field_or_missing_required_is_rejected() {
        assert!(
            Declared::from_toml("name = \"x\"\ndst = \"a\"\n").is_err(),
            "no prompt"
        );
        let err = Declared::from_toml("name = \"x\"\ndst = \"a\"\nprompt = \"go\"\nbogus = 1\n")
            .expect_err("deny_unknown_fields");
        // The skip-warning's alternate chain carries the reason (`{e:#}` in
        // the loader): the operator reads WHICH key refused, not just
        // "workflow file".
        assert!(
            format!("{err:#}").contains("unknown field"),
            "the chain names the refusing key: {err:#}"
        );
    }

    #[test]
    fn load_is_idempotent_per_name() {
        let dir = std::env::temp_dir().join(format!(
            "drover-decl-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.toml"), TOML_FULL).unwrap();
        let store = crate::Store::load(":memory:".into());

        let (armed, skipped, broken) = load_declared(&store, &dir).unwrap();
        assert_eq!((armed, skipped), (1, 0));
        assert!(broken.is_empty(), "a good file breaks nothing");
        // Second load: same name → skipped, never re-armed.
        let (armed, skipped, broken) = load_declared(&store, &dir).unwrap();
        assert_eq!((armed, skipped), (0, 1));
        assert!(
            broken.is_empty(),
            "the idempotent skip is not a broken file"
        );
        assert_eq!(store.list().unwrap().len(), 1);
    }

    #[test]
    fn verify_on_without_verify_refuses_with_the_words_the_contract_speaks() {
        // AGENTS_MD promises this refusal in the schema comment — the pin
        // holds the words so the contract and the loader cannot drift.
        let err = Declared {
            name: "wk".into(),
            dst: "local".into(),
            prompt: "go".into(),
            join: None,
            sources: Vec::new(),
            gate: false,
            max_iter: None,
            verify: None,
            verify_on: Some("web-1".into()),
            wake_in: None,
        }
        .into_workflow()
        .expect_err("verify_on alone is a broken file");
        assert!(
            err.to_string().contains("verify_on without verify"),
            "the refusal names the row: {err}"
        );
    }
}

#[cfg(test)]
mod loader_tests {
    use super::*;

    /// The wave-146 contract: one hand-edited file with an empty spine
    /// (`dst = ""`) is a SKIPPED file with a warning — the boot survives,
    /// the good files still arm.
    #[test]
    fn load_declared_without_the_dir_declares_nothing() {
        // A fresh machine: no workflows.d yet — (0, 0, nothing broken),
        // never an error, never a boot failure.
        let dir = std::env::temp_dir().join(format!(
            "drover-no-dir-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let store = crate::Store::load(":memory:".into());
        let (armed, skipped, broken) =
            load_declared(&store, &dir.join("missing")).expect("no dir is not an error");
        assert_eq!((armed, skipped, broken.len()), (0, 0, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_declared_skips_an_empty_spine_and_arms_the_rest() {
        let dir = std::env::temp_dir().join(format!(
            "drover-declare-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let good = dir.join("good.toml");
        std::fs::write(
            &good,
            "name = \"loader-good\"\ndst = \"local\"\nprompt = \"p\"\n",
        )
        .unwrap();
        let bad = dir.join("broken.toml");
        std::fs::write(
            &bad,
            "name = \"loader-broken\"\ndst = \"\"\nprompt = \"p\"\n",
        )
        .unwrap();
        let store = crate::store::Store::load(":memory:".into());
        let (armed, skipped, broken) = load_declared(&store, &dir).expect("the boot survives");
        assert_eq!(armed, 1, "the good file armed");
        assert_eq!(skipped, 1, "the empty-spine file skipped");
        assert_eq!(
            broken,
            vec!["broken.toml: workflow dst is empty — the contract needs it".to_string()],
            "the operator-facing reason is returned"
        );
        assert!(
            store.get("loader-broken").unwrap().is_none(),
            "the zombie never reached the store"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The wave-1299 live find: a PARSE-broken file's operator-facing
    /// reason said the bare outer context ("workflow file") while the
    /// cause lived one chain level deeper — only the LOG's chain carried
    /// it ("unknown field", "TOML parse error at line 4"). The operator's
    /// mouth is the TOAST, not the log: the broken strings must speak the
    /// full chain (`{e:#}`), the same honesty the warn line always had.
    #[test]
    fn a_parse_broken_files_reason_carries_the_cause_not_the_bare_context() {
        let dir = std::env::temp_dir().join(format!(
            "drover-declare-cause-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("key.toml"),
            "name = \"k\"\ndst = \"local\"\nprompt = \"p\"\nenabled = false\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("syntax.toml"),
            "name = \"s\"\ndst = \"local\"\nprompt = \"p\"\nthis is not toml [[[\n",
        )
        .unwrap();
        let store = crate::store::Store::load(":memory:".into());
        let (armed, _skipped, broken) = load_declared(&store, &dir).expect("the boot survives");
        assert_eq!(armed, 0, "neither broken file armed");
        let key = broken
            .iter()
            .find(|b| b.starts_with("key.toml:"))
            .expect("the unknown-key file is broken");
        let syntax = broken
            .iter()
            .find(|b| b.starts_with("syntax.toml:"))
            .expect("the syntax-broken file is broken");
        assert!(
            key.contains("unknown field"),
            "the toast's chain names the refusing key: {key}"
        );
        assert!(
            syntax.contains("TOML parse error"),
            "the toast's chain names the parse error: {syntax}"
        );
        assert!(
            !key.trim_end().ends_with("workflow file"),
            "the bare outer context alone is the blindness the fix removes: {key}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The zero budget refuses in words (the 1122 parity find): the
    /// loader used to clamp `max_iter = 0` silently to 1 — the file
    /// armed a workflow different from the one it described. A broken
    /// file with the reason is the honest shape (143/146): the boot
    /// survives, the good neighbor arms.
    #[test]
    fn load_declared_skips_a_zero_budget_and_arms_the_rest() {
        let dir = std::env::temp_dir().join(format!(
            "drover-declare-m{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let good = dir.join("good.toml");
        std::fs::write(
            &good,
            "name = \"loader-mgood\"\ndst = \"local\"\nprompt = \"p\"\n",
        )
        .unwrap();
        let bad = dir.join("zero.toml");
        std::fs::write(
            &bad,
            "name = \"loader-mzero\"\ndst = \"local\"\nprompt = \"p\"\nmax_iter = 0\n",
        )
        .unwrap();
        let store = crate::store::Store::load(":memory:".into());
        let (armed, _skipped, broken) = load_declared(&store, &dir).expect("the boot survives");
        assert_eq!(armed, 1, "the good file armed");
        assert_eq!(
            broken,
            vec![
                "zero.toml: max_iter expects a number ≥ 1 — omit it for a single pass".to_string()
            ],
            "the operator-facing reason is returned"
        );
        assert!(
            store.get("loader-mzero").unwrap().is_none(),
            "the zero-budget zombie never reached the store"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_declared_skips_an_empty_verify_command() {
        // `verify = ""` is a present-but-empty verify step: it would run an
        // empty shell line, exit 0, "verified" — having verified nothing.
        // The boundary refuses (validate_spine), the loader reports the
        // file BROKEN with that reason and arms the good file next to it.
        let dir = std::env::temp_dir().join(format!(
            "drover-declare-v{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let good = dir.join("good.toml");
        std::fs::write(
            &good,
            "name = \"loader-vgood\"\ndst = \"local\"\nprompt = \"p\"\n",
        )
        .unwrap();
        let bad = dir.join("noverify.toml");
        std::fs::write(
            &bad,
            "name = \"loader-vbroken\"\ndst = \"local\"\nprompt = \"p\"\nverify = \"\"\n",
        )
        .unwrap();
        let store = crate::store::Store::load(":memory:".into());
        let (armed, _skipped, broken) = load_declared(&store, &dir).expect("the boot survives");
        assert_eq!(armed, 1, "the good file armed");
        assert_eq!(
            broken,
            vec![
                "noverify.toml: verify command is empty — say what to run or drop the verify step"
                    .to_string()
            ],
            "the operator-facing reason is returned"
        );
        assert!(
            store.get("loader-vbroken").unwrap().is_none(),
            "the empty-verify zombie never reached the store"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
