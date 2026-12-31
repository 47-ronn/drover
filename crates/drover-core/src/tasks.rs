//! The task-transcript door (BACKLOG 0.4): WHY a fired workflow ended
//! the way it did — the task's full truth (output / error / exit), not
//! the 500-character note. One wired read (`TaskGet`) to the workflow's
//! destination agent through the UiRequest channel — the console's `t`,
//! mirrored. The guards are its verbatim: a send-only destination is
//! refused before the wire, the workflow must have fired, and the reply
//! bound is the console's user-verb 30 s (a transcript is worth the
//! wait; a stalled host fails honestly).

use crate::store::Store;
use crate::{board::SharedBoard, remote_agents_shared::AutonomousTask, UiRequest};

/// The doors' send-only verdict, the resolver's truth (the wave-909 rule,
/// [`crate::engine`]'s `send_only_words` in the door edition): a UNIQUE
/// name (or an exact id) answers its send-only host BEFORE the wire — the
/// door refuses with the roster's words. An AMBIGUOUS name is not a
/// proven send-only (one of the twins may run): no refusal — the wire
/// judges and its words come back (`peer.command` resolves through the
/// same [`crate::peer::resolve_target`]). An unknown name rides — the
/// relay names the miss. Pure (unit-tested).
fn send_only_refusal(
    roster: &[crate::remote_agents_shared::AgentInfo],
    agent: &str,
) -> Option<String> {
    let target = crate::peer::resolve_target(roster, agent).ok()?;
    roster
        .iter()
        .find(|a| a.id == target)
        .filter(|a| !crate::panes::pollable(a.accepts_commands))
        .map(|a| format!("{} is send-only (it runs nothing)", a.name))
}

pub async fn wf_transcript(
    store: &Store,
    board: &SharedBoard,
    req: &tokio::sync::mpsc::Sender<UiRequest>,
    id: &str,
) -> Result<AutonomousTask, String> {
    let wf = store
        .get(id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("no workflow {id}"))?;
    let task_id = wf
        .fired_task
        .clone()
        .ok_or_else(|| "no fired task yet — nothing to show".to_string())?;
    // Send-only guard first (roster check, no wire): a peer that runs
    // nothing is never asked. The address is the resolver's truth — an
    // ambiguous name is not a proven send-only (the wire judges), an
    // unknown name is NOT refused here — the wire fails honestly offline
    // (the console's own fall-through).
    {
        let b = board.read().await;
        if let Some(words) = send_only_refusal(&b.agents, &wf.dst_agent) {
            return Err(words);
        }
    }
    match crate::models::run_bounded_async(
        req,
        &wf.dst_agent,
        crate::remote_agents_shared::Command::TaskGet { id: task_id },
        crate::models::CMD_REPLY_TIMEOUT,
    )
    .await
    {
        Ok(crate::remote_agents_shared::CommandResult::Task { task }) => Ok(task),
        Ok(_) => Err(format!("unexpected reply for workflow {id}")),
        Err(e) => Err(e.to_string()),
    }
}

/// `dialog_resume` (0.7, the console's resume form): continue one of a
/// host's own dialogs as an autonomous task — `SessionResume { provider,
/// id, prompt }` over the UiRequest channel, the same door the console's
/// ⏎ opens on a dialog row. The guards are its verbatim: an empty prompt
/// is refused BEFORE the wire (a resume with nothing to continue is a
/// wasted dispatch — the wave-68 contract, no silent no-ops), a
/// send-only host is never asked (roster check, no wire), and the reply
/// bound is the console's user-verb 30 s. The queued task's id is the
/// answer — the toast names it, the dialog runs LIVE on the host card
/// (the scans' live dot) until the host's next index sees it settled, and
/// the queued task is TRACKED (BACKLOG #29): the row lands in the store,
/// the engine polls it to the end, and the F3 journal speaks the end the
/// toast used to swallow. The board has no row for a resumed dialog (it
/// is not a workflow).
pub async fn dialog_resume(
    store: &Store,
    board: &SharedBoard,
    req: &tokio::sync::mpsc::Sender<UiRequest>,
    agent: &str,
    provider: &str,
    id: &str,
    prompt: &str,
) -> Result<String, String> {
    let prompt = prompt.trim();
    if prompt.is_empty() {
        return Err("prompt is empty — what should the host continue with?".to_string());
    }
    {
        let b = board.read().await;
        if let Some(words) = send_only_refusal(&b.agents, agent) {
            return Err(words);
        }
    }
    match crate::models::run_bounded_async(
        req,
        agent,
        crate::remote_agents_shared::Command::SessionResume {
            provider: provider.to_string(),
            id: id.to_string(),
            prompt: prompt.to_string(),
        },
        crate::models::CMD_REPLY_TIMEOUT,
    )
    .await
    {
        Ok(crate::remote_agents_shared::CommandResult::TaskQueued { id: task }) => {
            tracing::info!(agent, provider, dialog = %id, task = %task, "dialog resume — the host continues its own dialog");
            // The tracked row speaks the dialog's TITLE (what the operator
            // picked), not the provider's opaque session id — the scans'
            // cache knows it. A miss keeps the id (honest fallback).
            let label = store
                .cached_session_title(agent, provider, id)
                .ok()
                .flatten()
                .unwrap_or_else(|| id.to_string());
            track_resume(store, agent, &label, &task);
            Ok(task)
        }
        Ok(other) => Err(format!("unexpected answer: {other:?}")),
        Err(e) => Err(e.to_string()),
    }
}

/// The resume's journal spine (BACKLOG #29): record the queued task so the
/// engine polls it to the end — the F3 journal speaks `resumed … → task N`
/// and `task N ended <status>`, where before only the start toast existed.
/// A tracking failure is a warn, not a failed resume: the dispatch already
/// happened, and the host card's live dot still shows the work.
pub fn track_resume(store: &Store, agent: &str, dialog: &str, task_id: &str) {
    if let Err(e) = store.track_resume_task(agent, dialog, task_id) {
        tracing::warn!("drover: resume tracking ({agent} → {task_id}): {e}");
    }
}

/// `dialog_cancel` (0.6 slice 18, the app's stop door): their stop on the
/// session page cancels the autonomous task THIS app queued for the
/// dialog — `TaskCancel` over the UiRequest channel, the engine's own
/// cancel verb (the engine's ended:cancelled pass rides the same word).
/// The guards are its verbatim: a send-only host is never asked (roster
/// check, no wire), the reply bound is the console's user-verb 30 s, and
/// both honest stop answers — the task echoed back, or `Ok` (already
/// gone) — are the same verdict (the engine's own rule).
pub async fn dialog_cancel(
    board: &SharedBoard,
    req: &tokio::sync::mpsc::Sender<UiRequest>,
    agent: &str,
    task_id: &str,
) -> Result<(), String> {
    {
        let b = board.read().await;
        if let Some(words) = send_only_refusal(&b.agents, agent) {
            return Err(words);
        }
    }
    match crate::models::run_bounded_async(
        req,
        agent,
        crate::remote_agents_shared::Command::TaskCancel {
            id: task_id.to_string(),
        },
        crate::models::CMD_REPLY_TIMEOUT,
    )
    .await
    {
        Ok(
            crate::remote_agents_shared::CommandResult::Task { .. }
            | crate::remote_agents_shared::CommandResult::Ok,
        ) => Ok(()),
        Ok(other) => Err(format!("unexpected answer: {other:?}")),
        Err(e) => Err(e.to_string()),
    }
}

