//! Models & provider keys manager — change what the fleet's agents run,
//! from drover, without opening a single one of them.
//!
//! The use case that shaped this: opencode on a host goes through `OpenRouter`;
//! the key rotates; you should not have to SSH in and run the CLI. Drover
//! *detects* which agent CLIs a host has (`command -v`), *reads* each one's
//! config/model/key state, and *writes* changes back — over the same
//! E2E-encrypted wire (Exec / `ReadFile` / `WriteFile`), from the TUI.
//!
//! Per-agent knowledge (paths and field shapes) lives here, kept deliberately
//! small and defensive — a missing config is an empty one, a broken file is
//! an error, never a guess:
//!
//! | kind     | model                                   | api key                                   |
//! |----------|-----------------------------------------|-------------------------------------------|
//! | claude   | `~/.claude/settings.json` `.model`      | `.env.ANTHROPIC_API_KEY`                  |
//! | opencode | `${XDG_CONFIG_HOME:-~/.config}/opencode/opencode.json` `.model` | `${XDG_DATA_HOME:-~/.local/share}/opencode/auth.json` `[provider].key` |
//! | codex    | `~/.codex/config.toml` `model`          | `~/.codex/auth.json` `OPENAI_API_KEY`     |
//! | gemini/qwen | detected, listed, not editable (their CLIs take model/key per run) |
//!
//! Keys never render in full: [`mask_key`] keeps a head + a tail so a human
//! can tell *which* key it is without the TUI (or a screenshot) leaking it.

use anyhow::{bail, Context, Result};
use remote_agents_shared::{Command, CommandResult};
use serde::{Deserialize, Serialize};

/// Anything that abstracts "run a wire command on a host" — the TUI funnels
/// commands through the engine's peer via the [`crate::engine::UiRequest`]
/// channel (blocking send + blocking reply) in production; tests use an
/// in-memory fake. Sync on purpose: the console thread owns no runtime.
pub trait Cmd {
    fn run(&self, agent: &str, cmd: Command) -> Result<CommandResult>;
}

/// Run a command through the UI request channel (the production `Cmd`).
pub struct ReqCmd<'a>(pub &'a tokio::sync::mpsc::Sender<crate::engine::UiRequest>);

/// How long a wired call waits for the engine's reply before failing.
/// A peer that never answers must NOT wedge the console thread (historical
/// bug: blocking `rx.blocking_recv()` → frozen UI / dead keyboard; §5
/// "send-only peer must fail fast"). The `accepts_commands` guard in `Ui`
/// already rejects send-only peers instantly; this bounds ACCEPTING peers
/// that stay silent.
pub const CMD_REPLY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

impl Cmd for ReqCmd<'_> {
    fn run(&self, agent: &str, cmd: Command) -> Result<CommandResult> {
        run_bounded(self.0, agent, cmd, CMD_REPLY_TIMEOUT)
    }
}

/// A [`Cmd`] with a custom reply bound — for the console's SYNC user verbs
/// (BACKLOG #15): a verb that opens a modal NOW (`K`'s provider list) takes
/// the short background budget instead of the full 30 s user-path bound, so
/// a silent host delays it by seconds, not half a minute. The long waits
/// belong to OFF-thread jobs (`Ui`'s drain channel), not the console.
pub struct BoundedCmd<'a>(
    pub &'a tokio::sync::mpsc::Sender<crate::engine::UiRequest>,
    pub std::time::Duration,
);

impl Cmd for BoundedCmd<'_> {
    fn run(&self, agent: &str, cmd: Command) -> Result<CommandResult> {
        run_bounded(self.0, agent, cmd, self.1)
    }
}

/// Run one wire command through the engine's request channel with a custom
/// reply bound. Background reads (the console's 1 Hz pane/screen peeks) use a
/// SHORT budget: a roster host that went silent (link alive, host gone) must
/// cost the caller one small bounded wait per call, not the full
/// [`CMD_REPLY_TIMEOUT`] serially per pane — the wave-21 console freeze.
pub fn run_bounded(
    req: &tokio::sync::mpsc::Sender<crate::engine::UiRequest>,
    agent: &str,
    cmd: Command,
    timeout: std::time::Duration,
) -> Result<CommandResult> {
    let (msg, rx) = crate::engine::UiRequest::cmd(agent, cmd);
    send_bounded(req, msg)?;
    recv_reply(rx, timeout)
}

/// The not-found words a LIVE peer speaks for a task it no longer keeps:
/// `<session>: no autonomous task '<id>'` (found live — wave 896, the
/// vanished-task hunt). A definitive not-found from an alive peer is a
/// wire FACT, not a wire failure — every TaskGet consumer reads it the
/// same way. Pure; one wire fact, one reader.
#[must_use]
pub fn task_get_not_found(text: &str, task_id: &str) -> bool {
    text.contains("no autonomous task") && text.contains(task_id)
}

/// The wire outcome of one TaskGet, judged the way the engine's probe
/// judges it ([`task_get_not_found`]): `Task` is the snapshot, `Ok` and
/// the live peer's not-found words are the honest `None` ("the host no
/// longer keeps this task"), everything else stays an error. The
/// transcript workers used to pass the Err straight through — a resume
/// transcript closed with "unexpected answer" while the store's receipt
/// (wave 771) sat ready: the receipt branch was dead on the real wire,
/// reachable only through the drain pins' synthetic `Ok(None)`. Pure.
pub fn task_get_outcome(
    res: Result<CommandResult>,
    task_id: &str,
) -> Result<Option<crate::remote_agents_shared::AutonomousTask>, String> {
    let out = match res {
        Ok(out) => out,
        Err(e) => {
            let text = e.to_string();
            if task_get_not_found(&text, task_id) {
                return Ok(None);
            }
            return Err(text);
        }
    };
    match out {
        CommandResult::Task { task } => Ok(Some(task)),
        CommandResult::Ok => Ok(None),
        other => Err(format!("transcript: unexpected answer {other:?}")),
    }
}

/// The async twin of [`run_bounded`] — for async callers (the web front's
/// pane poller; the 0.4 board actions next). The sync [`recv_bounded`]
/// blocks the calling thread ON PURPOSE (the console's event loop is sync
/// and off the runtime); the same call from async code starved the
/// runtime instead: the poller's 2-s block stalled the very task that
/// should have served the request — dispatch began the instant the block
/// ended, every tick (wave 658's invisible-panes bug). Async callers
/// await, never block.
pub async fn run_bounded_async(
    req: &tokio::sync::mpsc::Sender<crate::engine::UiRequest>,
    agent: &str,
    cmd: Command,
    timeout: std::time::Duration,
) -> Result<CommandResult> {
    let (msg, rx) = crate::engine::UiRequest::cmd(agent, cmd);
    send_bounded(req, msg)?;
    match tokio::time::timeout(timeout, rx).await {
        Ok(Ok(reply)) => reply.map_err(anyhow::Error::msg),
        Ok(Err(_lost)) => Err(anyhow::anyhow!("drover engine is gone (no reply)")),
        Err(_) => Err(anyhow::anyhow!(
            "no reply within {}ms — peer silent, call abandoned",
            timeout.as_millis()
        )),
    }
}

/// Put a [`crate::engine::UiRequest`] into the engine's channel WITHOUT ever
/// parking the caller (BACKLOG #16). The send side was the last unbounded
/// park: an engine stalled on a dead-but-rostered peer stops draining its
/// request queue, and once the queue fills, `blocking_send` parked the
/// console thread forever — dead screen, keys queueing behind it. A FULL
/// queue is itself the stalled-engine signal, so the honest answer is to
/// drop the call at the door and say so: the console stays live, the engine
/// does not inherit a backlog when it recovers, and background callers
/// (peeks) retry on their next tick anyway.
pub fn send_bounded(
    req: &tokio::sync::mpsc::Sender<crate::engine::UiRequest>,
    msg: crate::engine::UiRequest,
) -> Result<()> {
    match req.try_send(msg) {
        Ok(()) => Ok(()),
        Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => Err(anyhow::anyhow!(
            "engine busy (queue full — stalled on a wire call), command dropped"
        )),
        Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
            Err(anyhow::anyhow!("drover engine is gone"))
        }
    }
}

/// `Result<Reply, RecvError>` — `Reply` itself is `Result<CommandResult,
/// String>`; flatten all three outcomes, bounding the wait. tokio's oneshot
/// has no `blocking_recv_timeout`, so a detached helper thread forwards the
/// reply to a `std::sync::mpsc` channel with `recv_timeout`. On timeout the
/// helper is abandoned; it ends when the engine replies or drops the sender.
fn recv_reply(
    rx: tokio::sync::oneshot::Receiver<std::result::Result<CommandResult, String>>,
    timeout: std::time::Duration,
) -> Result<CommandResult> {
    recv_bounded(rx, timeout)?.map_err(anyhow::Error::msg)
}

/// Bounded wait for a oneshot reply from the engine (any payload — commands
/// and rescans alike). tokio's oneshot has no `blocking_recv_timeout`, so a
/// detached helper thread forwards the reply to a `std::sync::mpsc` channel
/// with `recv_timeout`. On timeout the helper is abandoned; it ends when the
/// engine replies or drops the sender.
pub fn recv_bounded<T: Send + 'static>(
    rx: tokio::sync::oneshot::Receiver<T>,
    timeout: std::time::Duration,
) -> Result<T> {
    let (tx, rx2) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(rx.blocking_recv());
    });
    match rx2.recv_timeout(timeout) {
        Ok(Ok(reply)) => Ok(reply),
        Ok(Err(_)) => Err(anyhow::anyhow!("drover engine is gone (no reply)")),
        Err(_) => Err(anyhow::anyhow!(
            "no reply within {}ms — peer silent, call abandoned",
            timeout.as_millis()
        )),
    }
}

