//! The terminal pipeline's pure layer (BACKLOG 0.3, slice 1): the pane
//! screens the poller already peeks ride to the fronts as compozy
//! terminal-wire **v3 frames** — the OPERATION vocabulary is the wire's
//! (`output`, `exit`; MIT, copied by the epic's rule), the transport is
//! front-native (Tauri events, JSON). One truth, every front: the app
//! emits on change only, the webview renders what arrives — no second
//! poller anywhere, no private sockets.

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

#[cfg(test)]
mod tests {
    use super::*;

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