/// `session_terminate` — the session page's row Stop door (0.18 piece 4,
/// the owner's functional pass 2026-12-31): their Stop on a catalog row
/// ends the live provider session on its host — `SessionTerminate` over
/// the UiRequest channel, the protocol's own kill-its-process verb (a
/// task cancel ends what the app QUEUED; the row's stop ends the session
/// itself, which may not be ours). The guards are the door edition's
/// verbatim: a send-only host is never asked (roster check, no wire),
/// the reply bound is the console's user-verb 30 s, and the host's `Ok`
/// is the only honest answer — the process was killed (or was already
/// gone, which the host's terminate treats the same way).
pub async fn session_terminate(
    board: &SharedBoard,
    req: &tokio::sync::mpsc::Sender<UiRequest>,
    agent: &str,
    session_id: &str,
) -> Result<(), String> {
    {
        let b = board.read().await;
        if let Some(words) = send_only_refusal(&b.agents, agent) {
            return Err(words);
        }
    }
    match crate::models::run_bounded_async(
        req,
        agent,
        crate::remote_agents_shared::Command::SessionTerminate {
            id: session_id.to_string(),
        },
        crate::models::CMD_REPLY_TIMEOUT,
    )
    .await
    {
        Ok(crate::remote_agents_shared::CommandResult::Ok) => Ok(()),
        Ok(other) => Err(format!("unexpected answer: {other:?}")),
        Err(e) => Err(e.to_string()),
    }
}

/// `dialog_steer` (0.6 slice 19, the queue strip's steer verb): their
/// "promote queued input to steering" injects a line into the RUNNING
/// turn — the fleet's word for that is `TaskInput`, a line to the stdin
/// of the autonomous task the composer's send queued. The guards are
/// its verbatim: an empty line is refused BEFORE the wire (a steer with
/// nothing to say is a wasted wake), a send-only host is never asked
/// (roster check, no wire), and the reply bound is the console's
/// user-verb 30 s. `Ok` is the host's only honest answer (the line went
/// into stdin; whether the agent reads it is the agent's business).
pub async fn dialog_steer(
    board: &SharedBoard,
    req: &tokio::sync::mpsc::Sender<UiRequest>,
    agent: &str,
    task_id: &str,
    text: &str,
) -> Result<(), String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("steer text is empty — what should the running task hear?".to_string());
    }
    {
        let b = board.read().await;
        if let Some(words) = send_only_refusal(&b.agents, agent) {
            return Err(words);
        }
    }
    match crate::models::run_bounded_async(
        req,
        agent,
        crate::remote_agents_shared::Command::TaskInput {
            id: task_id.to_string(),
            input: text.to_string(),
        },
        crate::models::CMD_REPLY_TIMEOUT,
    )
    .await
    {
        Ok(crate::remote_agents_shared::CommandResult::Ok) => Ok(()),
        Ok(other) => Err(format!("unexpected answer: {other:?}")),
        Err(e) => Err(e.to_string()),
    }
}

/// `session_transcript` — the session page's history door (the live find,
/// 2026-12-31: a dialog with a whole history behind it read "Send … a
/// message to get started", because no door ever asked the host for it).
/// The console's own transcript read — `SessionGet` over the UiRequest
/// channel, the whole transcript (the host flattens tool and structured
/// parts to text). The guards are the door edition's verbatim: a send-only
/// host is never asked (roster check, no wire), the reply bound is the
/// console's user-verb 30 s, and only the transcript answer is accepted.
pub async fn session_transcript(
    board: &SharedBoard,
    req: &tokio::sync::mpsc::Sender<UiRequest>,
    agent: &str,
    provider: &str,
    id: &str,
) -> Result<Vec<crate::remote_agents_shared::SessionMessage>, String> {
    {
        let b = board.read().await;
        if let Some(words) = send_only_refusal(&b.agents, agent) {
            return Err(words);
        }
    }
    match crate::models::run_bounded_async(
        req,
        agent,
        crate::remote_agents_shared::Command::SessionGet {
            provider: provider.to_string(),
            id: id.to_string(),
            around_seq: None,
            window: None,
        },
        crate::models::CMD_REPLY_TIMEOUT,
    )
    .await
    {
        Ok(crate::remote_agents_shared::CommandResult::SessionTranscript { messages }) => {
            Ok(messages)
        }
        Ok(other) => Err(format!("unexpected answer: {other:?}")),
        Err(e) => Err(e.to_string()),
    }
}

/// How long the fleet history search waits for ONE host: a search box
/// cannot sit on the console's 30 s user-verb bound — a host still silent
/// here speaks its word on its own row, and the other hosts still answer.
pub const SEARCH_REPLY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