/// The coding-agent CLIs we know how to configure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentKind {
    Claude,
    Opencode,
    Codex,
    Gemini,
    Qwen,
}

impl AgentKind {
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            AgentKind::Claude => "claude",
            AgentKind::Opencode => "opencode",
            AgentKind::Codex => "codex",
            AgentKind::Gemini => "gemini",
            AgentKind::Qwen => "qwen",
        }
    }
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "claude" => Some(AgentKind::Claude),
            "opencode" => Some(AgentKind::Opencode),
            "codex" => Some(AgentKind::Codex),
            "gemini" => Some(AgentKind::Gemini),
            "qwen" => Some(AgentKind::Qwen),
            _ => None,
        }
    }
    /// Whether drover can edit this kind's model/key on a host.
    #[must_use]
    pub fn editable(&self) -> bool {
        matches!(
            self,
            AgentKind::Claude | AgentKind::Opencode | AgentKind::Codex
        )
    }
}

/// One detection result: an installed CLI + the host user's home dir.
///
/// The roots carry the XDG resolution of the PEER's environment (the probe
/// echoes them): opencode reads/writes its config under the root its
/// process env names, which for a drover-launched companion is an isolated
/// dir — never the owner's `~/.config`. Empty roots (a detection fabricated
/// without a probe answer) mean "unknown — fall back to the home layout".
#[derive(Debug, Clone, PartialEq)]
pub struct Detected {
    pub kind: AgentKind,
    pub home: String,
    pub config_root: String,
    pub data_root: String,
}

/// A key value as shown to a human: never the full secret.
#[derive(Debug, Clone, PartialEq)]
pub struct Masked {
    pub present: bool,
    pub hint: String,
}

impl Masked {
    fn of(key: &str) -> Self {
        Masked {
            present: true,
            hint: mask_key(key),
        }
    }
    fn none() -> Self {
        Masked {
            present: false,
            hint: "(unset)".into(),
        }
    }
}

/// `sk-or-v1-abcdef1234` → `sk-or…1234` (head 6, tail 4, ellipsis between).
/// Short values collapse to a bare head; empty → "(unset)".
#[must_use]
pub fn mask_key(key: &str) -> String {
    let k = key.trim();
    if k.is_empty() {
        return "(unset)".into();
    }
    let chars: Vec<char> = k.chars().collect();
    if chars.len() <= 10 {
        return chars.iter().take(4).collect();
    }
    let head: String = chars.iter().take(6).collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}…{tail}")
}

/// Which provider slot the key editor targets. Opencode's `auth.json` is
/// keyed by provider id (`{"openrouter": {"key": …}}`); claude/codex have a
/// single slot each and ignore this.
pub const DEFAULT_KEY_PROVIDER: &str = "openrouter";

/// One exec that answers everything detection needs: `$HOME` plus which of
/// the known CLIs resolve. One round trip per host. The trailing `true` is
/// load-bearing: the for-loop would otherwise end with the exit status of
/// the LAST `command -v` (qwen on a host without it → exit 1 → a perfectly
/// good answer thrown away).
///
/// The XDG roots ride the SAME probe: opencode resolves its config the way
/// the peer's environment says (`${XDG_CONFIG_HOME:-$HOME/.config}`), and a
/// drover-launched companion deliberately pins XDG_CONFIG_HOME to an
/// isolated root — home alone would point the model read/write at the
/// OWNER's config, a file the companion never reads (found in wave 847).
const DETECT_CMD: &str = r#"printf 'home=%s\n' "$HOME"; printf 'config_root=%s\n' "${XDG_CONFIG_HOME:-$HOME/.config}"; printf 'data_root=%s\n' "${XDG_DATA_HOME:-$HOME/.local/share}"; for a in claude opencode codex gemini qwen; do command -v "$a" >/dev/null 2>&1 && printf 'has=%s\n' "$a"; done; true"#;

/// The detection probe itself — shared verbatim by the console's sync path
/// and the engine's async auto-scan, so they can never drift apart.
#[must_use]
pub fn detect_command() -> &'static str {
    DETECT_CMD
}

/// Parse a [`detect_command`] answer into detections. Pure — shared by the
/// console's sync `detect` and the engine's async auto-scan.
#[must_use]
pub fn parse_detect(stdout: &str) -> Vec<Detected> {
    let mut home = String::new();
    let mut config_root = String::new();
    let mut data_root = String::new();
    let mut kinds: Vec<AgentKind> = Vec::new();
    for line in stdout.lines() {
        if let Some(h) = line.strip_prefix("home=") {
            home = h.trim().to_string();
        } else if let Some(c) = line.strip_prefix("config_root=") {
            config_root = c.trim().to_string();
        } else if let Some(d) = line.strip_prefix("data_root=") {
            data_root = d.trim().to_string();
        } else if let Some(a) = line.strip_prefix("has=") {
            if let Some(kind) = AgentKind::parse(a.trim()) {
                kinds.push(kind);
            }
        }
    }
    const ORDER: [AgentKind; 5] = [
        AgentKind::Claude,
        AgentKind::Opencode,
        AgentKind::Codex,
        AgentKind::Gemini,
        AgentKind::Qwen,
    ];
    ORDER
        .iter()
        .filter(|k| kinds.contains(k))
        .map(|k| Detected {
            kind: *k,
            home: home.clone(),
            config_root: config_root.clone(),
            data_root: data_root.clone(),
        })
        .collect()
}

/// Detect the agent CLIs installed for a user on `agent`'s host.
/// The canonical order (claude → opencode → codex → gemini → qwen) is kept.
pub fn detect<C: Cmd>(cmd: &C, agent: &str) -> Result<Vec<Detected>> {
    let out = cmd
        .run(
            agent,
            Command::Exec {
                command: DETECT_CMD.into(),
                timeout_ms: Some(15_000),
                cwd: None,
            },
        )
        .with_context(|| format!("detect on {agent}"))?;
    let CommandResult::Exec {
        stdout, exit_code, ..
    } = out
    else {
        bail!("detect on {agent}: unexpected answer");
    };
    if exit_code != 0 {
        bail!("detect on {agent}: exit {exit_code}");
    }
    Ok(parse_detect(&stdout))
}

/// Config file paths per kind (absolute, under the detected `$HOME`).
#[derive(Debug, Clone, PartialEq)]
pub struct Paths {
    pub model_path: String,
    pub key_path: Option<String>,
}

impl Detected {
    #[must_use]
    pub fn paths(&self) -> Paths {
        let home = self.home.trim_end_matches('/');
        // opencode resolves its dirs the XDG way, so the roots the peer's
        // env names WIN; the home layout is the fallback (roots unknown —
        // a fabricated detection). Claude/codex honor no XDG root.
        let config_root = strip_slash(&self.config_root);
        let data_root = strip_slash(&self.data_root);
        let config = if config_root.is_empty() {
            format!("{home}/.config")
        } else {
            config_root
        };
        let data = if data_root.is_empty() {
            format!("{home}/.local/share")
        } else {
            data_root
        };
        match self.kind {
            AgentKind::Claude => Paths {
                model_path: format!("{home}/.claude/settings.json"),
                // the key lives in the same settings.json env block
                key_path: None,
            },
            AgentKind::Opencode => Paths {
                model_path: format!("{config}/opencode/opencode.json"),
                key_path: Some(format!("{data}/opencode/auth.json")),
            },
            AgentKind::Codex => Paths {
                model_path: format!("{home}/.codex/config.toml"),
                key_path: Some(format!("{home}/.codex/auth.json")),
            },
            AgentKind::Gemini | AgentKind::Qwen => Paths {
                model_path: String::new(),
                key_path: None,
            },
        }
    }
}

/// A path root without a trailing slash (the XDG vars may carry one).
fn strip_slash(p: &str) -> String {
    p.trim().trim_end_matches('/').to_string()
}

/// What a host's config says about one detected agent: current model and the
/// (masked) key. Read-only; never returns the key itself.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelStatus {
    pub kind: AgentKind,
    pub model: Option<String>,
    pub key: Masked,
}

/// The FILE a key write touches for this CLI — the form's word for what
/// `⏎ writes:` means (wave 1031, found the hard way: the key form said
/// WHAT it writes but never WHERE, and the local companion shares
/// `XDG_DATA_HOME` with the operator by design — the login-survival
/// invariant — so the write landed in the operator's own `auth.json`
/// while the frame said only "writes:"). Opencode/codex keep keys in
/// their auth.json; claude keeps the env block in its settings.json.
/// `None` = this kind takes no key write (never offered a key form).
pub fn write_target(d: &Detected) -> Option<String> {
    let paths = d.paths();
    match d.kind {
        AgentKind::Opencode | AgentKind::Codex => paths.key_path,
        AgentKind::Claude => Some(paths.model_path),
        AgentKind::Gemini | AgentKind::Qwen => None,
    }
}

/// The FILE a model write touches for this CLI — the model hands' word for
/// what `⏎ writes:` means (the 1031 family's second half: the key form
/// named its file after the incident, the model hands still said only
/// "writes the config"). The asymmetry that incident taught is real HERE:
/// the companion keeps its CONFIG isolated (XDG_CONFIG_HOME in its private
/// dir) while the KEY rides the shared data root — the same "set a model"
/// on local lands in the isolate, and only the path in the frame shows it.
/// `None` = this kind keeps no model file (non-editable kinds never open
/// a form, so the None never reaches a frame).
pub fn config_target(d: &Detected) -> Option<String> {
    let p = d.paths().model_path;
    if p.is_empty() {
        None
    } else {
        Some(p)
    }
}

