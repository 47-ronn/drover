//! The terminal pipeline's pure layer (BACKLOG 0.3, slice 1): the pane
//! screens the poller already peeks ride to the fronts as compozy
//! terminal-wire **v3 frames** — the OPERATION vocabulary is the wire's
//! (`output`, `exit`; MIT, copied by the epic's rule), the transport is
//! front-native (Tauri events, JSON). One truth, every front: the app
//! emits on change only, the webview renders what arrives — no second
//! poller anywhere, no private sockets.

use crate::{board::SharedBoard, panes::PaneCache, UiRequest};
use serde::Serialize;
use std::collections::HashMap;

/// A server→front terminal frame (compozy.terminal.v3 server ops, the
/// subset this stage speaks). `output` is a FULL screen every time —
/// tmux capture is the truth, the front replaces, never merges.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum TerminalFrame {
    /// The pane's visible screen (`PaneRead`, history 0).
    Output {
        /// The tmux target (`session:window.pane`) — the pane's address.
        target: String,
        /// The captured screen text verbatim.
        data: String,
    },
    /// The pane is gone (session closed, host left): the front drops its
    /// buffer — a dead pane's last screen is a lie.
    Exit {
        /// The tmux target that disappeared.
        target: String,
    },
}

/// Frames for one scan of the pane cache. `output` for every pane whose
/// text differs from the emitter's memory, `exit` for every remembered
/// pane the cache no longer carries. `prev` IS the emitter's memory
/// (target → last emitted text); a `None` screen is a pane whose peek
/// has not come around yet — alive, silent, never an exit.
#[must_use]
pub fn output_frames(
    prev: &mut HashMap<String, String>,
    seen: &[(String, Option<String>)],
) -> Vec<TerminalFrame> {
    let mut frames = Vec::new();
    for (target, text) in seen {
        if let Some(data) = text {
            if prev.get(target) != Some(data) {
                frames.push(TerminalFrame::Output {
                    target: target.clone(),
                    data: data.clone(),
                });
                prev.insert(target.clone(), data.clone());
            }
        }
    }
    let live: std::collections::HashSet<&String> = seen
        .iter()
        .filter_map(|(t, text)| text.as_ref().map(|_| t))
        .collect();
    let mut gone: Vec<String> = prev
        .keys()
        .filter(|t| !live.contains(*t))
        .cloned()
        .collect();
    gone.sort();
    for target in gone {
        prev.remove(&target);
        frames.push(TerminalFrame::Exit { target });
    }
    frames
}

/// The pollable agent NAME that owns `target`, resolved from the roster
/// and cache. The one guard walk both terminal doors share: a send-only
/// host runs nothing (its cached rows are never addressed), and a target
/// nobody polls is an honest error, not a wire call into the void.
async fn owner_of(board: &SharedBoard, panes: &PaneCache, target: &str) -> Result<String, String> {
    let b = board.read().await;
    let agent = b
        .agents
        .iter()
        .filter(|a| crate::panes::pollable(a.accepts_commands))
        .find_map(|a| {
            panes
                .panes_of(&a.id)
                .iter()
                .find(|p| p.target == target)
                .map(|_| a.name.clone())
        });
    agent.ok_or_else(|| format!("unknown pane {target} — not polled (send-only hosts run nothing)"))
}

/// The terminal's typing door (0.3 slice 2 — input): keys for a pane go
/// to its agent through the UiRequest channel — the console's contract,
/// never a socket of our own. The bound is the console's user-verb bound
/// (2 s, BACKLOG #15) — a stalled host drops the keys, the caller hears
/// about it. The guards are [`owner_of`]'s: a send-only host is never
/// addressed, and a target nobody polls is an honest error, not a wire
/// call into the void.
pub async fn pane_send(
    board: &SharedBoard,
    panes: &PaneCache,
    req: &tokio::sync::mpsc::Sender<UiRequest>,
    target: &str,
    text: &str,
    keys: Option<&str>,
) -> Result<(), String> {
    let agent = owner_of(board, panes, target).await?;
    match crate::models::run_bounded_async(
        req,
        &agent,
        crate::remote_agents_shared::Command::PaneSend {
            target: target.to_string(),
            text: text.to_string(),
            enter: false,
            keys: keys.map(String::from),
        },
        std::time::Duration::from_secs(2),
    )
    .await
    {
        Ok(crate::remote_agents_shared::CommandResult::Ok) => Ok(()),
        Ok(_) => Err(format!("unexpected reply for {target}")),
        Err(e) => Err(e.to_string()),
    }
}