/// One host's answer to the fleet history search. A BM25 score belongs to
/// its host's own index and is never compared across hosts — the rows stay
/// grouped by host in roster order; a failed host speaks its word instead
/// of vanishing (the console's fleet search law, wave 786).
#[derive(Debug, Clone, serde::Serialize)]
pub struct HostSearch {
    /// The host's roster name — the word the dialog rows speak.
    pub agent: String,
    pub hits: Vec<crate::remote_agents_shared::SessionSearchHit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// `session_search` — ONE host's own history index (BM25 over the provider
/// transcripts it holds — `SessionSearch`; the console's `/`). The owner's
/// ask of 2026-12-31: the engine lived on the hosts and only the console
/// used it. The guards are the door edition's verbatim (an empty query is
/// refused BEFORE the wire, a send-only host is never asked); the reply
/// bound is the search's own short one.
pub async fn session_search(
    board: &SharedBoard,
    req: &tokio::sync::mpsc::Sender<UiRequest>,
    agent: &str,
    query: &str,
    providers: &[String],
    limit: u32,
) -> Result<Vec<crate::remote_agents_shared::SessionSearchHit>, String> {
    let query = query.trim();
    if query.is_empty() {
        return Err("query is empty — what should the host look for?".to_string());
    }
    {
        let b = board.read().await;
        if let Some(words) = send_only_refusal(&b.agents, agent) {
            return Err(words);
        }
    }
    match crate::models::run_bounded_async(
        req,
        agent,
        crate::remote_agents_shared::Command::SessionSearch {
            query: query.to_string(),
            providers: providers.to_vec(),
            limit: Some(limit),
        },
        SEARCH_REPLY_TIMEOUT,
    )
    .await
    {
        Ok(crate::remote_agents_shared::CommandResult::SessionSearch { hits }) => Ok(hits),
        Ok(other) => Err(format!("unexpected answer: {other:?}")),
        Err(e) => Err(e.to_string()),
    }
}

/// The fleet history search: every drivable host's index at once — or one
/// named host when `agent` is given. The pieces come back in roster order
/// (the ask order), each host keeping its own hits' rank; a failed or
/// silent host is a row with its word, never a silent drop. An empty query
/// asks nobody. Same-named twins are asked once: the peer resolves a name
/// to one host, and a second ask would repeat the same answer.
pub async fn fleet_session_search(
    board: &SharedBoard,
    req: &tokio::sync::mpsc::Sender<UiRequest>,
    query: &str,
    providers: &[String],
    limit: u32,
    agent: Option<&str>,
) -> Vec<HostSearch> {
    let query = query.trim().to_string();
    if query.is_empty() {
        return Vec::new();
    }
    let mut hosts: Vec<String> = Vec::new();
    {
        let b = board.read().await;
        for a in &b.agents {
            if !crate::panes::pollable(a.accepts_commands) {
                continue;
            }
            if let Some(one) = agent {
                if a.name != one && a.id != one {
                    continue;
                }
            }
            if !hosts.iter().any(|h| h == &a.name) {
                hosts.push(a.name.clone());
            }
        }
    }
    if let Some(one) = agent {
        if hosts.is_empty() {
            // A named host the roster does not know (or cannot drive) is
            // said, not skipped: the caller asked for THAT host.
            return vec![HostSearch {
                agent: one.to_string(),
                hits: Vec::new(),
                error: Some(format!("no drivable host '{one}' in the roster")),
            }];
        }
    }
    let pieces = futures::future::join_all(hosts.into_iter().map(|host| {
        let providers = providers.to_vec();
        let query = query.clone();
        async move {
            let outcome = session_search(board, req, &host, &query, &providers, limit).await;
            HostSearch {
                agent: host,
                hits: outcome
                    .as_ref()
                    .map(|v| v.as_slice())
                    .unwrap_or(&[])
                    .to_vec(),
                error: outcome.err(),
            }
        }
    }))
    .await;
    pieces
}

/// The verify journal's pure layer (P1.4 dobór): every recorded verify
/// pass of the workflow's run journal as rendered lines — the blank
/// separator, the `── verify journal ──` header, then each pass's
/// command / exit / output tail. This is the WHY behind the board
/// verdict; the fired task's own output can't show it. One detector,
/// two fronts: the console's `t` and the app's transcript card both
/// ride these words. No verify events → no section.
///
/// Each pass's first line carries the pass's wall-clock stamp (wave
/// 1039): a verify-loop records IDENTICAL evidence per iteration (the
/// same command, the same exit 1), and two stacked `exit 1` blocks read
/// as one accident — the stamp lets the loop's rhythm (and which pass
/// failed when) be read straight off the transcript, the same operator's
/// clock `drover log` speaks (wave 1421).
pub fn verify_journal_lines(events: &[crate::store::Event]) -> Vec<String> {
    verify_journal_lines_in(events, crate::local_offset_secs())
}

/// [`verify_journal_lines`] with the offset injected — the pure form the
/// pins use (offset 0 is the UTC clock).
pub fn verify_journal_lines_in(events: &[crate::store::Event], offset_secs: i64) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for e in events.iter().filter(|e| e.kind == "verify") {
        let mut lines = e.detail.lines().map(str::to_string);
        // An evidence-less pass paints nothing — a bare header (or an
        // orphan stamp) would promise evidence that isn't there.
        let Some(first) = lines.next() else {
            continue;
        };
        if out.is_empty() {
            out.push(String::new());
            out.push("── verify journal ──".into());
        } else {
            out.push(String::new());
        }
        out.push(format!("{} {first}", pass_stamp_in(e.at, offset_secs)));
        out.extend(lines);
    }
    out
}

/// The wall-clock stamp for one verify pass — `drover log`'s currency
/// (the operator's HH:MM:SS, see [`pass_stamp_in`]), without the day
/// cell: transcript passes sit minutes apart, so the loop's rhythm reads
/// in h/m/s; a corrupt future timestamp just stamps an odd hour — no
/// panic, no drift.
#[must_use]
pub fn pass_stamp(at: u64) -> String {
    pass_stamp_in(at, crate::local_offset_secs())
}

/// [`pass_stamp`] with the offset injected — the pure form the pins use:
/// offset 0 is the UTC clock, the machine's own offset is what the
/// console speaks (wave 1421: evidence correlates against the operator's
/// wall clock, not UTC's).
#[must_use]
pub fn pass_stamp_in(at: u64, offset_secs: i64) -> String {
    let secs = (i64::try_from(at / 1000).unwrap_or(0) + offset_secs).max(0) as u64;
    format!(
        "[{:02}:{:02}:{:02}]",
        (secs / 3600) % 24,
        (secs / 60) % 60,
        secs % 60
    )
}