/// The models a host's CLI offers (live `opencode models` / nothing for the
/// rest — their CLIs don't list). `provider/model` lines, as printed.
pub fn list_models<C: Cmd>(cmd: &C, agent: &str, d: &Detected) -> Result<Vec<String>> {
    if d.kind != AgentKind::Opencode {
        // claude/codex/gemini/qwen CLIs have no portable "list models".
        return Ok(Vec::new());
    }
    let out = cmd.run(
        agent,
        Command::Exec {
            command: "opencode models 2>/dev/null".into(),
            timeout_ms: Some(30_000),
            cwd: None,
        },
    )?;
    let CommandResult::Exec {
        stdout, exit_code, ..
    } = out
    else {
        bail!("opencode models: unexpected answer");
    };
    if exit_code != 0 {
        return Ok(Vec::new());
    }
    Ok(stdout
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && l.contains('/'))
        .map(str::to_string)
        .collect())
}

/// The auth slots a host's opencode has configured (auth.json keys) — the
/// providers a key can be set for / switched between.
pub fn list_providers<C: Cmd>(cmd: &C, agent: &str, d: &Detected) -> Result<Vec<String>> {
    if d.kind != AgentKind::Opencode {
        return Ok(Vec::new());
    }
    let Some(p) = d.paths().key_path else {
        return Ok(Vec::new());
    };
    let doc = read_json_opt(cmd, agent, &p)?;
    let mut names: Vec<String> = doc
        .as_object()
        .map(|o| o.keys().cloned().collect())
        .unwrap_or_default();
    names.sort();
    Ok(names)
}

/// One auth slot with the word the app's provider catalog needs: does the
/// slot HOLD a key (signed in) or is it an empty shell? A slot without a
/// key is not a signed-in provider — the catalog must not claim it.
#[derive(Debug, Clone, PartialEq)]
pub struct ProviderAuth {
    pub provider: String,
    pub has_key: bool,
}

/// [`list_providers`] with the sign-in word per slot — same single auth.json
/// read, sorted by provider name. The desktop app's provider catalog speaks
/// this per host ("openrouter@kkk: signed in"); the empty-key slot stays a
/// slot, never an `authenticated` claim.
pub fn providers_status<C: Cmd>(cmd: &C, agent: &str, d: &Detected) -> Result<Vec<ProviderAuth>> {
    if d.kind != AgentKind::Opencode {
        return Ok(Vec::new());
    }
    let Some(p) = d.paths().key_path else {
        return Ok(Vec::new());
    };
    let doc = read_json_opt(cmd, agent, &p)?;
    let mut rows: Vec<ProviderAuth> = doc
        .as_object()
        .map(|o| {
            o.iter()
                .map(|(name, slot)| ProviderAuth {
                    provider: name.clone(),
                    has_key: slot
                        .get("key")
                        .and_then(|v| v.as_str())
                        .is_some_and(|k| !k.trim().is_empty()),
                })
                .collect()
        })
        .unwrap_or_default();
    rows.sort_by(|a, b| a.provider.cmp(&b.provider));
    Ok(rows)
}

/// Read one agent's model + key state from its host (key masked).
pub fn inspect<C: Cmd>(cmd: &C, agent: &str, d: &Detected) -> Result<ModelStatus> {
    let kind = d.kind;
    if !kind.editable() {
        // gemini/qwen: presence only — their CLIs take model/keys per run.
        return Ok(ModelStatus {
            kind,
            model: None,
            key: Masked::none(),
        });
    }
    let paths = d.paths();
    let (model, key) = match kind {
        AgentKind::Claude => {
            // settings.json may not exist yet (fresh host) → empty doc.
            let model_doc = read_json_opt(cmd, agent, &paths.model_path)?;
            let model = model_doc
                .get("model")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let key = model_doc
                .pointer("/env/ANTHROPIC_API_KEY")
                .and_then(|v| v.as_str())
                .map_or_else(Masked::none, Masked::of);
            (model, key)
        }
        AgentKind::Opencode => {
            // config may be absent (fresh host); auth.json absent → no key.
            let model_doc = read_json_opt(cmd, agent, &paths.model_path)?;
            let model = model_doc
                .get("model")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            // The key mouth obeys the same law as the model mouth (1305 at
            // the TOML mouth): a broken auth.json SPEAKS — its parse word
            // rides the chain to the picker's err toast — never a silent
            // none pretending the parse never failed while set_key refuses
            // on the very same read. A MISSING auth.json stays the honest
            // none (read_json_opt's empty doc).
            let key = match paths.key_path.as_deref() {
                Some(p) => {
                    let doc = read_json_opt(cmd, agent, p)?;
                    doc.get(DEFAULT_KEY_PROVIDER)
                        .and_then(|v| v.get("key"))
                        .and_then(|v| v.as_str())
                        .map_or_else(Masked::none, Masked::of)
                }
                None => Masked::none(),
            };
            (model, key)
        }
        AgentKind::Codex => {
            // codex config is TOML; model is the top-level `model` string.
            // The 1304 law at the TOML mouth: a broken file SPEAKS (the
            // parse word rides the chain to the picker's err toast), a
            // missing one is the honest empty — never a silent "no model"
            // pretending a parse never failed.
            let doc = read_toml_opt(cmd, agent, &paths.model_path)?;
            let model = doc
                .get("model")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            // Same law as the opencode leg above: a broken codex auth.json
            // speaks its parse word, a missing one is the honest none.
            let key = match paths.key_path.as_deref() {
                Some(p) => {
                    let doc = read_json_opt(cmd, agent, p)?;
                    doc.get("OPENAI_API_KEY")
                        .and_then(|v| v.as_str())
                        .map_or_else(Masked::none, Masked::of)
                }
                None => Masked::none(),
            };
            (model, key)
        }
        AgentKind::Gemini | AgentKind::Qwen => (None, Masked::none()),
    };
    Ok(ModelStatus { kind, model, key })
}

/// Change the model an agent runs. Writes the host's config file back
/// (requires edit/bypass mode — the local drover agent is bypass by design;
/// remote hosts are whatever their operator set; the error says so).
pub fn set_model<C: Cmd>(cmd: &C, agent: &str, d: &Detected, model: &str) -> Result<()> {
    if !d.kind.editable() {
        bail!(
            "{} config is not editable from drover (detected only)",
            d.kind.as_str()
        );
    }
    let model = model.trim();
    if model.is_empty() {
        bail!("model must not be empty");
    }
    let paths = d.paths();
    match d.kind {
        AgentKind::Claude | AgentKind::Opencode => {
            let mut doc = read_json_opt(cmd, agent, &paths.model_path)?;
            if let Some(obj) = doc.as_object_mut() {
                obj.insert("model".into(), model.into());
            }
            write_json(cmd, agent, &paths.model_path, &doc)
        }
        AgentKind::Codex => {
            // The read REFUSES on a broken (or transport-failed) config:
            // rebuilding from a synthetic empty table would replace the
            // operator's whole config.toml with a single `model` line —
            // a silent destruction dressed as success. A missing file is
            // the fresh-host contract: callers create the config on write
            // (the JSON legs behave exactly this way).
            let mut val = read_toml_opt(cmd, agent, &paths.model_path)?;
            if let toml::Value::Table(t) = &mut val {
                t.insert("model".into(), toml::Value::String(model.into()));
            }
            let out = toml::to_string(&val).context("serialize codex config")?;
            write_text(cmd, agent, &paths.model_path, &out)
        }
        AgentKind::Gemini | AgentKind::Qwen => bail!("not editable"),
    }
}

/// Set the provider API key. `provider` keys the opencode auth.json slot
/// ("openrouter", …); claude/codex have a single slot and ignore it.
pub fn set_key<C: Cmd>(
    cmd: &C,
    agent: &str,
    d: &Detected,
    key: &str,
    provider: &str,
) -> Result<()> {
    if !d.kind.editable() {
        bail!("{} keys are not editable from drover", d.kind.as_str());
    }
    let key = key.trim();
    if key.is_empty() {
        bail!("key must not be empty");
    }
    let paths = d.paths();
    match d.kind {
        AgentKind::Claude => {
            let mut doc = read_json_opt(cmd, agent, &paths.model_path)?;
            // settings.json `env` object → ANTHROPIC_API_KEY (Claude Code reads
            // provider env from settings; BASE_URL rides untouched).
            if !doc.get("env").is_some_and(serde_json::Value::is_object) {
                if let Some(obj) = doc.as_object_mut() {
                    obj.insert("env".into(), serde_json::json!({}));
                }
            }
            if let Some(env) = doc.get_mut("env").and_then(|v| v.as_object_mut()) {
                env.insert("ANTHROPIC_API_KEY".into(), key.into());
            }
            write_json(cmd, agent, &paths.model_path, &doc)
        }
        AgentKind::Opencode => {
            let p = paths
                .key_path
                .clone()
                .context("opencode auth path missing (internal error)")?;
            let mut doc = read_json_opt(cmd, agent, &p)?;
            if !doc.get(provider).is_some_and(serde_json::Value::is_object) {
                if let Some(obj) = doc.as_object_mut() {
                    obj.insert(provider.into(), serde_json::json!({}));
                }
            }
            if let Some(slot) = doc.get_mut(provider) {
                if let Some(obj) = slot.as_object_mut() {
                    obj.insert("key".into(), key.into());
                }
            }
            write_json(cmd, agent, &p, &doc)
        }
        AgentKind::Codex => {
            let p = paths
                .key_path
                .clone()
                .context("codex auth path missing (internal error)")?;
            let mut doc = read_json_opt(cmd, agent, &p)?;
            if let Some(obj) = doc.as_object_mut() {
                obj.insert("OPENAI_API_KEY".into(), key.into());
            }
            write_json(cmd, agent, &p, &doc)
        }
        AgentKind::Gemini | AgentKind::Qwen => bail!("not editable"),
    }
}