/// The terminal's history door (0.3 slice 3 — scrollback): `PaneRead`
/// with `history` lines, the same wired read the console's scrolled
/// screen makes (`cmd_bg`, 2 s). The guards are `pane_send`'s verbatim —
/// one `owner_of` walk — and the text rides back whole: tmux capture is
/// the truth, the front freezes on it and never merges.
pub async fn pane_scrollback(
    board: &SharedBoard,
    panes: &PaneCache,
    req: &tokio::sync::mpsc::Sender<UiRequest>,
    target: &str,
    history: u32,
) -> Result<String, String> {
    let agent = owner_of(board, panes, target).await?;
    match crate::models::run_bounded_async(
        req,
        &agent,
        crate::remote_agents_shared::Command::PaneRead {
            target: target.to_string(),
            history,
        },
        std::time::Duration::from_secs(2),
    )
    .await
    {
        Ok(crate::remote_agents_shared::CommandResult::PaneText { text }) => Ok(text),
        Ok(_) => Err(format!("unexpected reply for {target}")),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote_agents_shared::{AgentInfo, AgentMode, Command, CommandResult};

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

    fn cached(target: &str) -> crate::panes::CachedPane {
        crate::panes::CachedPane {
            target: target.into(),
            window: "ra:0.0".into(),
            command: "bash".into(),
            state: None,
            last_text: None,
            last_change: None,
        }
    }

    /// One responder: asserts the request's shape, answers `Ok`.
    async fn expect_pane_send(
        mut rx: tokio::sync::mpsc::Receiver<UiRequest>,
        want_agent: &str,
        want_target: &str,
        want_text: &str,
        want_keys: Option<&str>,
    ) {
        let req = rx.recv().await.expect("the wire call must arrive");
        match req {
            UiRequest::Cmd { agent, cmd, reply } => {
                assert_eq!(agent, want_agent, "the request rides to the OWNER by name");
                match cmd {
                    Command::PaneSend {
                        target,
                        text,
                        enter,
                        keys,
                    } => {
                        assert_eq!(target, want_target);
                        assert_eq!(text, want_text);
                        assert!(!enter, "the front's Enter is the tmux key name");
                        assert_eq!(keys.as_deref(), want_keys);
                    }
                    other => panic!("expected PaneSend, got {other:?}"),
                }
                let _ = reply.send(Ok(CommandResult::Ok));
            }
            _other => panic!("expected a Cmd, not another request kind"),
        }
    }

    #[tokio::test]
    async fn pane_send_addresses_the_owning_agent_by_name() {
        let b = crate::board::shared();
        let pc = PaneCache::default();
        let (tx, rx) = tokio::sync::mpsc::channel(4);
        {
            let mut w = b.write().await;
            w.agents.push(agent("local-id", "local", true));
        }
        pc.set("local-id", vec![cached("ra:0.0")]);
        let reader = tokio::spawn(expect_pane_send(
            rx,
            "local",
            "ra:0.0",
            "ls -l",
            Some("BSpace"),
        ));
        let r = pane_send(&b, &pc, &tx, "ra:0.0", "ls -l", Some("BSpace")).await;
        reader.await.expect("the responder must not panic");
        assert!(r.is_ok(), "an Ok reply is Ok: {r:?}");
    }

    #[tokio::test]
    async fn pane_send_refuses_an_unknown_target_without_touching_the_wire() {
        let b = crate::board::shared();
        let pc = PaneCache::default();
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        let r = pane_send(&b, &pc, &tx, "ghost:0.0", "x", None).await;
        assert!(r.is_err(), "{r:?}");
        assert!(r.unwrap_err().contains("ghost:0.0"));
        assert!(
            rx.try_recv().is_err(),
            "an unknown pane never produces a wire call"
        );
    }

    #[tokio::test]
    async fn pane_send_refuses_send_only_hosts_even_with_cached_rows() {
        let b = crate::board::shared();
        let pc = PaneCache::default();
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        {
            let mut w = b.write().await;
            w.agents.push(agent("so-id", "so", false));
        }
        pc.set("so-id", vec![cached("so:0.0")]);
        let r = pane_send(&b, &pc, &tx, "so:0.0", "x", None).await;
        assert!(r.is_err(), "{r:?}");
        assert!(rx.try_recv().is_err(), "send-only is never addressed");
    }

    #[tokio::test]
    async fn pane_send_carries_the_peer_error_verbatim() {
        let b = crate::board::shared();
        let pc = PaneCache::default();
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        {
            let mut w = b.write().await;
            w.agents.push(agent("local-id", "local", true));
        }
        pc.set("local-id", vec![cached("ra:0.0")]);
        let err = "engine busy (agent local's request lane is full)";
        tokio::spawn(async move {
            if let Some(UiRequest::Cmd { reply, .. }) = rx.recv().await {
                let _ = reply.send(Err(err.into()));
            }
        });
        let r = pane_send(&b, &pc, &tx, "ra:0.0", "x", None).await;
        assert_eq!(r.unwrap_err(), err, "the wire's words are not renamed");
    }

    // --- the history door (0.3 slice 3) --------------------------------------

    /// One responder: asserts the PaneRead's shape, answers `PaneText`.
    async fn expect_pane_read(
        mut rx: tokio::sync::mpsc::Receiver<UiRequest>,
        want_agent: &str,
        want_target: &str,
        want_history: u32,
    ) -> String {
        let req = rx.recv().await.expect("the wire call must arrive");
        match req {
            UiRequest::Cmd { agent, cmd, reply } => {
                assert_eq!(agent, want_agent, "the read rides to the OWNER by name");
                match cmd {
                    Command::PaneRead { target, history } => {
                        assert_eq!(target, want_target);
                        assert_eq!(history, want_history);
                    }
                    other => panic!("expected PaneRead, got {other:?}"),
                }
                let text = format!("old-{want_history}\nscreen");
                let _ = reply.send(Ok(CommandResult::PaneText { text: text.clone() }));
                text
            }
            _other => panic!("expected a Cmd, not another request kind"),
        }
    }

    #[tokio::test]
    async fn pane_scrollback_addresses_the_owner_and_asks_for_history() {
        let b = crate::board::shared();
        let pc = PaneCache::default();
        let (tx, rx) = tokio::sync::mpsc::channel(4);
        {
            let mut w = b.write().await;
            w.agents.push(agent("local-id", "local", true));
        }
        pc.set("local-id", vec![cached("ra:0.0")]);
        let reader = tokio::spawn(expect_pane_read(rx, "local", "ra:0.0", 400));
        let r = pane_scrollback(&b, &pc, &tx, "ra:0.0", 400).await;
        let text = reader.await.expect("the responder must not panic");
        assert_eq!(r.unwrap(), text, "the captured text rides back whole");
    }

    #[tokio::test]
    async fn pane_scrollback_refuses_an_unknown_target_without_touching_the_wire() {
        let b = crate::board::shared();
        let pc = PaneCache::default();
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        let r = pane_scrollback(&b, &pc, &tx, "ghost:0.0", 400).await;
        assert!(r.is_err(), "{r:?}");
        assert!(r.unwrap_err().contains("ghost:0.0"));
        assert!(
            rx.try_recv().is_err(),
            "an unknown pane never produces a wire call"
        );
    }

    #[tokio::test]
    async fn pane_scrollback_refuses_send_only_hosts() {
        let b = crate::board::shared();
        let pc = PaneCache::default();
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        {
            let mut w = b.write().await;
            w.agents.push(agent("so-id", "so", false));
        }
        pc.set("so-id", vec![cached("so:0.0")]);
        let r = pane_scrollback(&b, &pc, &tx, "so:0.0", 400).await;
        assert!(r.is_err(), "{r:?}");
        assert!(rx.try_recv().is_err(), "send-only is never addressed");
    }

    #[tokio::test]
    async fn pane_scrollback_carries_the_peer_error_verbatim() {
        let b = crate::board::shared();
        let pc = PaneCache::default();
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        {
            let mut w = b.write().await;
            w.agents.push(agent("local-id", "local", true));
        }
        pc.set("local-id", vec![cached("ra:0.0")]);
        let err = "engine busy (agent local's request lane is full)";
        tokio::spawn(async move {
            if let Some(UiRequest::Cmd { reply, .. }) = rx.recv().await {
                let _ = reply.send(Err(err.into()));
            }
        });
        let r = pane_scrollback(&b, &pc, &tx, "ra:0.0", 400).await;
        assert_eq!(r.unwrap_err(), err, "the wire's words are not renamed");
    }

    #[tokio::test]
    async fn pane_scrollback_refuses_a_mismatched_reply() {
        let b = crate::board::shared();
        let pc = PaneCache::default();
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        {
            let mut w = b.write().await;
            w.agents.push(agent("local-id", "local", true));
        }
        pc.set("local-id", vec![cached("ra:0.0")]);
        tokio::spawn(async move {
            if let Some(UiRequest::Cmd { reply, .. }) = rx.recv().await {
                let _ = reply.send(Ok(CommandResult::Ok));
            }
        });
        let r = pane_scrollback(&b, &pc, &tx, "ra:0.0", 400).await;
        let msg = r.unwrap_err();
        assert!(
            msg.contains("unexpected reply"),
            "a history door answered with something else is an error: {msg}"
        );
    }

    // --- the frame layer (0.3 slice 1) --------------------------------------

    fn seen(target: &str, text: Option<&str>) -> (String, Option<String>) {
        (target.into(), text.map(String::from))
    }

    #[test]
    fn the_first_scan_speaks_only_for_seen_screens() {
        let mut prev = HashMap::new();
        let frames = output_frames(
            &mut prev,
            &[seen("ra:0.0", Some("$ ls\nbuild")), seen("ra:0.1", None)],
        );
        assert_eq!(frames.len(), 1, "an unseen screen is silent, not an exit");
        match &frames[0] {
            TerminalFrame::Output { target, data } => {
                assert_eq!(target, "ra:0.0");
                assert_eq!(data, "$ ls\nbuild");
            }
            other => panic!("expected output, got {other:?}"),
        }
    }

    #[test]
    fn a_quiet_screen_emits_nothing_twice() {
        let mut prev = HashMap::new();
        assert_eq!(
            output_frames(&mut prev, &[seen("ra:0.0", Some("busy"))]).len(),
            1
        );
        assert_eq!(
            output_frames(&mut prev, &[seen("ra:0.0", Some("busy"))]).len(),
            0,
            "the same screen is not re-emitted: a quiet fleet stays quiet"
        );
        assert_eq!(
            output_frames(&mut prev, &[seen("ra:0.0", Some("done"))]).len(),
            1,
            "changed text speaks once with the new words"
        );
    }

    #[test]
    fn a_vanished_pane_exits_exactly_once() {
        let mut prev = HashMap::new();
        let _ = output_frames(&mut prev, &[seen("ra:0.0", Some("hi"))]);
        let frames = output_frames(&mut prev, &[]);
        assert_eq!(
            frames,
            vec![TerminalFrame::Exit {
                target: "ra:0.0".into()
            }]
        );
        assert!(
            output_frames(&mut prev, &[]).is_empty(),
            "the memory drops it: no exit spam after the goodbye"
        );
    }

    #[test]
    fn an_unseen_sibling_never_disturbs_a_tracked_pane() {
        // A never-peeked pane rides along as None — silent, and its
        // presence must not trip the exit sweep for a tracked pane.
        let mut prev = HashMap::new();
        let fleet = [seen("a:0.0", Some("hi")), seen("a:0.1", None)];
        assert_eq!(output_frames(&mut prev, &fleet).len(), 1);
        assert!(
            output_frames(&mut prev, &fleet).is_empty(),
            "the unseen sibling stays silent; the tracked pane is not exited"
        );
    }

    #[test]
    fn the_wire_word_is_compozy_v3() {
        let f = TerminalFrame::Output {
            target: "ra:0.0".into(),
            data: "x".into(),
        };
        assert_eq!(
            serde_json::to_string(&f).unwrap(),
            r#"{"op":"output","target":"ra:0.0","data":"x"}"#,
            "the frame's JSON shape is the v3 server op vocabulary"
        );
        let f = TerminalFrame::Exit {
            target: "ra:0.0".into(),
        };
        assert_eq!(
            serde_json::to_string(&f).unwrap(),
            r#"{"op":"exit","target":"ra:0.0"}"#,
        );
    }
}