/// The transcript's verify section at open time: the workflow's run
/// journal read from the store — a local read, no wire. A store miss
/// degrades to an empty journal (the console's own fallback): the task
/// truth is the wired half, the journal is the evidence already held.
pub fn verify_journal(store: &Store, id: &str) -> Vec<String> {
    match store.events(id) {
        Ok(events) => verify_journal_lines(&events),
        Err(_) => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote_agents_shared::{AgentInfo, AgentMode, Command, CommandResult};
    use crate::store::Store;
    use crate::workflow::{Join, Workflow};
    use crate::UiRequest;

    fn agent(id: &str, name: &str, cmds: bool) -> AgentInfo {
        AgentInfo {
            id: id.into(),
            name: name.into(),
            mode: AgentMode::Bypass,
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "kkk".into(),
            tags: vec![],
            platform: Default::default(),
            autonomous: false,
            accepts_commands: cmds,
            connected_at: 1,
            version: String::new(),
            session_id: None,
            update_available: None,
            connections: None,
        }
    }

    fn fired_wf(id: &str, dst: &str, task: Option<&str>) -> Workflow {
        Workflow {
            id: id.into(),
            name: "w".into(),
            sources: vec![],
            join: Join::All,
            dst_agent: dst.into(),
            prompt: "do it".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: "fired".into(),
            iterations: 1,
            fired_task: task.map(String::from),
            note: None,
            created_at: crate::now_ms(),
            state_changed_at: crate::now_ms(),
            wake_at: None,
            fired_task_status: None,
        }
    }

    fn store_with(wf: &Workflow) -> Store {
        let dir = std::env::temp_dir().join(format!("drover-tasks-test-{}", wf.id));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::load(dir.join("wf.db"));
        store.insert(wf).unwrap();
        store
    }

    async fn expect_task_get(
        mut rx: tokio::sync::mpsc::Receiver<UiRequest>,
        want_agent: &str,
        want_task: &str,
    ) {
        let req = rx.recv().await.expect("the wire call must arrive");
        match req {
            UiRequest::Cmd { agent, cmd, reply } => {
                assert_eq!(agent, want_agent, "the read rides to the DESTINATION");
                match cmd {
                    Command::TaskGet { id } => assert_eq!(id, want_task),
                    other => panic!("expected TaskGet, got {other:?}"),
                }
                let _ = reply.send(Ok(CommandResult::Task {
                    task: serde_json::from_value(serde_json::json!({
                        "id": want_task,
                        "prompt": "do it",
                        "status": "done",
                        "result": "MARKER-OUT\n",
                        "exit_code": 0,
                        "created_at": 1
                    }))
                    .unwrap(),
                }));
            }
            _other => panic!("expected a Cmd, not another request kind"),
        }
    }

    #[tokio::test]
    async fn wf_transcript_reads_the_fired_task_from_the_destination() {
        let wf = fired_wf("w-t", "local", Some("task-1"));
        let store = store_with(&wf);
        let b = crate::board::shared();
        {
            let mut w = b.write().await;
            w.agents.push(agent("local-id", "local", true));
        }
        let (tx, rx) = tokio::sync::mpsc::channel(4);
        let reader = tokio::spawn(expect_task_get(rx, "local", "task-1"));
        let task = wf_transcript(&store, &b, &tx, "w-t").await.expect("live");
        reader.await.expect("the responder must not panic");
        assert_eq!(task.id, "task-1");
        assert_eq!(task.result.as_deref(), Some("MARKER-OUT\n"));
        assert_eq!(task.exit_code, Some(0));
    }

    #[tokio::test]
    async fn wf_transcript_refuses_an_unfired_workflow_without_touching_the_wire() {
        let wf = fired_wf("w-n", "local", None);
        let store = store_with(&wf);
        let b = crate::board::shared();
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        let err = wf_transcript(&store, &b, &tx, "w-n").await.unwrap_err();
        assert!(err.contains("no fired task yet"), "{err}");
        assert!(rx.try_recv().is_err(), "an unfired row never asks the wire");
    }

    #[tokio::test]
    async fn wf_transcript_refuses_a_send_only_destination_before_the_wire() {
        let wf = fired_wf("w-s", "so", Some("task-2"));
        let store = store_with(&wf);
        let b = crate::board::shared();
        {
            let mut w = b.write().await;
            w.agents.push(agent("so-id", "so", false));
        }
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        let err = wf_transcript(&store, &b, &tx, "w-s").await.unwrap_err();
        assert!(err.contains("send-only"), "{err}");
        assert!(rx.try_recv().is_err(), "send-only is never addressed");
    }

    /// The session page's history door (the live find, 2026-12-31): a
    /// send-only host is never asked for a transcript — the roster check
    /// refuses before the wire, the door edition's rule.
    #[tokio::test]
    async fn session_transcript_refuses_a_send_only_host_before_the_wire() {
        let b = crate::board::shared();
        {
            let mut w = b.write().await;
            w.agents.push(agent("so-tr", "so-tr", false));
        }
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        let err = session_transcript(&b, &tx, "so-tr", "opencode", "ses-1")
            .await
            .unwrap_err();
        assert!(err.contains("send-only"), "{err}");
        assert!(rx.try_recv().is_err(), "send-only is never addressed");
    }

    /// The read rides to the right host with the provider's own session
    /// id, and the host's transcript comes back whole — every message,
    /// its role and text intact, in the host's order.
    #[tokio::test]
    async fn session_transcript_carries_the_hosts_whole_transcript() {
        let b = crate::board::shared();
        {
            let mut w = b.write().await;
            w.agents.push(agent("tr-id", "tr-host", true));
        }
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        let reader = tokio::spawn(async move {
            let req = rx.recv().await.expect("the wire call must arrive");
            match req {
                UiRequest::Cmd { agent, cmd, reply } => {
                    assert_eq!(agent, "tr-host", "the read rides to the DESTINATION");
                    match cmd {
                        Command::SessionGet {
                            provider,
                            id,
                            around_seq,
                            window,
                        } => {
                            assert_eq!(provider, "opencode");
                            assert_eq!(id, "ses-native-7");
                            assert_eq!(around_seq, None, "the whole transcript, no window");
                            assert_eq!(window, None);
                        }
                        other => panic!("expected SessionGet, got {other:?}"),
                    }
                    let messages = vec![
                        crate::remote_agents_shared::SessionMessage {
                            role: "user".into(),
                            text: "what blocks the release?".into(),
                            ts: Some(1_700_000_000_000),
                            waiting: None,
                        },
                        crate::remote_agents_shared::SessionMessage {
                            role: "assistant".into(),
                            text: "two things — the gate and the flake".into(),
                            ts: Some(1_700_000_001_000),
                            waiting: None,
                        },
                    ];
                    let _ = reply.send(Ok(CommandResult::SessionTranscript { messages }));
                }
                _other => panic!("expected a Cmd request on the wire"),
            }
        });
        let messages = session_transcript(&b, &tx, "tr-host", "opencode", "ses-native-7")
            .await
            .expect("the transcript comes back");
        reader.await.unwrap();
        assert_eq!(messages.len(), 2, "every message, none dropped");
        assert_eq!(messages[0].role, "user");
        assert_eq!(messages[0].text, "what blocks the release?");
        assert_eq!(messages[1].role, "assistant");
        assert_eq!(messages[1].ts, Some(1_700_000_001_000));
    }

    fn search_hit(session: &str, seq: u32) -> crate::remote_agents_shared::SessionSearchHit {
        crate::remote_agents_shared::SessionSearchHit {
            provider: "opencode".into(),
            session_id: session.into(),
            title: "the release".into(),
            role: "assistant".into(),
            snippet: "the flake is in the debug profile".into(),
            ts: None,
            seq,
            score: 2.5,
            match_count: 1,
            cwd: None,
        }
    }

    /// The owner's ask (2026-12-31): the app never used the hosts' BM25
    /// engine. The one-host read rides with the operator's words, the
    /// provider filter and the bound — and the host's own rank comes back.
    #[tokio::test]
    async fn session_search_rides_with_the_query_and_comes_back_ranked() {
        let b = crate::board::shared();
        {
            let mut w = b.write().await;
            w.agents.push(agent("sr-id", "sr-host", true));
        }
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        let reader = tokio::spawn(async move {
            let req = rx.recv().await.expect("the wire call must arrive");
            match req {
                UiRequest::Cmd { agent, cmd, reply } => {
                    assert_eq!(agent, "sr-host");
                    match cmd {
                        Command::SessionSearch {
                            query,
                            providers,
                            limit,
                        } => {
                            assert_eq!(query, "the flake");
                            assert_eq!(providers, vec!["opencode".to_string()]);
                            assert_eq!(limit, Some(7));
                        }
                        other => panic!("expected SessionSearch, got {other:?}"),
                    }
                    let _ = reply.send(Ok(CommandResult::SessionSearch {
                        hits: vec![search_hit("s1", 4), search_hit("s2", 9)],
                    }));
                }
                _other => panic!("expected a Cmd request on the wire"),
            }
        });
        let hits = session_search(
            &b,
            &tx,
            "sr-host",
            "  the flake ",
            &["opencode".to_string()],
            7,
        )
        .await
        .expect("the host's hits come back");
        reader.await.unwrap();
        assert_eq!(
            hits.iter().map(|h| h.seq).collect::<Vec<_>>(),
            vec![4, 9],
            "the host's rank, verbatim"
        );
        // An empty query is refused BEFORE the wire.
        let err = session_search(&b, &tx, "sr-host", "   ", &[], 7)
            .await
            .unwrap_err();
        assert!(err.contains("query is empty"), "{err}");
        let (tx2, mut rx2) = tokio::sync::mpsc::channel(2);
        let _ = session_search(&b, &tx2, "sr-host", "   ", &[], 7).await;
        assert!(rx2.try_recv().is_err(), "nothing rode for an empty query");
    }

    /// The fleet search keeps the roster order (a BM25 score belongs to
    /// one host's index), a failed host speaks instead of vanishing, and a
    /// send-only host is never asked.
    #[tokio::test]
    async fn fleet_session_search_keeps_roster_order_and_a_failed_host_speaks() {
        let b = crate::board::shared();
        {
            let mut w = b.write().await;
            w.agents.push(agent("fs-a", "fs-a", true));
            w.agents.push(agent("fs-b", "fs-b", true));
            w.agents.push(agent("fs-so", "fs-so", false));
        }
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        let reader = tokio::spawn(async move {
            for _ in 0..2 {
                let UiRequest::Cmd { agent, cmd, reply } =
                    rx.recv().await.expect("two asks arrive")
                else {
                    panic!("expected a Cmd request on the wire");
                };
                let Command::SessionSearch { query, .. } = cmd else {
                    panic!("expected SessionSearch on the wire");
                };
                assert_eq!(query, "gate", "both hosts hear the same words");
                if agent == "fs-a" {
                    let _ = reply.send(Ok(CommandResult::SessionSearch {
                        hits: vec![search_hit("s-a", 1)],
                    }));
                } else {
                    assert_eq!(agent, "fs-b", "send-only is never addressed");
                    let _ = reply.send(Err("peer silent, call abandoned".to_string()));
                }
            }
            assert!(rx.try_recv().is_err(), "the send-only host was never asked");
        });
        let pieces = fleet_session_search(&b, &tx, "gate", &[], 20, None).await;
        reader.await.unwrap();
        let names: Vec<&str> = pieces.iter().map(|p| p.agent.as_str()).collect();
        assert_eq!(
            names,
            vec!["fs-a", "fs-b"],
            "roster order, the send-only host absent"
        );
        assert_eq!(pieces[0].hits.len(), 1);
        assert!(pieces[0].error.is_none());
        assert!(pieces[1].hits.is_empty());
        assert_eq!(
            pieces[1].error.as_deref(),
            Some("peer silent, call abandoned"),
            "a failed host speaks"
        );

        // An empty query asks nobody; a named host that is not drivable is
        // said by name, not skipped.
        let (tx2, mut rx2) = tokio::sync::mpsc::channel(2);
        assert!(fleet_session_search(&b, &tx2, "  ", &[], 20, None)
            .await
            .is_empty());
        let one = fleet_session_search(&b, &tx2, "gate", &[], 20, Some("fs-so")).await;
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].agent, "fs-so");
        assert!(one[0]
            .error
            .as_deref()
            .unwrap_or("")
            .contains("no drivable host"));
        assert!(
            rx2.try_recv().is_err(),
            "nothing rode for the undrivable name"
        );
    }

    /// The wave-909 rule in the door edition: the twins share one name and
    /// the FIRST twin runs nothing — a first-match guard would refuse
    /// "send-only" on that witness alone. The resolver's truth: a name
    /// that answers to several hosts proves nothing — no refusal, the wire
    /// is asked and its words come back (`peer.command` resolves through
    /// the same `resolve_target`).
    #[tokio::test]
    async fn an_ambiguous_name_in_a_door_guard_lets_the_wire_judge() {
        let wf = fired_wf("w-amb", "amb-twin", Some("task-a"));
        let store = store_with(&wf);
        let b = crate::board::shared();
        {
            let mut w = b.write().await;
            w.agents.push(agent("amb-a", "amb-twin", false));
            w.agents.push(agent("amb-b", "amb-twin", true));
        }
        let (tx, rx) = tokio::sync::mpsc::channel(4);
        let reader = tokio::spawn(expect_task_get(rx, "amb-twin", "task-a"));
        wf_transcript(&store, &b, &tx, "w-amb")
            .await
            .expect("an ambiguous name is not a proven send-only — the wire judges");
        reader.await.expect("the responder must not panic");
    }

    /// An unknown name was never a refusal here (the doc's own contract):
    /// the resolver passes it through and the wire fails honestly.
    #[tokio::test]
    async fn an_unknown_name_in_a_door_guard_rides_to_the_wire() {
        let wf = fired_wf("w-ghost", "ghost-host", Some("task-g"));
        let store = store_with(&wf);
        let b = crate::board::shared();
        let (tx, rx) = tokio::sync::mpsc::channel(4);
        let reader = tokio::spawn(expect_task_get(rx, "ghost-host", "task-g"));
        wf_transcript(&store, &b, &tx, "w-ghost")
            .await
            .expect("an unknown name rides — the relay names the miss");
        reader.await.expect("the responder must not panic");
    }

    #[tokio::test]
    async fn wf_transcript_refuses_an_unknown_workflow() {
        let store = store_with(&fired_wf("w-u", "local", Some("t")));
        let b = crate::board::shared();
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        let err = wf_transcript(&store, &b, &tx, "ghost").await.unwrap_err();
        assert!(err.contains("no workflow ghost"), "{err}");
        assert!(rx.try_recv().is_err(), "an unknown row never asks the wire");
    }

    #[tokio::test]
    async fn wf_transcript_carries_the_peer_error_verbatim() {
        let wf = fired_wf("w-e", "local", Some("task-3"));
        let store = store_with(&wf);
        let b = crate::board::shared();
        {
            let mut w = b.write().await;
            w.agents.push(agent("local-id", "local", true));
        }
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        let err = "engine busy (agent local's request lane is full)";
        tokio::spawn(async move {
            if let Some(UiRequest::Cmd { reply, .. }) = rx.recv().await {
                let _ = reply.send(Err(err.into()));
            }
        });
        let e = wf_transcript(&store, &b, &tx, "w-e").await.unwrap_err();
        assert_eq!(e, err, "the wire's words are not renamed");
    }

    #[tokio::test]
    async fn wf_transcript_refuses_a_mismatched_reply() {
        let wf = fired_wf("w-m", "local", Some("task-4"));
        let store = store_with(&wf);
        let b = crate::board::shared();
        {
            let mut w = b.write().await;
            w.agents.push(agent("local-id", "local", true));
        }
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        tokio::spawn(async move {
            if let Some(UiRequest::Cmd { reply, .. }) = rx.recv().await {
                let _ = reply.send(Ok(CommandResult::Ok));
            }
        });
        let e = wf_transcript(&store, &b, &tx, "w-m").await.unwrap_err();
        assert!(
            e.contains("unexpected reply"),
            "a transcript door answered with something else: {e}"
        );
    }

    // --- the resume door (0.7): continue one of the host's dialogs ---------

    #[tokio::test]
    async fn dialog_resume_queues_the_session_resume_and_answers_the_task_id() {
        let b = crate::board::shared();
        {
            let mut w = b.write().await;
            w.agents.push(agent("local-id", "local", true));
        }
        let store = test_store("resume-queued");
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        tokio::spawn(async move {
            if let Some(UiRequest::Cmd { agent, cmd, reply }) = rx.recv().await {
                assert_eq!(agent, "local");
                match cmd {
                    Command::SessionResume {
                        provider,
                        id,
                        prompt,
                    } => {
                        assert_eq!(provider, "opencode");
                        assert_eq!(id, "ses_a");
                        assert_eq!(prompt, "carry on", "the prompt rides trimmed");
                    }
                    other => panic!("expected SessionResume, got {other:?}"),
                }
                let _ = reply.send(Ok(CommandResult::TaskQueued {
                    id: "task-9".into(),
                }));
            }
        });
        let task = dialog_resume(
            &store,
            &b,
            &tx,
            "local",
            "opencode",
            "ses_a",
            "  carry on  ",
        )
        .await
        .expect("a queued resume answers its task");
        assert_eq!(task, "task-9");
        // BACKLOG #29: the queued task is tracked — the engine's poll list
        // carries it live and unannounced (the journal start is its job).
        let live = store.live_resume_tasks().expect("tracking read");
        assert_eq!(live.len(), 1, "one queued resume = one tracked row");
        assert_eq!(live[0].agent, "local");
        assert_eq!(live[0].dialog, "ses_a");
        assert_eq!(live[0].task_id, "task-9");
        assert!(!live[0].announced, "the engine announces, not the door");
        assert_eq!(live[0].status, "live");
    }

    #[tokio::test]
    async fn dialog_resume_tracks_the_cached_dialog_title_not_the_session_id() {
        let b = crate::board::shared();
        {
            let mut w = b.write().await;
            w.agents.push(agent("local-id", "local", true));
        }
        let store = test_store("resume-title");
        // The scans' cache knows the dialog's TITLE (what the operator
        // picked in their chrome) — the tracked row speaks it, not `ses_…`.
        store
            .replace_sessions(
                "local",
                &[crate::remote_agents_shared::SessionMeta {
                    provider: "opencode".into(),
                    id: "ses_a".into(),
                    title: "w767-alive check".into(),
                    updated: 1,
                    cwd: None,
                    resumable: true,
                }],
            )
            .unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        tokio::spawn(async move {
            if let Some(UiRequest::Cmd { reply, .. }) = rx.recv().await {
                let _ = reply.send(Ok(CommandResult::TaskQueued {
                    id: "task-5".into(),
                }));
            }
        });
        dialog_resume(&store, &b, &tx, "local", "opencode", "ses_a", "go")
            .await
            .expect("queued");
        let live = store.live_resume_tasks().unwrap();
        assert_eq!(live.len(), 1);
        assert_eq!(
            live[0].dialog, "w767-alive check",
            "the label is the dialog's title"
        );
        // A cache miss keeps the id — honest fallback (the door still tracks).
        let store2 = test_store("resume-title-miss");
        let (tx2, mut rx2) = tokio::sync::mpsc::channel(4);
        tokio::spawn(async move {
            if let Some(UiRequest::Cmd { reply, .. }) = rx2.recv().await {
                let _ = reply.send(Ok(CommandResult::TaskQueued {
                    id: "task-6".into(),
                }));
            }
        });
        dialog_resume(&store2, &b, &tx2, "local", "opencode", "ses_ghost", "go")
            .await
            .expect("queued");
        assert_eq!(store2.live_resume_tasks().unwrap()[0].dialog, "ses_ghost");
    }

    #[tokio::test]
    async fn dialog_resume_refuses_an_empty_prompt_before_the_wire() {
        let b = crate::board::shared();
        let store = test_store("resume-empty");
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        for prompt in ["", "   "] {
            let err = dialog_resume(&store, &b, &tx, "local", "opencode", "ses_a", prompt)
                .await
                .unwrap_err();
            assert!(
                err.contains("prompt is empty"),
                "the console's own refusal: {err}"
            );
        }
        assert!(
            rx.try_recv().is_err(),
            "an empty prompt never asks the wire"
        );
        assert!(
            store.live_resume_tasks().unwrap().is_empty(),
            "a refused resume leaves no tracking row"
        );
    }

    #[tokio::test]
    async fn dialog_resume_refuses_a_send_only_host_before_the_wire() {
        let b = crate::board::shared();
        {
            let mut w = b.write().await;
            w.agents.push(agent("so-id", "so", false));
        }
        let store = test_store("resume-sendonly");
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        let err = dialog_resume(&store, &b, &tx, "so", "opencode", "ses_a", "go")
            .await
            .unwrap_err();
        assert!(err.contains("send-only"), "{err}");
        assert!(rx.try_recv().is_err(), "send-only is never addressed");
    }

    #[tokio::test]
    async fn dialog_resume_carries_a_mismatched_reply_as_an_honest_error() {
        let b = crate::board::shared();
        {
            let mut w = b.write().await;
            w.agents.push(agent("local-id", "local", true));
        }
        let store = test_store("resume-mismatch");
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        tokio::spawn(async move {
            if let Some(UiRequest::Cmd { reply, .. }) = rx.recv().await {
                let _ = reply.send(Ok(CommandResult::Ok));
            }
        });
        let e = dialog_resume(&store, &b, &tx, "local", "opencode", "ses_a", "go")
            .await
            .unwrap_err();
        assert!(
            e.contains("unexpected answer"),
            "a resume door answered with something else: {e}"
        );
        assert!(
            store.live_resume_tasks().unwrap().is_empty(),
            "no queued task — nothing to track"
        );
    }

    /// A unique store per test — a shared temp path leaks rows between tests.
    fn test_store(tag: &str) -> Store {
        let dir = std::env::temp_dir().join(format!(
            "drover-tasks-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        Store::load(dir.join("t.db"))
    }

    // --- the stop door (0.6 slice 18): cancel the task the app queued -------

    async fn expect_task_cancel(
        mut rx: tokio::sync::mpsc::Receiver<UiRequest>,
        want_task: &str,
        reply: CommandResult,
    ) {
        let req = rx.recv().await.expect("the wire call must arrive");
        match req {
            UiRequest::Cmd {
                agent,
                cmd,
                reply: back,
            } => {
                assert_eq!(agent, "local", "the cancel rides to the dialog's host");
                match cmd {
                    Command::TaskCancel { id } => assert_eq!(id, want_task),
                    other => panic!("expected TaskCancel, got {other:?}"),
                }
                let _ = back.send(Ok(reply));
            }
            _other => panic!("expected a Cmd, not another request kind"),
        }
    }

    #[tokio::test]
    async fn dialog_cancel_accepts_both_honest_stop_answers() {
        let b = crate::board::shared();
        {
            let mut w = b.write().await;
            w.agents.push(agent("local-id", "local", true));
        }
        // The host echoes the cancelled task back — the cancel caught a
        // live task (the engine's own "both are stops" rule).
        let (tx, rx) = tokio::sync::mpsc::channel(4);
        let echoed = CommandResult::Task {
            task: serde_json::from_value(serde_json::json!({
                "id": "task-777", "prompt": "carry on", "status": "running",
                "exit_code": null, "created_at": 1
            }))
            .unwrap(),
        };
        let reader = tokio::spawn(expect_task_cancel(rx, "task-777", echoed));
        dialog_cancel(&b, &tx, "local", "task-777")
            .await
            .expect("an echoed task is a stop");
        reader.await.expect("the responder must not panic");
        // Ok — the task was already gone — is the same verdict.
        let (tx, rx) = tokio::sync::mpsc::channel(4);
        let reader = tokio::spawn(expect_task_cancel(rx, "task-778", CommandResult::Ok));
        dialog_cancel(&b, &tx, "local", "task-778")
            .await
            .expect("already-gone is a stop, not an error");
        reader.await.expect("the responder must not panic");
    }

    #[tokio::test]
    async fn dialog_cancel_refuses_a_send_only_host_before_the_wire() {
        let b = crate::board::shared();
        {
            let mut w = b.write().await;
            w.agents.push(agent("so-id", "so", false));
        }
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        let err = dialog_cancel(&b, &tx, "so", "task-9").await.unwrap_err();
        assert!(err.contains("send-only"), "{err}");
        assert!(rx.try_recv().is_err(), "send-only is never addressed");
    }

    #[tokio::test]
    async fn dialog_cancel_carries_a_mismatched_reply_as_an_honest_error() {
        let b = crate::board::shared();
        {
            let mut w = b.write().await;
            w.agents.push(agent("local-id", "local", true));
        }
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        tokio::spawn(async move {
            if let Some(UiRequest::Cmd { reply, .. }) = rx.recv().await {
                let _ = reply.send(Ok(CommandResult::TaskQueued { id: "t".into() }));
            }
        });
        let e = dialog_cancel(&b, &tx, "local", "task-9").await.unwrap_err();
        assert!(
            e.contains("unexpected answer"),
            "a stop door answered with something else: {e}"
        );
    }

    // --- the row Stop door (0.18 piece 4): end the session itself ---------

    async fn expect_session_terminate(
        mut rx: tokio::sync::mpsc::Receiver<UiRequest>,
        want_id: &str,
        reply: CommandResult,
    ) {
        let req = rx.recv().await.expect("the wire call must arrive");
        match req {
            UiRequest::Cmd {
                agent,
                cmd,
                reply: back,
            } => {
                assert_eq!(agent, "local", "the stop rides to the dialog's host");
                match cmd {
                    Command::SessionTerminate { id } => assert_eq!(id, want_id),
                    other => panic!("expected SessionTerminate, got {other:?}"),
                }
                let _ = back.send(Ok(reply));
            }
            _other => panic!("expected a Cmd, not another request kind"),
        }
    }

    #[tokio::test]
    async fn session_terminate_carries_the_hosts_ok_as_the_stop() {
        let b = crate::board::shared();
        {
            let mut w = b.write().await;
            w.agents.push(agent("local-id", "local", true));
        }
        // The host's Ok IS the stop: its terminate killed the session's
        // process (or found it already gone — the same verdict).
        let (tx, rx) = tokio::sync::mpsc::channel(4);
        let reader = tokio::spawn(expect_session_terminate(rx, "ses-9", CommandResult::Ok));
        session_terminate(&b, &tx, "local", "ses-9")
            .await
            .expect("the host's Ok is the stop");
        reader.await.expect("the responder must not panic");
    }

    #[tokio::test]
    async fn session_terminate_refuses_a_send_only_host_before_the_wire() {
        let b = crate::board::shared();
        {
            let mut w = b.write().await;
            w.agents.push(agent("so-id", "so", false));
        }
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        let err = session_terminate(&b, &tx, "so", "ses-9").await.unwrap_err();
        assert!(err.contains("send-only"), "{err}");
        assert!(rx.try_recv().is_err(), "send-only is never addressed");
    }

    #[tokio::test]
    async fn session_terminate_carries_a_mismatched_reply_as_an_honest_error() {
        let b = crate::board::shared();
        {
            let mut w = b.write().await;
            w.agents.push(agent("local-id", "local", true));
        }
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        tokio::spawn(async move {
            if let Some(UiRequest::Cmd { reply, .. }) = rx.recv().await {
                let _ = reply.send(Ok(CommandResult::TaskQueued { id: "t".into() }));
            }
        });
        let e = session_terminate(&b, &tx, "local", "ses-9")
            .await
            .unwrap_err();
        assert!(
            e.contains("unexpected answer"),
            "a stop door answered with something else: {e}"
        );
    }

    // --- the steer door (0.6 slice 19): a line into the running task -------

    #[tokio::test]
    async fn dialog_steer_injects_the_line_into_the_running_task() {
        let b = crate::board::shared();
        {
            let mut w = b.write().await;
            w.agents.push(agent("local-id", "local", true));
        }
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        tokio::spawn(async move {
            if let Some(UiRequest::Cmd { agent, cmd, reply }) = rx.recv().await {
                assert_eq!(agent, "local");
                match cmd {
                    Command::TaskInput { id, input } => {
                        assert_eq!(id, "task-777");
                        assert_eq!(input, "skip the tests, ship it", "the line rides trimmed");
                    }
                    other => panic!("expected TaskInput, got {other:?}"),
                }
                let _ = reply.send(Ok(CommandResult::Ok));
            }
        });
        dialog_steer(&b, &tx, "local", "task-777", "  skip the tests, ship it  ")
            .await
            .expect("Ok is the host's honest steer answer");
    }

    #[tokio::test]
    async fn dialog_steer_refuses_an_empty_line_before_the_wire() {
        let b = crate::board::shared();
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        for text in ["", "   "] {
            let err = dialog_steer(&b, &tx, "local", "task-777", text)
                .await
                .unwrap_err();
            assert!(
                err.contains("steer text is empty"),
                "the console's own refusal: {err}"
            );
        }
        assert!(rx.try_recv().is_err(), "an empty line never asks the wire");
    }

    #[tokio::test]
    async fn dialog_steer_refuses_a_send_only_host_before_the_wire() {
        let b = crate::board::shared();
        {
            let mut w = b.write().await;
            w.agents.push(agent("so-id", "so", false));
        }
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        let err = dialog_steer(&b, &tx, "so", "task-777", "go")
            .await
            .unwrap_err();
        assert!(err.contains("send-only"), "{err}");
        assert!(rx.try_recv().is_err(), "send-only is never addressed");
    }

    #[tokio::test]
    async fn dialog_steer_carries_a_mismatched_reply_as_an_honest_error() {
        let b = crate::board::shared();
        {
            let mut w = b.write().await;
            w.agents.push(agent("local-id", "local", true));
        }
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        tokio::spawn(async move {
            if let Some(UiRequest::Cmd { reply, .. }) = rx.recv().await {
                let _ = reply.send(Ok(CommandResult::TaskQueued { id: "t".into() }));
            }
        });
        let e = dialog_steer(&b, &tx, "local", "task-777", "go")
            .await
            .unwrap_err();
        assert!(
            e.contains("unexpected answer"),
            "a steer door answered with something else: {e}"
        );
    }

    // --- the verify journal (0.4): the WHY behind the verdict ---------------
    fn ev(kind: &str, detail: &str, at: u64) -> crate::store::Event {
        crate::store::Event {
            at,
            kind: kind.into(),
            reference: "w-v".into(),
            detail: detail.into(),
        }
    }

    #[test]
    fn verify_journal_lines_render_the_recorded_passes() {
        let none = vec![ev("fired", "task t1", 1)];
        assert!(
            verify_journal_lines(&none).is_empty(),
            "no verify events — no section, not an empty header"
        );

        let one = vec![
            ev("fired", "task t1", 1),
            ev("verify", "$ test -f /nope\nexit 1\nstderr: missing", 2),
        ];
        let lines = verify_journal_lines(&one);
        assert_eq!(lines.len(), 5, "blank + header + the pass's lines");
        assert_eq!(lines[1], "── verify journal ──");
        assert!(lines.iter().any(|l| l.contains("exit 1")));
        assert!(lines.iter().any(|l| l.contains("stderr: missing")));

        let two = vec![
            ev("verify", "$ ls\nexit 0\nout", 1),
            ev("verify", "$ ls /nope\nexit 2", 2),
        ];
        let lines2 = verify_journal_lines(&two);
        assert_eq!(lines2.len(), 8, "each pass rides after a blank line");
        assert_eq!(lines2[1], "── verify journal ──");
        assert!(lines2[7].contains("exit 2"), "the second pass is its own");
    }

    /// Wave 1039: each pass names WHEN it ran — a verify-loop records
    /// IDENTICAL evidence per iteration (same command, same exit), and
    /// two stacked `exit 1` blocks read as one accident. The stamp is
    /// `drover log`'s currency (the operator's HH:MM:SS, wave 1421) on
    /// the pass's `$`-line; an evidence-less pass paints nothing (no
    /// header, no orphan stamp).
    #[test]
    fn verify_passes_carry_their_wall_clock_the_loop_reads_its_rhythm() {
        let two = vec![
            // Real-ms currency (the cli age_stamp_in pin's epoch): pass one
            // at 12:02:05, pass two at 12:02:08 — distinct stamps (offset 0,
            // the UTC clock the pins speak).
            ev("verify", "$ ls\nexit 0\nout", 1_796_904_125_000),
            ev("verify", "$ ls /nope\nexit 2", 1_796_904_128_000),
        ];
        let lines = verify_journal_lines_in(&two, 0);
        assert!(
            lines[2] == "[12:02:05] $ ls",
            "the first pass's command carries its stamp: {}",
            lines[2]
        );
        assert!(
            lines[3] == "exit 0",
            "the stamp touches the `$`-line only: {}",
            lines[3]
        );
        assert!(
            lines[6] == "[12:02:08] $ ls /nope",
            "the second pass's command carries ITS stamp: {}",
            lines[6]
        );
        // The operator's hour (wave 1421, live): the same passes on an
        // EET wall (+7200 s) read two hours later — evidence correlates
        // against the wall clock, not UTC's.
        let local = verify_journal_lines_in(&two, 7_200);
        assert!(
            local[2] == "[14:02:05] $ ls",
            "the pass stamps speak the operator's clock: {}",
            local[2]
        );

        // An evidence-less pass stamps nothing — an orphan `[..]` alone
        // would promise evidence that isn't there.
        let bare = vec![ev("verify", "", 7)];
        assert!(
            verify_journal_lines_in(&bare, 0).is_empty(),
            "no lines to stamp — no section, no orphan stamp"
        );
    }

    #[test]
    fn verify_journal_reads_the_store_and_a_miss_stays_empty() {
        let wf = fired_wf("w-v", "local", Some("task-9"));
        let store = store_with(&wf);
        store
            .record(
                "verify",
                "w-v",
                "$ echo MARKER-669-VERIFY\nexit 0\nMARKER-669-VERIFY",
            )
            .unwrap();
        store
            .record("verify", "w-v", "$ test -f /nope\nexit 1")
            .unwrap();
        let lines = verify_journal(&store, "w-v");
        assert_eq!(
            lines[1], "── verify journal ──",
            "the header is the console's word"
        );
        assert!(
            lines.iter().any(|l| l.contains("MARKER-669-VERIFY")),
            "the pass's evidence rides verbatim"
        );
        assert!(
            lines.iter().any(|l| l.contains("exit 1")),
            "every recorded pass rides, oldest first"
        );
        assert!(
            verify_journal(&store, "w-ghost").is_empty(),
            "a workflow without a journal reads empty — honest, not an error"
        );
    }
}