// === file I/O over the wire ==============================================

fn read_text<C: Cmd>(cmd: &C, agent: &str, path: &str) -> Result<String> {
    if path.is_empty() {
        bail!("no config path for this agent");
    }
    let res = cmd.run(agent, Command::ReadFile { path: path.into() });
    // A transport-level failure (queue full, engine gone, no reply) is
    // already precise about WHO failed — gluing "read {path} on {agent}"
    // on top blames the host for a stalled engine (found live in wave 24:
    // the busy-drop toasted as "read /... on a1").
    let res = match res {
        Err(e) if is_transport_err(&e) => Err(e),
        res => res.with_context(|| format!("read {path} on {agent}")),
    };
    match res? {
        CommandResult::File { content, .. } => Ok(content),
        CommandResult::Ok => bail!("{path}: not found on {agent}"),
        other => bail!("read {path}: unexpected answer {other:?}"),
    }
}

/// Is this error about the CONSOLE→ENGINE leg (queue full / engine gone /
/// no reply within the bound)? Such errors are already honest about who
/// failed; host-path contexts must not be glued on top of them.
fn is_transport_err(e: &anyhow::Error) -> bool {
    let s = e.to_string();
    s.starts_with("engine busy")
        || s.starts_with("drover engine is gone")
        || s.starts_with("no reply within")
}

fn read_json<C: Cmd>(cmd: &C, agent: &str, path: &str) -> Result<serde_json::Value> {
    let text = read_text(cmd, agent, path)?;
    if text.trim().is_empty() {
        return Ok(serde_json::json!({}));
    }
    serde_json::from_str(&text).with_context(|| format!("{path} on {agent}: parse JSON"))
}

/// `read_json`, but a missing file is an EMPTY document (a fresh host has no
/// settings yet) — callers create the config on write. The "missing" check
/// walks the whole anyhow chain: the top context is `read … on …`, the
/// cause carries the actual "not found".
fn read_json_opt<C: Cmd>(cmd: &C, agent: &str, path: &str) -> Result<serde_json::Value> {
    read_json(cmd, agent, path).or_else(|e| {
        let missing = e
            .chain()
            .any(|c| c.to_string().contains("not found") || c.to_string().contains("No such file"));
        if missing {
            Ok(serde_json::json!({}))
        } else {
            Err(e)
        }
    })
}

/// `read_json`'s TOML twin: codex's config is a home dotdir TOML file, and
/// the same honesty applies — empty text is an empty document, a parse
/// failure carries the word (`{path} on {agent}: parse TOML`), a missing
/// file is the fresh host's empty table.
fn read_toml<C: Cmd>(cmd: &C, agent: &str, path: &str) -> Result<toml::Value> {
    let text = read_text(cmd, agent, path)?;
    if text.trim().is_empty() {
        return Ok(toml::Value::Table(Default::default()));
    }
    toml::from_str(&text).with_context(|| format!("{path} on {agent}: parse TOML"))
}

/// `read_toml`, but a missing file is an EMPTY table (codex may not have a
/// config yet) — callers create the config on write. The "missing" check
/// walks the whole anyhow chain, exactly like [`read_json_opt`].
fn read_toml_opt<C: Cmd>(cmd: &C, agent: &str, path: &str) -> Result<toml::Value> {
    read_toml(cmd, agent, path).or_else(|e| {
        let missing = e
            .chain()
            .any(|c| c.to_string().contains("not found") || c.to_string().contains("No such file"));
        if missing {
            Ok(toml::Value::Table(Default::default()))
        } else {
            Err(e)
        }
    })
}

/// The fresh-host contract: a config's parent directory may not exist yet
/// (a fresh companion has no `config/opencode/`), and the peer's WriteFile
/// does NOT create parents — the write died with "No such file or
/// directory (os error 2)" while the toast wore the whole honest chain
/// (found live, wave 1414: `m` on a fresh host refused every write). One
/// idempotent `mkdir -p` rides ahead of every write; model/key writes are
/// operator-initiated (rare, never a tick path), so the extra bounded call
/// costs nothing and an existing dir makes it a no-op.
fn ensure_parent_dir<C: Cmd>(cmd: &C, agent: &str, path: &str) -> Result<()> {
    let Some(dir) = std::path::Path::new(path).parent() else {
        return Ok(());
    };
    if dir.as_os_str().is_empty() {
        // A bare filename has nothing to prepare — the write speaks for
        // itself; the wire call would be spent for nothing.
        return Ok(());
    }
    let dir = dir.to_string_lossy();
    let out = cmd
        .run(
            agent,
            Command::Exec {
                command: format!("mkdir -p '{dir}'"),
                timeout_ms: Some(15_000),
                cwd: None,
            },
        )
        .with_context(|| format!("prepare config dir {dir} on {agent}"))?;
    let CommandResult::Exec {
        exit_code, stderr, ..
    } = out
    else {
        bail!("prepare config dir {dir} on {agent}: unexpected answer");
    };
    if exit_code != 0 {
        let why = stderr.trim();
        let why = if why.is_empty() {
            String::new()
        } else {
            format!(": {why}")
        };
        bail!("prepare config dir {dir} on {agent}: exit {exit_code}{why}");
    }
    Ok(())
}

fn write_text<C: Cmd>(cmd: &C, agent: &str, path: &str, content: &str) -> Result<()> {
    if path.is_empty() {
        bail!("no config path for this agent");
    }
    ensure_parent_dir(cmd, agent, path)?;
    cmd.run(
        agent,
        Command::WriteFile {
            path: path.into(),
            content: content.into(),
            create_backup: true,
        },
    )
    .map(|_| ())
    .with_context(|| {
        format!("write {path} on {agent} (plan mode blocks writes — set edit/bypass first)")
    })
}

fn write_json<C: Cmd>(cmd: &C, agent: &str, path: &str, doc: &serde_json::Value) -> Result<()> {
    let text = serde_json::to_string_pretty(doc).context("serialize config")?;
    write_text(cmd, agent, path, &text)
}

#[cfg(test)]
mod tests {
    use remote_agents_shared::{CommandResult, TaskStatus};

    /// The wave-901 live find: the REAL peer answers a missing TaskGet
    /// with an ERROR (`<session>: no autonomous task '<id>'` — the same
    /// words the engine's probe reads as Missing, wave 896). The
    /// transcript workers used to pass that Err straight through: the
    /// resume transcript closed with "unexpected answer" while the
    /// store's receipt (771) sat ready. The shared outcome reader must
    /// map the not-found words to the honest `None` at every consumer.
    #[test]
    fn a_missing_tasks_words_are_the_honest_none_not_a_wire_error() {
        let id = "f7cc9ad5-e86a-4a4c-8aeb-6d418b30913e";
        // The live peer's exact shape: session-prefixed, full id quoted.
        let miss = Err(anyhow::anyhow!(
            "a1b2c3d4-session: no autonomous task '{id}'"
        ));
        let got = super::task_get_outcome(miss, id);
        assert!(
            matches!(&got, Ok(None)),
            "the not-found words ARE the honest None: {got:?}"
        );
        // A different task's not-found is NOT ours — it stays an error.
        let other = Err(anyhow::anyhow!(
            "a1b2c3d4-session: no autonomous task 'deadbeef-0000'"
        ));
        let got = super::task_get_outcome(other, id);
        assert!(got.is_err(), "another task's miss is not ours: {got:?}");
        // An unrelated wire failure stays an error (unreachable is its
        // own honest state — the drain keeps a held snapshot on it).
        let got = super::task_get_outcome(Err(anyhow::anyhow!("peer silent")), id);
        assert!(got.is_err(), "a real wire failure stays an error: {got:?}");
        // The synthetic drains keep their contracts: a Task snapshot and
        // a bare Ok both stay what they were.
        let task = remote_agents_shared::AutonomousTask {
            id: id.into(),
            initiator: None,
            prompt: "p".into(),
            status: TaskStatus::Done,
            result: None,
            error: None,
            created_at: 0,
            started_at: None,
            finished_at: None,
            exit_code: Some(0),
        };
        let got = super::task_get_outcome(Ok(CommandResult::Task { task }), id);
        assert!(matches!(got, Ok(Some(_))), "a snapshot stays a snapshot");
        let got = super::task_get_outcome(Ok(CommandResult::Ok), id);
        assert!(matches!(got, Ok(None)), "a bare Ok stays None");
        // The words-reader itself: session prefix, exact id required.
        assert!(super::task_get_not_found(
            &format!("sess: no autonomous task '{id}'"),
            id
        ));
        assert!(!super::task_get_not_found("peer silent", id));
    }

    #[test]
    fn recv_reply_bounded_when_peer_is_silent() {
        // Engine accepted the request but never answers; sender stays alive.
        let (_tx, rx) = tokio::sync::oneshot::channel();
        let r = super::recv_reply(rx, std::time::Duration::from_millis(50));
        assert!(r.is_err(), "silent peer must not wedge forever");
        assert!(
            format!("{r:?}").contains("no reply"),
            "names the timeout, got {r:?}"
        );
    }

    #[test]
    fn recv_reply_engine_gone_when_sender_dropped() {
        let (tx, rx) = tokio::sync::oneshot::channel::<
            std::result::Result<remote_agents_shared::CommandResult, String>,
        >();
        drop(tx);
        let r = super::recv_reply(rx, std::time::Duration::from_secs(5));
        assert!(r.is_err(), "dropped sender = engine gone");
    }

    #[test]
    fn run_bounded_fails_fast_when_the_engine_stalls() {
        // A silent host: the engine TAKES the request but never replies (it
        // holds the oneshot alive). The call must come back within the bound,
        // not park for the full engine-side timeout — the wave-21 freeze class.
        let (tx, mut rx) = tokio::sync::mpsc::channel::<crate::engine::UiRequest>(1);
        let t0 = std::time::Instant::now();
        let res = super::run_bounded(
            &tx,
            "host",
            remote_agents_shared::Command::PaneList,
            std::time::Duration::from_millis(150),
        );
        let took = t0.elapsed();
        assert!(res.is_err(), "silent peer must not wedge the caller");
        assert!(
            format!("{res:?}").contains("no reply"),
            "names the timeout, got {res:?}"
        );
        assert!(
            took < std::time::Duration::from_secs(5),
            "returned in {took:?}, not the engine's 60 s wire timeout"
        );
        // The request itself WAS handed to the engine.
        assert!(rx.try_recv().is_ok(), "request reached the engine");
    }

    #[tokio::test]
    async fn run_bounded_async_awaits_instead_of_blocking_the_runtime() {
        // The async twin (wave 658): the sync recv_bounded blocked the
        // calling thread — from async code that starved the runtime, and
        // the engine task serving the request woke only when the block
        // ended. The awaited form must (a) still hand the request over,
        // (b) come back inside its bound, and (c) let the runtime RUN
        // while the bound elapses.
        let (tx, mut rx) = tokio::sync::mpsc::channel::<crate::engine::UiRequest>(1);
        // The engine: takes the request, holds the reply (a stalled peer).
        let holder = tokio::spawn(async move {
            if let Some(crate::engine::UiRequest::Cmd { reply, .. }) = rx.recv().await {
                tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                drop(reply);
            }
        });
        // A bystander task proves the runtime stays live while we wait.
        let (bystander_tx, bystander_rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            let _ = bystander_tx.send(());
        });
        let t0 = std::time::Instant::now();
        let res = super::run_bounded_async(
            &tx,
            "host",
            remote_agents_shared::Command::PaneList,
            std::time::Duration::from_millis(150),
        )
        .await;
        let took = t0.elapsed();
        assert!(res.is_err(), "silent peer must not wedge the caller");
        assert!(
            format!("{res:?}").contains("no reply"),
            "names the timeout, got {res:?}"
        );
        assert!(
            took < std::time::Duration::from_secs(5),
            "returned in {took:?}, not the engine's 60 s wire timeout"
        );
        // THE pin: the bystander ran DURING our bounded wait — the runtime
        // was never blocked. The window is scheduling-tolerant (a loaded
        // machine schedules the bystander late; the 2026-12-22 compile
        // storm blew the old 1 ms red) and still ≪ the 150 ms bound that
        // already elapsed.
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(100), bystander_rx)
                .await
                .is_ok(),
            "the runtime must keep running while a bounded wire call waits"
        );
        holder.abort();
    }

    #[test]
    fn run_bounded_drops_the_call_when_the_queue_is_full() {
        // BACKLOG #16: an engine stalled on a dead peer stops draining its
        // request queue; once the queue is full, the old `blocking_send`
        // parked the caller FOREVER (with it, the console thread). The
        // bounded send drops the call at the door instead — instantly, and
        // saying so.
        let (tx, mut rx) = tokio::sync::mpsc::channel::<crate::engine::UiRequest>(1);
        // Occupy the only slot with a request the "engine" took but never
        // answered.
        let (msg, _held) =
            crate::engine::UiRequest::cmd("host", remote_agents_shared::Command::PaneList);
        tx.try_send(msg).unwrap();
        let t0 = std::time::Instant::now();
        let res = super::run_bounded(
            &tx,
            "host",
            remote_agents_shared::Command::PaneList,
            std::time::Duration::from_secs(5),
        );
        let took = t0.elapsed();
        assert!(res.is_err(), "a full queue must not wedge the caller");
        assert!(
            format!("{res:?}").contains("busy"),
            "names the stalled engine, got {res:?}"
        );
        assert!(
            took < std::time::Duration::from_secs(3),
            "dropped at the door in {took:?}, not parked in the send"
        );
        // And the call was NOT queued behind the stall: the engine must not
        // inherit a backlog to grind through when it recovers.
        assert!(
            rx.try_recv().is_ok(),
            "the pre-filled request is still first"
        );
        assert!(rx.try_recv().is_err(), "the dropped call was never queued");
    }

    #[test]
    fn send_bounded_says_engine_gone_when_the_channel_is_closed() {
        let (tx, rx) = tokio::sync::mpsc::channel::<crate::engine::UiRequest>(1);
        drop(rx);
        let (msg, _r) =
            crate::engine::UiRequest::cmd("host", remote_agents_shared::Command::PaneList);
        let e = super::send_bounded(&tx, msg).unwrap_err();
        assert!(
            format!("{e}").contains("gone"),
            "names the dead engine, got {e}"
        );
    }

    #[test]
    fn read_text_does_not_disguise_transport_errors() {
        // Wave 24: a busy-drop used to resurface as "read /... on a1" —
        // blaming the host for a stalled engine. Transport-level errors
        // keep their own text; the host-path context is only for
        // host-side failures.
        struct TransportErr;
        impl super::Cmd for TransportErr {
            fn run(
                &self,
                _agent: &str,
                _cmd: remote_agents_shared::Command,
            ) -> Result<remote_agents_shared::CommandResult> {
                bail!("engine busy (queue full — stalled on a wire call), command dropped")
            }
        }
        let d = super::Detected {
            kind: super::AgentKind::Opencode,
            home: "/h".into(),
            config_root: String::new(),
            data_root: String::new(),
        };
        let e = super::inspect(&TransportErr, "a1", &d).unwrap_err();
        assert!(
            format!("{e}").starts_with("engine busy"),
            "the transport text survives unwrapped, got {e}"
        );
    }

    #[test]
    fn run_bounded_returns_the_reply_when_it_comes_in_time() {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<crate::engine::UiRequest>(1);
        let engine = std::thread::spawn(move || {
            while let Some(msg) = rx.blocking_recv() {
                if let crate::engine::UiRequest::Cmd { reply, .. } = msg {
                    let _ = reply.send(Ok(remote_agents_shared::CommandResult::PaneList {
                        panes: Vec::new(),
                    }));
                }
            }
        });
        let res = super::run_bounded(
            &tx,
            "host",
            remote_agents_shared::Command::PaneList,
            std::time::Duration::from_secs(2),
        );
        assert!(matches!(
            res,
            Ok(remote_agents_shared::CommandResult::PaneList { .. })
        ));
        drop(tx);
        engine.join().unwrap();
    }

    #[test]
    fn bounded_cmd_honors_its_own_short_bound() {
        // BACKLOG #15: a sync console verb (`K`'s provider list) runs through
        // BoundedCmd with the SHORT budget — a silent host (engine takes the
        // request, never replies) must cost it its own bound, not ReqCmd's
        // 30 s user path.
        let (tx, mut rx) = tokio::sync::mpsc::channel::<crate::engine::UiRequest>(1);
        let t0 = std::time::Instant::now();
        let res = super::BoundedCmd(&tx, std::time::Duration::from_millis(150))
            .run("host", remote_agents_shared::Command::PaneList);
        let took = t0.elapsed();
        assert!(res.is_err(), "silent peer must not wedge the caller");
        assert!(
            took < std::time::Duration::from_secs(5),
            "returned in {took:?}, not the 30 s user-path bound"
        );
        // The request itself WAS handed to the engine.
        assert!(rx.try_recv().is_ok(), "request reached the engine");
    }

    #[test]
    fn recv_reply_passes_through_results() {
        let (tx, rx) = tokio::sync::oneshot::channel();
        tx.send(Ok(remote_agents_shared::CommandResult::PaneList {
            panes: vec![],
        }))
        .unwrap();
        let r = super::recv_reply(rx, std::time::Duration::from_secs(5)).unwrap();
        assert!(matches!(
            r,
            remote_agents_shared::CommandResult::PaneList { .. }
        ));
        // A wire-level error string maps to an error.
        let (tx, rx) = tokio::sync::oneshot::channel();
        tx.send(Err("boom".to_string())).unwrap();
        assert!(super::recv_reply(rx, std::time::Duration::from_secs(5)).is_err());
    }

    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    /// In-memory host: path → content; exec answers a scripted blob.
    #[derive(Default)]
    struct Fake {
        files: RefCell<HashMap<String, String>>,
        detect_out: String,
        write_err: Option<String>,
        /// Every command the code under test rode, in order ("exec", "read",
        /// "write") with the shape's payload word — the order pins read it
        /// (the fresh-host mkdir rides AHEAD of the write, wave 1414).
        calls: RefCell<Vec<String>>,
    }

    impl Cmd for Fake {
        fn run(&self, _agent: &str, cmd: Command) -> Result<CommandResult> {
            match cmd {
                Command::Exec { command, .. } => {
                    self.calls.borrow_mut().push(format!("exec {command}"));
                    Ok(CommandResult::Exec {
                        stdout: self.detect_out.clone(),
                        stderr: String::new(),
                        exit_code: 0,
                        duration_ms: None,
                        timed_out: None,
                    })
                }
                Command::ReadFile { path } => {
                    self.calls.borrow_mut().push(format!("read {path}"));
                    self.files.borrow().get(&path).map_or_else(
                        || bail_mock_read(&path),
                        |c| {
                            Ok(CommandResult::File {
                                content: c.clone(),
                                size: c.len() as u64,
                            })
                        },
                    )
                }
                Command::WriteFile { path, content, .. } => {
                    self.calls.borrow_mut().push(format!("write {path}"));
                    if let Some(e) = &self.write_err {
                        bail!("{e}");
                    }
                    self.files.borrow_mut().insert(path, content);
                    Ok(CommandResult::Ok)
                }
                _ => bail!("unexpected command"),
            }
        }
    }

    /// A read of a missing file: matches the wire behavior (agent → error).
    fn bail_mock_read(path: &str) -> Result<CommandResult> {
        bail!("read {path}: not found")
    }

    fn detected(kind: AgentKind) -> Detected {
        Detected {
            kind,
            home: "/home/op".into(),
            config_root: String::new(),
            data_root: String::new(),
        }
    }

    /// The 1031 contract: the key form's `writes →` line rides THIS map —
    /// the file the write touches per kind. Opencode/codex keep keys in
    /// their auth.json; claude keeps the env block in settings.json; the
    /// non-editable kinds never open a key form (None). The live find
    /// behind it: the form said WHAT it writes and never WHERE, while the
    /// local companion shares XDG_DATA_HOME with the operator — the write
    /// landed in the operator's own auth.json.
    #[test]
    fn the_write_target_names_the_file_each_kind_writes() {
        assert_eq!(
            write_target(&detected(AgentKind::Opencode)).as_deref(),
            Some("/home/op/.local/share/opencode/auth.json"),
            "opencode's key rides its data-root auth.json"
        );
        // An explicit XDG data root wins over the home fallback (the
        // isolate case: the companion's own data root, not the home's).
        let isolated = Detected {
            kind: AgentKind::Opencode,
            home: "/home/op".into(),
            config_root: String::new(),
            data_root: "/tmp/isolated/share".into(),
        };
        assert_eq!(
            write_target(&isolated).as_deref(),
            Some("/tmp/isolated/share/opencode/auth.json"),
            "the peer's own data root is the write's address"
        );
        assert_eq!(
            write_target(&detected(AgentKind::Codex)).as_deref(),
            Some("/home/op/.codex/auth.json"),
            "codex's key rides its own auth.json"
        );
        assert_eq!(
            write_target(&detected(AgentKind::Claude)).as_deref(),
            Some("/home/op/.claude/settings.json"),
            "claude's env block rides settings.json (key_path is None there)"
        );
        assert!(
            write_target(&detected(AgentKind::Gemini)).is_none(),
            "a non-editable kind never opens a key form"
        );
    }

    /// The model hands' twin of the write_target pin (the 1031 family):
    /// the config a model write touches, per kind — and the isolate's
    /// config root wins over the home fallback (the companion's own
    /// config, never the home's, is the model write's address).
    #[test]
    fn the_config_target_names_the_file_a_model_write_touches() {
        assert_eq!(
            config_target(&detected(AgentKind::Opencode)).as_deref(),
            Some("/home/op/.config/opencode/opencode.json"),
            "opencode's model rides its config-root opencode.json"
        );
        // An explicit XDG config root wins over the home fallback (the
        // isolate case: the companion's own config root — where the
        // incident's model write actually landed).
        let isolated = Detected {
            kind: AgentKind::Opencode,
            home: "/home/op".into(),
            config_root: "/tmp/isolated/config".into(),
            data_root: String::new(),
        };
        assert_eq!(
            config_target(&isolated).as_deref(),
            Some("/tmp/isolated/config/opencode/opencode.json"),
            "the peer's own config root is the model write's address"
        );
        assert_eq!(
            config_target(&detected(AgentKind::Codex)).as_deref(),
            Some("/home/op/.codex/config.toml"),
            "codex's model rides its own config.toml"
        );
        assert_eq!(
            config_target(&detected(AgentKind::Claude)).as_deref(),
            Some("/home/op/.claude/settings.json"),
            "claude's model rides settings.json (the env block's file)"
        );
        assert!(
            config_target(&detected(AgentKind::Gemini)).is_none(),
            "a kind with no model file never shows a write target"
        );
    }

    #[test]
    fn detect_parses_home_and_kinds_in_canonical_order() {
        let f = Fake {
            detect_out: "home=/home/op\nhas=qwen\nhas=opencode\nhas=claude\n".into(),
            ..Default::default()
        };
        let d = detect(&f, "web-1").unwrap();
        let kinds: Vec<AgentKind> = d.iter().map(|x| x.kind).collect();
        assert_eq!(
            kinds,
            vec![AgentKind::Claude, AgentKind::Opencode, AgentKind::Qwen]
        );
        assert_eq!(d[0].home, "/home/op");
    }

    #[test]
    fn parse_detect_is_pure_and_keeps_canonical_order() {
        // The engine's async auto-scan parses the same probe output with this
        // pure fn — pinned so it can never drift from the sync path.
        let d = parse_detect("has=codex\nhome=/home/x\nhas=gemini\n");
        let kinds: Vec<AgentKind> = d.iter().map(|x| x.kind).collect();
        assert_eq!(kinds, vec![AgentKind::Codex, AgentKind::Gemini]);
        assert_eq!(d[0].home, "/home/x");
        // Noise (a CLI we don't know, an empty line) is ignored, not fatal.
        assert!(parse_detect("home=/h\nhas=cursor\n\n").is_empty());
        assert!(parse_detect("").is_empty());
    }

    #[test]
    fn detect_probe_always_exits_zero() {
        // The probe must not fail just because the LAST probed CLI (qwen)
        // is missing — that exit-1 masked every detection (the "none found"
        // hosts bug). Pin the trailing `true`.
        let end = detect_command().trim_end();
        assert!(end.ends_with("true"), "probe must end with `true`: {end}");
    }

    #[test]
    fn the_probe_echoes_the_roots_the_peer_env_names() {
        // The parse→paths chain is only as good as the probe: if the root
        // echo lines ever leave DETECT_CMD, every detection silently
        // degrades to the home layout and the companion's model config
        // resolution reverts to the owner's ~/.config — the wave-847 bug,
        // back without a sound. Driven through a REAL sh, the way the wire
        // runs it, with the env a drover companion carries.
        let out = std::process::Command::new("sh")
            .arg("-c")
            .arg(detect_command())
            .env("XDG_CONFIG_HOME", "/iso/config")
            .env("XDG_DATA_HOME", "/iso/share")
            .output()
            .expect("sh runs the probe");
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            stdout.contains("config_root=/iso/config\n"),
            "the probe echoes the config root the env names: {stdout:?}"
        );
        assert!(
            stdout.contains("data_root=/iso/share\n"),
            "the probe echoes the data root the env names: {stdout:?}"
        );
        // The full chain: whatever CLIs this machine has, each detection
        // carries the roots (an empty list here is legal — the machine may
        // have no CLI — but a detection with empty roots is not).
        for d in parse_detect(&stdout) {
            assert_eq!(
                d.config_root,
                "/iso/config",
                "{} rides the root",
                d.kind.as_str()
            );
            assert_eq!(d.data_root, "/iso/share");
        }
    }

    #[test]
    fn parse_detect_carries_the_xdg_roots_the_probe_resolved() {
        // Wave 847: the probe echoes the XDG roots of the PEER's env — the
        // companion's isolated config root must reach paths() untouched.
        let d = parse_detect(
            "home=/home/op\nconfig_root=/iso/config\ndata_root=/iso/share\nhas=opencode\n",
        );
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].config_root, "/iso/config");
        assert_eq!(d[0].data_root, "/iso/share");
        // A probe answer without root lines (only older logs could look so)
        // leaves them empty — paths() falls back to the home layout.
        let d = parse_detect("home=/home/op\nhas=opencode\n");
        assert_eq!(d[0].config_root, "");
        assert_eq!(d[0].data_root, "");
    }

    #[test]
    fn opencode_paths_resolve_under_the_roots_the_agent_runs_under() {
        // The whole point of the roots: a drover-launched companion pins
        // XDG_CONFIG_HOME to an isolated root — its model config lives
        // THERE, not in the owner's ~/.config (a write there would touch a
        // file the companion never reads).
        let d = Detected {
            kind: AgentKind::Opencode,
            home: "/home/op".into(),
            config_root: "/iso/config/".into(),
            data_root: "/iso/share".into(),
        };
        let p = d.paths();
        assert_eq!(p.model_path, "/iso/config/opencode/opencode.json");
        assert_eq!(p.key_path.as_deref(), Some("/iso/share/opencode/auth.json"));
    }

    #[test]
    fn opencode_paths_fall_back_to_the_home_layout_without_roots() {
        // Roots unknown (fabricated detection) = the classic home layout,
        // the pre-847 contract pinned.
        let d = detected(AgentKind::Opencode);
        let p = d.paths();
        assert_eq!(p.model_path, "/home/op/.config/opencode/opencode.json");
        assert_eq!(
            p.key_path.as_deref(),
            Some("/home/op/.local/share/opencode/auth.json")
        );
    }

    #[test]
    fn claude_and_codex_stay_home_based_even_with_roots_known() {
        // Only opencode resolves the XDG way; the roots must not leak into
        // kinds that never read them.
        let d = Detected {
            kind: AgentKind::Claude,
            home: "/home/op".into(),
            config_root: "/iso/config".into(),
            data_root: "/iso/share".into(),
        };
        assert_eq!(d.paths().model_path, "/home/op/.claude/settings.json");
        let d = Detected {
            kind: AgentKind::Codex,
            home: "/home/op".into(),
            config_root: "/iso/config".into(),
            data_root: "/iso/share".into(),
        };
        let p = d.paths();
        assert_eq!(p.model_path, "/home/op/.codex/config.toml");
        assert_eq!(p.key_path.as_deref(), Some("/home/op/.codex/auth.json"));
    }

    #[test]
    fn claude_model_and_key_roundtrip() {
        let f = Fake {
            detect_out: "home=/home/op\nhas=claude\n".into(),
            files: RefCell::new(HashMap::from([(
                "/home/op/.claude/settings.json".into(),
                r#"{"model":"sonnet","env":{"ANTHROPIC_BASE_URL":"https://x.y"}}"#.into(),
            )])),
            ..Default::default()
        };
        let d = detected(AgentKind::Claude);
        let st = inspect(&f, "local", &d).unwrap();
        assert_eq!(st.model.as_deref(), Some("sonnet"));
        assert!(!st.key.present, "no ANTHROPIC_API_KEY yet");

        set_model(&f, "local", &d, "opus-4").unwrap();
        set_key(&f, "local", &d, "sk-ant-api12-XYZ999", "ignored").unwrap();

        let raw = f.files.borrow()["/home/op/.claude/settings.json"].clone();
        let doc: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(doc["model"], "opus-4");
        assert_eq!(doc["env"]["ANTHROPIC_API_KEY"], "sk-ant-api12-XYZ999");
        // the pre-existing env field survived the round trip
        assert_eq!(doc["env"]["ANTHROPIC_BASE_URL"], "https://x.y");
    }

    #[test]
    fn opencode_openrouter_key_roundtrip() {
        let f = Fake {
            detect_out: "home=/home/op\nhas=opencode\n".into(),
            files: RefCell::new(HashMap::from([(
                "/home/op/.local/share/opencode/auth.json".into(),
                r#"{"anthropic":{"key":"sk-a"}}"#.into(),
            )])),
            ..Default::default()
        };
        let d = detected(AgentKind::Opencode);
        // model config missing → None; anthropic key seen but not under openrouter.
        let st = inspect(&f, "local", &d).unwrap();
        assert_eq!(st.model, None);
        assert!(!st.key.present);

        set_model(&f, "local", &d, "openrouter/anthropic/claude-4.5").unwrap();
        set_key(
            &f,
            "local",
            &d,
            "sk-or-v1-aaaaaabbbbbbcccc",
            DEFAULT_KEY_PROVIDER,
        )
        .unwrap();

        let cfg: serde_json::Value =
            serde_json::from_str(&f.files.borrow()["/home/op/.config/opencode/opencode.json"])
                .unwrap();
        assert_eq!(cfg["model"], "openrouter/anthropic/claude-4.5");
        let auth: serde_json::Value =
            serde_json::from_str(&f.files.borrow()["/home/op/.local/share/opencode/auth.json"])
                .unwrap();
        assert_eq!(
            auth[DEFAULT_KEY_PROVIDER]["key"],
            "sk-or-v1-aaaaaabbbbbbcccc"
        );
        // the pre-existing anthropic slot survived
        assert_eq!(auth["anthropic"]["key"], "sk-a");

        // and the masked hint shows head 6 + tail 4, never the middle
        let st = inspect(&f, "local", &d).unwrap();
        assert_eq!(st.key.hint, "sk-or-…cccc");
        assert!(st.key.hint.len() < 24, "the mask never shows the full key");
    }

    #[test]
    fn providers_status_says_which_slots_hold_keys() {
        let f = Fake {
            detect_out: "home=/home/op\nhas=opencode\n".into(),
            files: RefCell::new(HashMap::from([(
                "/home/op/.local/share/opencode/auth.json".into(),
                r#"{"openrouter":{"key":"sk-or-v1-aaaaaa"},
                    "anthropic":{"key":"  "},
                    "google":{"type":"oauth"},"zed":{"key":"zk-1"}}"#
                    .into(),
            )])),
            ..Default::default()
        };
        let d = detected(AgentKind::Opencode);
        let rows = providers_status(&f, "local", &d).unwrap();
        // sorted by provider name; the blank key is NOT a sign-in, the
        // oauth-shaped slot without a `key` field is not either.
        assert_eq!(
            rows,
            vec![
                ProviderAuth {
                    provider: "anthropic".into(),
                    has_key: false
                },
                ProviderAuth {
                    provider: "google".into(),
                    has_key: false
                },
                ProviderAuth {
                    provider: "openrouter".into(),
                    has_key: true
                },
                ProviderAuth {
                    provider: "zed".into(),
                    has_key: true
                },
            ]
        );
        // a non-opencode CLI has no auth slots at all
        assert!(providers_status(&f, "local", &detected(AgentKind::Codex))
            .unwrap()
            .is_empty());
        // missing auth.json (fresh host): an honest empty, not an error
        let fresh = Fake {
            detect_out: "home=/home/fresh\nhas=opencode\n".into(),
            ..Default::default()
        };
        assert!(
            providers_status(&fresh, "local", &detected(AgentKind::Opencode))
                .unwrap()
                .is_empty()
        );
    }

    /// The 1304 law at the TOML mouth: a broken codex config.toml SPEAKS —
    /// `inspect` carries the parse word (the picker's err mouth) instead of
    /// a silent "no model" — and the model WRITE refuses instead of
    /// rebuilding the file from a synthetic table (the old form replaced
    /// the operator's whole config with a single `model` line, silently).
    /// Red on the old form by construction: `.ok()`/`unwrap_or_else` never
    /// produced an error word, and the old write "succeeded".
    #[test]
    fn a_broken_codex_config_speaks_and_the_write_refuses() {
        let f = Fake {
            detect_out: "home=/home/op\nhas=codex\n".into(),
            files: RefCell::new(HashMap::from([(
                "/home/op/.codex/config.toml".into(),
                "model = [ broken\n".into(),
            )])),
            ..Default::default()
        };
        let d = detected(AgentKind::Codex);
        let e = inspect(&f, "local", &d).unwrap_err();
        assert!(
            format!("{e:#}").contains("parse TOML"),
            "the parse word reaches the picker mouth, got {e:#}"
        );

        let e = set_model(&f, "local", &d, "o4-mini").unwrap_err();
        assert!(
            format!("{e:#}").contains("parse TOML"),
            "the refusal names the breakage, got {e:#}"
        );
        // The refused write leaves the broken file byte-identical: no
        // synthetic-table rebuild, not even a "repaired" one.
        assert_eq!(
            f.files.borrow()["/home/op/.codex/config.toml"],
            "model = [ broken\n",
            "a refused write touches nothing"
        );
    }

    /// The worst old behavior: a TRANSPORT failure while reading the codex
    /// config (engine busy / host silent) read as an empty document — the
    /// write then "succeeded" by replacing the operator's config with a
    /// single model line. A failed read must refuse the write, and the
    /// transport word must survive unwrapped (the wave-24 contract).
    #[test]
    fn a_failed_codex_read_refuses_the_model_write() {
        struct BusyRead;
        impl Cmd for BusyRead {
            fn run(&self, _agent: &str, cmd: Command) -> Result<CommandResult> {
                match cmd {
                    Command::ReadFile { .. } => {
                        bail!("engine busy (queue full — stalled on a wire call), command dropped")
                    }
                    _ => bail!("unexpected command"),
                }
            }
        }
        let d = detected(AgentKind::Codex);
        let e = set_model(&BusyRead, "local", &d, "o4-mini").unwrap_err();
        assert!(
            format!("{e}").starts_with("engine busy"),
            "the transport text survives unwrapped, got {e}"
        );
    }

    /// A fresh codex host has no config.toml (and an EMPTY file is not a
    /// broken one): the read is the honest empty — never an error, never a
    /// lie — and the model write CREATES the file, the JSON legs' "callers
    /// create the config on write" contract, now also the TOML leg's.
    #[test]
    fn a_fresh_codex_host_reads_empty_and_creates_on_write() {
        let d = detected(AgentKind::Codex);
        let missing = Fake {
            detect_out: "home=/home/op\nhas=codex\n".into(),
            ..Default::default()
        };
        let st = inspect(&missing, "local", &d).unwrap();
        assert_eq!(st.model, None, "a missing config is an honest no-model");
        set_model(&missing, "local", &d, "o4-mini").unwrap();
        let raw = missing.files.borrow()["/home/op/.codex/config.toml"].clone();
        let val: toml::Value = toml::from_str(&raw).unwrap();
        assert_eq!(val.get("model").and_then(|v| v.as_str()), Some("o4-mini"));

        // A 0-byte file parses as the same honest empty.
        let empty = Fake {
            detect_out: "home=/home/op\nhas=codex\n".into(),
            files: RefCell::new(HashMap::from([(
                "/home/op/.codex/config.toml".into(),
                String::new(),
            )])),
            ..Default::default()
        };
        let st = inspect(&empty, "local", &d).unwrap();
        assert_eq!(st.model, None, "an empty file is not a broken file");
    }

    /// The key mouth (1308): `inspect`'s auth.json legs used to `.ok()` the
    /// read — a broken auth.json collapsed into `Masked::none`, the picker
    /// said "no key" about a file that cannot be read, and `set_key`
    /// refused right after with the very word `inspect` had hidden. The
    /// parse word rides the chain (the model mouth's 1305 law); a MISSING
    /// auth.json stays the honest none. Red on the old form by
    /// construction: the old form returned Ok with no key, never Err.
    #[test]
    fn a_broken_auth_json_speaks_in_inspect_and_missing_is_the_honest_none() {
        // opencode: missing auth.json → Ok, no key — the fresh host.
        let d = detected(AgentKind::Opencode);
        let fresh = Fake {
            detect_out: "home=/home/op\nhas=opencode\n".into(),
            ..Default::default()
        };
        let st = inspect(&fresh, "local", &d).unwrap();
        assert!(!st.key.present, "a missing auth.json IS the honest none");
        // Broken auth.json → the whole word (parse + file + agent) rides.
        let broken = Fake {
            detect_out: "home=/home/op\nhas=opencode\n".into(),
            files: RefCell::new(HashMap::from([(
                "/home/op/.local/share/opencode/auth.json".into(),
                r#"{"openrouter": "#.into(),
            )])),
            ..Default::default()
        };
        let e = inspect(&broken, "local", &d).unwrap_err();
        let word = format!("{e:#}");
        assert!(
            word.contains("parse JSON"),
            "the parse word rides the chain: {word}"
        );
        assert!(word.contains("auth.json"), "names the file: {word}");
        assert!(word.contains("local"), "names the agent: {word}");

        // codex's auth side (1305 pinned its config.toml, not auth.json):
        let d = detected(AgentKind::Codex);
        let broken = Fake {
            detect_out: "home=/home/op\nhas=codex\n".into(),
            files: RefCell::new(HashMap::from([(
                "/home/op/.codex/auth.json".into(),
                "not json at all".into(),
            )])),
            ..Default::default()
        };
        let e = inspect(&broken, "local", &d).unwrap_err();
        let word = format!("{e:#}");
        assert!(
            word.contains("parse JSON"),
            "the codex key mouth speaks too: {word}"
        );
        assert!(word.contains("auth.json"), "names the file: {word}");
    }

    #[test]
    fn codex_toml_model_and_auth_key() {
        let f = Fake {
            detect_out: "home=/home/op\nhas=codex\n".into(),
            files: RefCell::new(HashMap::from([(
                "/home/op/.codex/config.toml".into(),
                "model = \"gpt-5.2\"\n\n[profile.x]\nquiet = true\n".into(),
            )])),
            ..Default::default()
        };
        let d = detected(AgentKind::Codex);
        let st = inspect(&f, "local", &d).unwrap();
        assert_eq!(st.model.as_deref(), Some("gpt-5.2"));

        set_model(&f, "local", &d, "o4-mini").unwrap();
        set_key(&f, "local", &d, "sk-open1234567890abcd", "").unwrap();

        let raw = f.files.borrow()["/home/op/.codex/config.toml"].clone();
        let val: toml::Value = toml::from_str(&raw).unwrap();
        assert_eq!(val.get("model").and_then(|v| v.as_str()), Some("o4-mini"));
        // the profile table survived
        assert_eq!(
            val.get("profile")
                .and_then(|p| p.get("x"))
                .and_then(|q| q.get("quiet"))
                .and_then(toml::Value::as_bool),
            Some(true)
        );
        let auth: serde_json::Value =
            serde_json::from_str(&f.files.borrow()["/home/op/.codex/auth.json"]).unwrap();
        assert_eq!(auth["OPENAI_API_KEY"], "sk-open1234567890abcd");
    }

    #[test]
    fn gemini_is_detected_but_not_editable() {
        let f = Fake {
            detect_out: "home=/home/op\nhas=gemini\n".into(),
            ..Default::default()
        };
        let d = detect(&f, "web-1").unwrap();
        assert_eq!(d[0].kind, AgentKind::Gemini);
        let st = inspect(&f, "web-1", &d[0]).unwrap();
        assert_eq!(st.model, None);
        assert!(!st.key.present);
        assert!(set_model(&f, "web-1", &d[0], "m").is_err());
        assert!(set_key(&f, "web-1", &d[0], "k", "p").is_err());
    }

    #[test]
    fn write_failure_names_the_mode() {
        let f = Fake {
            detect_out: "home=/home/op\nhas=claude\n".into(),
            write_err: Some("plan mode blocks writes".into()),
            ..Default::default()
        };
        let d = detected(AgentKind::Claude);
        let err = set_model(&f, "web-1", &d, "opus").unwrap_err().to_string();
        assert!(
            err.contains("plan mode"),
            "error tells the operator what to do: {err}"
        );
    }

    #[test]
    fn the_fresh_host_write_prepares_the_config_dir_first() {
        // Wave 1414, found live: a fresh companion has no
        // `config/opencode/` under its private config root, and the peer's
        // WriteFile does NOT create parents — `m` on a fresh host refused
        // with "No such file or directory (os error 2)" while the toast
        // honestly wore the chain. The contract the codex leg's comment
        // already declared ("callers create the config on write") now
        // rides for real: one idempotent `mkdir -p` AHEAD of the write,
        // on every kind whose write door is write_text.
        let f = Fake {
            detect_out: "home=/home/fresh\nhas=opencode\n".into(),
            ..Default::default()
        };
        let d = detected(AgentKind::Opencode);
        set_model(&f, "web-1", &d, "gpt-5").expect("the fresh-host write lands");
        let calls = f.calls.borrow();
        let mkdirs: Vec<&String> = calls
            .iter()
            .filter(|c| c.starts_with("exec mkdir -p "))
            .collect();
        assert_eq!(
            mkdirs,
            vec!["exec mkdir -p '/home/op/.config/opencode'"],
            "exactly one mkdir -p, quoting the exact parent dir"
        );
        let write_at = calls
            .iter()
            .position(|c| c.starts_with("write "))
            .expect("the write rode");
        let mkdir_at = calls
            .iter()
            .position(|c| c.starts_with("exec mkdir -p "))
            .expect("the mkdir rode");
        assert!(
            mkdir_at < write_at,
            "the dir is prepared BEFORE the write: {calls:?}"
        );
        assert!(
            calls[write_at].starts_with("write /home/op/.config/opencode/opencode.json"),
            "the write targets the announced file: {:?}",
            calls[write_at]
        );
    }

    #[test]
    fn a_failed_dir_preprefusal_stops_the_write_and_names_the_dir() {
        // The mkdir's own refusal (host read-only, disk full) must stop
        // the write BEFORE it rides and speak its own words — the chain
        // names the dir and the host, not a bare os error.
        struct MkdirFails;
        impl Cmd for MkdirFails {
            fn run(&self, _agent: &str, cmd: Command) -> Result<CommandResult> {
                match cmd {
                    Command::Exec { .. } => Ok(CommandResult::Exec {
                        stdout: String::new(),
                        stderr: "read-only file system".into(),
                        exit_code: 1,
                        duration_ms: None,
                        timed_out: None,
                    }),
                    // The fresh-host read: the config does not exist yet
                    // (the 896 words) — read_json_opt takes the empty doc.
                    Command::ReadFile { path } => bail!("read {path}: not found"),
                    Command::WriteFile { .. } => {
                        panic!("the write must not ride past a failed mkdir")
                    }
                    _ => bail!("unexpected command"),
                }
            }
        }
        let d = detected(AgentKind::Opencode);
        let err = set_model(&MkdirFails, "web-1", &d, "gpt-5")
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("prepare config dir /home/op/.config/opencode on web-1")
                && err.contains("read-only file system"),
            "the refusal names dir and host and the root word: {err}"
        );
    }

    #[test]
    fn a_bare_filename_skips_the_dir_call() {
        // A path with no parent (a fabricated detection) spends no wire
        // round trip on a dir that cannot exist — the write speaks alone.
        let f = Fake {
            detect_out: "home=/home/op\nhas=opencode\n".into(),
            ..Default::default()
        };
        let wrote = super::write_text(&f, "web-1", "flat.json", "{}");
        assert!(wrote.is_ok(), "the bare write lands: {wrote:?}");
        let calls = f.calls.borrow();
        assert!(
            calls.iter().all(|c| !c.starts_with("exec mkdir")),
            "no mkdir rode for a parentless path: {calls:?}"
        );
        assert!(
            calls.iter().any(|c| c == "write flat.json"),
            "the write rode alone: {calls:?}"
        );
    }

    #[test]
    fn keys_mask_head_and_tail() {
        assert_eq!(mask_key("sk-or-v1-abcdef123456"), "sk-or-…3456");
        assert_eq!(mask_key("short123"), "shor");
        assert_eq!(mask_key(""), "(unset)");
        assert_eq!(mask_key("  \n"), "(unset)");
    }
}

#[cfg(test)]
mod spine_tests {
    use super::*;

    /// A Cmd that PANICS if called — the empty-spine refusals must bail
    /// BEFORE any wire round trip (the host must never see the request).
    struct NeverCalled;
    impl Cmd for NeverCalled {
        fn run(&self, _agent: &str, _cmd: Command) -> Result<CommandResult> {
            panic!("the refusal must happen before the wire call");
        }
    }

    fn detected(kind: AgentKind) -> Detected {
        Detected {
            kind,
            home: "/tmp/fake-home".into(),
            config_root: String::new(),
            data_root: String::new(),
        }
    }

    #[test]
    fn set_model_refuses_an_empty_model_without_the_wire() {
        let cmd = NeverCalled;
        let err = set_model(&cmd, "local", &detected(AgentKind::Opencode), "   ")
            .expect_err("an empty model refuses");
        assert!(
            err.to_string().contains("model must not be empty"),
            "the honest refusal: {err}"
        );
    }

    #[test]
    fn set_key_refuses_an_empty_key_without_the_wire() {
        let cmd = NeverCalled;
        let err = set_key(
            &cmd,
            "local",
            &detected(AgentKind::Opencode),
            "  ",
            "openrouter",
        )
        .expect_err("an empty key refuses");
        assert!(
            err.to_string().contains("key must not be empty"),
            "the honest refusal: {err}"
        );
    }

    #[test]
    fn mask_key_never_renders_the_full_secret() {
        // The toast's privacy contract: a long key shows head+tail only.
        let masked = mask_key("sk-1234567890abcdef");
        assert!(
            !masked.contains("1234567890abcdef"),
            "the full key leaks: {masked}"
        );
        assert!(masked.len() < 20, "the mask is short: {masked}");
        // A short key keeps its head (still not the whole thing if long
        // enough to matter); empty is honest.
        assert_eq!(mask_key("   "), "(unset)");
        let short = mask_key("abc");
        assert_eq!(short, "abc", "a 3-char key has nothing left to hide");
    }
}
