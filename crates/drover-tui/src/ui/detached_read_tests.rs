//! Wave 748 — the last pane reads leave the console thread: the switch
//! fill clears at press and lands from the read worker; a screen read
//! only lands while the operator is on that pane and never under copy
//! mode's pin; a silent switch parks nothing and resurrects nothing.

use super::direct_mode_tests::{agent, ui_with_engine, FakePaneAnswers};
use super::freeze_tests::{pane_of, ui_on_engine};
use super::*;
use drover_core::remote_agents_shared::PaneInfo;

/// The park-law ceiling (detached_verb_tests wording): «instant» means
/// «not a multi-second park» — 3 s survives a loaded machine and still
/// speaks every wire bound (10 s–60 s) red.
const PARK_CEILING: std::time::Duration = std::time::Duration::from_secs(3);

fn pane(target: &str, window: &str) -> PaneInfo {
    PaneInfo {
        target: target.into(),
        pane_id: target.into(),
        session: "ra".into(),
        window: window.into(),
        command: "bash".into(),
        dead: false,
    }
}

/// The switch clears at press (no alien frame under the new header)
/// and never parks; the fresh strip lands from the read worker.
#[test]
fn select_agent_clears_at_press_and_fills_from_the_drain() {
    let (mut ui, _cap) = ui_with_engine();
    {
        let mut b = ui.board.blocking_write();
        b.agents = vec![agent("local"), agent("kkk")];
    }
    ui.record_sel(0);
    let _answers = FakePaneAnswers::panes(vec![pane("ra:build.0", "build")]);
    let t0 = std::time::Instant::now();
    ui.select_agent(1);
    assert!(
        t0.elapsed() < PARK_CEILING,
        "the agent switch must not park on the wire"
    );
    assert_eq!(ui.agent_name(), "kkk", "the switch happened");
    assert!(
        ui.panes.is_empty() && ui.screen.is_empty(),
        "local's strip/screen cleared at press, not at reply"
    );
    // The strip lands from the read worker — owned by kkk now.
    ui.drain_until(&|ui| !ui.panes.is_empty());
    assert_eq!(
        ui.panes
            .iter()
            .map(|p| p.target.as_str())
            .collect::<Vec<_>>(),
        ["ra:build.0"],
        "the fresh strip is kkk's, not local's"
    );
    assert_eq!(
        ui.strip_host.as_deref(),
        Some("id-kkk"), // the strip speaks ids (wave 912)
        "ownership moved"
    );
}

/// A silent host: the switch parks nothing, the cleared surface holds
/// (no resurrection when the read finally fails), and the next tick
/// re-asks.
#[test]
fn a_silent_switch_never_parks_and_holds_no_alien_frame() {
    let panes = vec![pane_of("ra:0.0"), pane_of("ra:1.0")];
    let (mut ui, _seen, _targets) = ui_on_engine(panes, true); // stall
    ui.screen = "the last screen we had".into();
    let t0 = std::time::Instant::now();
    ui.select_agent(0);
    assert!(
        t0.elapsed() < PARK_CEILING,
        "the switch cleared instead of parking on the stalled read"
    );
    assert!(
        ui.panes.is_empty() && ui.screen.is_empty(),
        "the alien frame went at press — the empty strip IS the honest state"
    );
    std::thread::sleep(std::time::Duration::from_millis(80));
    ui.drain_jobs();
    assert!(
        ui.panes.is_empty() && ui.screen.is_empty(),
        "a failed read brings nothing back — no news, no resurrection"
    );
}

/// A screen read lands only while the operator is still on that pane:
/// a late answer for a pane the operator left drops — another pane's
/// text never hangs under this header. Driven by drain injections so
/// the landing order is deterministic.
#[test]
fn a_screen_read_lands_only_while_the_operator_is_on_the_pane() {
    let (mut ui, _cap) = ui_with_engine();
    let mut second = pane("ra:second.0", "second");
    second.window = "second".into();
    ui.apply_pane_list(vec![pane("ra:test.0", "test"), second.clone()]);
    ui.select_pane(0); // the operator sits on ra:test.0; screen cleared
                       // The operator moves to the second pane BEFORE the first read lands.
    ui.select_pane(1);
    ui.job_tx
        .send(JobDone::Read {
            kind: ReadKind::Screen {
                target: "ra:test.0".into(),
                history: 0,
            },
            agent: "local".into(),
            outcome: Ok(drover_core::remote_agents_shared::CommandResult::PaneText {
                text: "late text for the first pane".into(),
            }),
        })
        .unwrap();
    ui.drain_jobs();
    assert!(
        ui.screen.is_empty(),
        "late text for a pane the operator left lands nowhere"
    );
    // The read for the pane the operator IS on fills the screen.
    ui.job_tx
        .send(JobDone::Read {
            kind: ReadKind::Screen {
                target: "ra:second.0".into(),
                history: 0,
            },
            agent: "local".into(),
            outcome: Ok(drover_core::remote_agents_shared::CommandResult::PaneText {
                text: "the second pane's screen".into(),
            }),
        })
        .unwrap();
    ui.drain_jobs();
    assert_eq!(ui.screen, "the second pane's screen");
}

/// Copy mode pins its snapshot: a read already in flight when the mode
/// was entered must not swap the text under the cursor. The activity
/// marks still take the fresh text (per-pane data, not the surface).
#[test]
fn copy_mode_pin_survives_an_in_flight_screen_read() {
    let (mut ui, _cap) = ui_with_engine();
    ui.select_pane(0); // the screen cleared; a read is in flight
    ui.copy = Some(CopyState {
        cursor: crate::copy_mode::Pos { row: 0, col: 0 },
        anchor: None,
        linewise: false,
    });
    // The in-flight read lands while the mode is pinned.
    ui.job_tx
        .send(JobDone::Read {
            kind: ReadKind::Screen {
                target: "ra:test.0".into(),
                history: 0,
            },
            agent: "local".into(),
            outcome: Ok(drover_core::remote_agents_shared::CommandResult::PaneText {
                text: "late text".into(),
            }),
        })
        .unwrap();
    ui.drain_jobs();
    assert_eq!(
        ui.pane_activity
            // the activity map keys ids (wave 912): canon("local") = id-local
            .get("id-local\u{0}ra:test.0")
            .map(|a| a.last_text.as_str()),
        Some("late text"),
        "the marks still take the fresh text"
    );
    assert!(
        ui.screen.is_empty(),
        "the pinned copy surface did not swap under the cursor"
    );
}

/// The kill ack speaks from the drain and the strip follows from the
/// read worker — the old inline refresh parked the drain 2×2 s on a
/// silent host.
#[test]
fn the_kill_ack_kicks_the_list_and_never_parks_the_drain() {
    let (mut ui, _cap) = ui_with_engine();
    let _answers =
        FakePaneAnswers::panes(vec![pane("ra:rest.0", "rest")]).with_text("rest's screen");
    ui.apply_pane_list(vec![pane("ra:shell.0", "shell"), pane("ra:rest.0", "rest")]);
    ui.pane_idx = 0;
    ui.job_tx
        .send(JobDone::Sent {
            kind: SendKind::KillPane {
                agent: "local".into(),
                target: "ra:shell.0".into(),
            },
            agent: "local".into(),
            result: Ok(drover_core::remote_agents_shared::CommandResult::Ok),
            screen: None,
        })
        .unwrap();
    let t0 = std::time::Instant::now();
    ui.drain_until_toast("killed ra:shell.0 on local");
    assert!(
        t0.elapsed() < PARK_CEILING,
        "the drain speaks at once — no wire bound inside drain_jobs"
    );
    // The follow-up list lands: the killed pane is gone, the selection
    // clamped, the screen follows with the fresh pane's text.
    ui.drain_until(&|ui| !ui.screen.is_empty());
    assert_eq!(ui.panes[0].target, "ra:rest.0", "the killed pane dropped");
    assert_eq!(ui.pane_idx, 0, "the selection clamped into the fresh list");
    assert_eq!(ui.screen, "rest's screen", "the screen followed the strip");
}

/// Wave 857, live find: the kill ack drops the pane LOCALLY. The last
/// pane's kill exits the host's tmux server — every later pane-list
/// errs — and the poll's keep-on-error rule (725) would keep the ghost
/// and its aim alive forever. The ack is our own action's fact; the
/// wire's list that follows merely confirms and cannot resurrect.
#[test]
fn the_kill_ack_drops_the_pane_locally_a_dead_pane_list_cannot_keep_the_ghost() {
    let (mut ui, _cap) = ui_with_engine();
    // The fixture GUARD, not just the statics: the wire answers are
    // process-global and parallel tests bleed into each other. An
    // empty fixture = the dead-tmux answer (plain Ok = "no list") for
    // every PaneList, faithfully, and the neighbours are locked out.
    let _wire = FakePaneAnswers::panes(vec![]);
    ui.apply_pane_list(vec![pane("ra:shell.0", "shell")]);
    assert_eq!(ui.panes.len(), 1);
    ui.screen = "dead pane's last words".to_string();
    ui.job_tx
        .send(JobDone::Sent {
            kind: SendKind::KillPane {
                agent: "local".into(),
                target: "ra:shell.0".into(),
            },
            agent: "local".into(),
            result: Ok(drover_core::remote_agents_shared::CommandResult::Ok),
            screen: None,
        })
        .unwrap();
    ui.drain_until_toast("killed ra:shell.0 on local");
    assert!(
        ui.panes.is_empty(),
        "the ghost must drop at ack, not on the wire"
    );
    assert!(ui.pane_sel.is_none(), "the aim let go of the dead pane");
    assert!(
        ui.screen.is_empty(),
        "the dead pane's text may not hang under the header"
    );
    // The failing refresh lands — and cannot resurrect the ghost.
    std::thread::sleep(std::time::Duration::from_millis(150));
    ui.drain_jobs();
    assert!(
        ui.panes.is_empty(),
        "the keep-on-error rule must not bring the killed pane back"
    );
}

/// The tick's pane-list poll on a stalled host: enqueue and return.
#[test]
fn the_tick_poll_enqueues_and_returns_at_once_on_a_stalling_host() {
    let panes = vec![pane_of("ra:0.0")];
    let (mut ui, _seen, _targets) = ui_on_engine(panes, true); // stall
    let t0 = std::time::Instant::now();
    ui.poll_panes();
    assert!(
        t0.elapsed() < PARK_CEILING,
        "the ~10 s tick poll must not park the loop on the wire"
    );
}

/// BACKLOG #81 (found live in 1397): ONE empty Ok behind a pending start
/// collapsed the aimed host's whole subtree and the list never recovered —
/// the same lie as an Err, one door later. Behind the ask the emptiness is
/// no-news: the strip keeps its last honest frame, the ask keeps riding
/// with its patience untouched, and the next HEALTHY list still resolves
/// the ask.
#[test]
fn an_empty_list_behind_a_pending_ask_keeps_the_strip_and_the_ask() {
    let (mut ui, _cap) = ui_with_engine();
    ui.panes = vec![
        pane("ra:shell.0", "0"),
        pane("ra:shell.1", "1"),
        pane("ra:shell.2", "2"),
    ];
    ui.select_pane(1);
    ui.strip_host = Some("id-local".into());
    ui.pending_pane = Some(PendingStart {
        agent: "id-local".into(),
        name: "3".into(),
        was_listed: false,
        polls: 1, // one healthy silent check already spent
    });
    ui.drain_panes("id-local".into(), Ok(vec![]));
    assert_eq!(
        ui.panes.len(),
        3,
        "the empty ok must not flash the strip empty behind the ask"
    );
    assert_eq!(
        ui.pane_sel.as_deref(),
        Some("ra:shell.1"),
        "the aim stood through the emptiness"
    );
    let p = ui.pending_pane.as_ref().expect("the ask still rides");
    assert_eq!(
        p.polls, 1,
        "the emptiness spent no patience — only healthy lists judge"
    );
    // And the ride ends honestly: a healthy list with the pane resolves.
    ui.apply_pane_list(vec![
        pane("ra:shell.0", "0"),
        pane("ra:shell.1", "1"),
        pane("ra:shell.2", "2"),
        pane("ra:shell.3", "3"),
    ]);
    assert_eq!(
        ui.pane_sel.as_deref(),
        Some("ra:shell.3"),
        "the next healthy list still resolved the ask"
    );
}

/// #81, the foreign arm: the pending host answers EMPTY while the
/// operator aims elsewhere — the verdict consumes foreign lists, so the
/// emptiness would count toward "never appeared" behind a living pane.
/// The ask must not spend patience on it.
#[test]
fn an_empty_list_for_the_pending_host_while_aimed_elsewhere_spends_no_patience() {
    let (mut ui, _cap) = ui_with_engine();
    {
        let mut b = ui.board.blocking_write();
        b.agents.push(agent("far"));
    }
    ui.agent_idx = 1; // the operator reads the far host
    ui.strip_host = Some("id-far".into());
    ui.panes = vec![pane("far:shell.0", "0")];
    ui.pending_pane = Some(PendingStart {
        agent: "id-local".into(), // the ask lives on local
        name: "3".into(),
        was_listed: false,
        polls: 0,
    });
    ui.drain_panes("id-local".into(), Ok(vec![]));
    let p = ui.pending_pane.as_ref().expect("the ask still rides");
    assert_eq!(
        p.polls, 0,
        "an empty foreign list must not say 'never appeared' behind a living pane"
    );
    assert_eq!(
        ui.panes.len(),
        1,
        "the aimed strip keeps its own host's frame"
    );
}

/// #81's honest half: with NO ask riding, an empty Ok is authoritative —
/// the panes really died (a kill-session from outside) and the strip
/// follows reality. The guard must not overreach into this case.
#[test]
fn an_empty_list_without_an_ask_still_tells_the_truth() {
    let (mut ui, _cap) = ui_with_engine();
    ui.panes = vec![pane("ra:shell.0", "0"), pane("ra:shell.1", "1")];
    ui.strip_host = Some("id-local".into());
    ui.drain_panes("id-local".into(), Ok(vec![]));
    assert!(
        ui.panes.is_empty(),
        "no ask riding — the empty list is the host's honest word"
    );
    assert!(ui.pane_sel.is_none(), "the aim let go with the panes");
}

/// Wave 749 — the LAST keypress that still waited on the wire: PPage
/// crossing into history re-read with scrollback, and the old inline
/// read parked the key for the 2-s bg bound on a silent host. Now the
/// crossing enqueues; the honest frame on display stands.
#[test]
fn page_into_history_never_parks_and_the_frame_stands() {
    let panes = vec![pane_of("ra:0.0")];
    let (mut ui, _seen, _targets) = ui_on_engine(panes, true); // stall
    ui.screen = (0..25)
        .map(|i| format!("live line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let t0 = std::time::Instant::now();
    ui.scroll_by(10); // 0 -> 10: crosses the live boundary
    assert!(
        t0.elapsed() < PARK_CEILING,
        "the scroll boundary re-read must not park the keypress"
    );
    assert_eq!(ui.scroll, 10, "the scroll happened");
    assert!(
        ui.screen.starts_with("live line 0"),
        "the frame on display stands until the fresh text lands"
    );
    std::thread::sleep(std::time::Duration::from_millis(80));
    ui.drain_jobs();
    assert!(
        ui.screen.starts_with("live line 0"),
        "a failed read brings nothing back — no news, no swap"
    );
}

/// On an alive host the scrolled read lands and the screen grows into
/// the history text.
#[test]
fn the_scrolled_read_lands_and_the_screen_grows() {
    let (mut ui, _cap) = ui_with_engine();
    let history = (0..30)
        .map(|i| format!("history line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let _answers = FakePaneAnswers::text_only(&history);
    ui.screen = (0..25)
        .map(|i| format!("live line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    ui.scroll_by(5); // crosses into history
    ui.drain_until(&|ui| ui.screen.starts_with("history line 0"));
    assert_eq!(ui.history, drover_core::config::DEFAULT_SCROLLBACK);
    assert_eq!(ui.scroll, 5, "the view position survived the landing");
}

// --- the scrolled read's pin (herdr: "stays pinned when you navigate into
// history") ---------------------------------------------------------------

/// The rows the operator sees right now (the paint's own arithmetic).
fn visible_rows(ui: &Ui, vh: usize) -> Vec<String> {
    let all: Vec<&str> = ui.screen.lines().collect();
    let end = all.len() - ui.scroll as usize;
    all[end - vh..end].iter().map(|l| l.to_string()).collect()
}

fn landed_lines(from: usize, to: usize) -> String {
    (from..to)
        .map(|i| format!("l{i}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// A scrolled landing holds the rows the operator reads: the agent printed
/// below, the fresh frame rotates forward, and the pin grows the bottom
/// distance instead of sliding the window over the text.
#[test]
fn a_scrolled_landing_holds_the_rows_the_operator_reads() {
    let (mut ui, _cap) = ui_with_engine();
    let vh = 5;
    ui.screen_h = vh as u16;
    ui.screen = landed_lines(0, 44);
    ui.scroll = 10;
    ui.history = drover_core::config::DEFAULT_SCROLLBACK; // the old frame is scrolled
    let was = visible_rows(&ui, vh as usize);
    // The same world, 3 lines further: the frame rotates, content shifts up.
    let landing = JobDone::Read {
        kind: ReadKind::Screen {
            target: "ra:test.0".into(),
            history: drover_core::config::DEFAULT_SCROLLBACK,
        },
        agent: "local".into(),
        outcome: Ok(drover_core::remote_agents_shared::CommandResult::PaneText {
            text: landed_lines(3, 47),
        }),
    };
    ui.job_tx.send(landing).unwrap();
    ui.drain_jobs();
    assert_eq!(ui.scroll, 13, "the distance grew by the 3 printed lines");
    assert_eq!(
        visible_rows(&ui, vh as usize),
        was,
        "the reading place held through the landing"
    );
}

/// The crossing's FIRST landing (the old frame is still the live screen,
/// history 0) keeps the raw distance it always had — the pin starts once a
/// scrolled frame is on display, and the regime never flips to live.
#[test]
fn the_first_scrolled_frame_keeps_its_raw_distance() {
    let (mut ui, _cap) = ui_with_engine();
    ui.screen = "live frame\nrow\nrow\nrow\nrow".into();
    ui.scroll = 2;
    ui.history = 0; // the live frame — the crossing just happened
    let landing = JobDone::Read {
        kind: ReadKind::Screen {
            target: "ra:test.0".into(),
            history: drover_core::config::DEFAULT_SCROLLBACK,
        },
        agent: "local".into(),
        outcome: Ok(drover_core::remote_agents_shared::CommandResult::PaneText {
            text: (0..30)
                .map(|i| format!("h{i}"))
                .collect::<Vec<_>>()
                .join("\n"),
        }),
    };
    ui.job_tx.send(landing).unwrap();
    ui.drain_jobs();
    assert_eq!(
        ui.scroll, 2,
        "no pin on a live old frame — the raw distance"
    );
    assert!(ui.scroll > 0, "the scrolled regime stays scrolled");
}

/// The anchor gone through the real handler: the reading spot left the
/// wire's memory — the landing pins the frame's oldest rows honestly.
#[test]
fn a_landing_whose_anchor_is_gone_pins_the_oldest_rows() {
    let (mut ui, _cap) = ui_with_engine();
    let vh = 5;
    ui.screen_h = vh as u16;
    ui.screen = landed_lines(0, 44);
    ui.scroll = 10;
    ui.history = drover_core::config::DEFAULT_SCROLLBACK;
    // A wholly different world (the pane was cleared and refilled): no
    // anchor survives.
    let landing = JobDone::Read {
        kind: ReadKind::Screen {
            target: "ra:test.0".into(),
            history: drover_core::config::DEFAULT_SCROLLBACK,
        },
        agent: "local".into(),
        outcome: Ok(drover_core::remote_agents_shared::CommandResult::PaneText {
            text: (0..20)
                .map(|i| format!("other {i}"))
                .collect::<Vec<_>>()
                .join("\n"),
        }),
    };
    ui.job_tx.send(landing).unwrap();
    ui.drain_jobs();
    let max = 20 - vh;
    assert_eq!(ui.scroll, max as u16, "the oldest surviving rows show");
}

/// The history-window guard: a Screen read lands only when its history
/// request still matches what the surface wants NOW — a scrolled read
/// landing after the operator snapped back to live drops (else history
/// text would hang under the live cursor). Driven by injections, so
/// the mid-flight world change is deterministic.
#[test]
fn a_screen_read_lands_only_while_its_history_window_still_matches() {
    let (mut ui, _cap) = ui_with_engine();
    ui.screen = "live frame".into();
    // Scrolled in flight, live on landing: dropped.
    ui.job_tx
        .send(JobDone::Read {
            kind: ReadKind::Screen {
                target: "ra:test.0".into(),
                history: drover_core::config::DEFAULT_SCROLLBACK,
            },
            agent: "local".into(),
            outcome: Ok(drover_core::remote_agents_shared::CommandResult::PaneText {
                text: "stale history".into(),
            }),
        })
        .unwrap();
    ui.drain_jobs();
    assert_eq!(
        ui.screen, "live frame",
        "history text never hangs under live"
    );
    // Matching window: lands.
    ui.job_tx
        .send(JobDone::Read {
            kind: ReadKind::Screen {
                target: "ra:test.0".into(),
                history: 0,
            },
            agent: "local".into(),
            outcome: Ok(drover_core::remote_agents_shared::CommandResult::PaneText {
                text: "fresh live frame".into(),
            }),
        })
        .unwrap();
    ui.drain_jobs();
    assert_eq!(ui.screen, "fresh live frame");
    assert_eq!(ui.history, 0);
    // Live in flight, scrolled on landing: dropped (the mirror case).
    ui.scroll = 5;
    ui.job_tx
        .send(JobDone::Read {
            kind: ReadKind::Screen {
                target: "ra:test.0".into(),
                history: 0,
            },
            agent: "local".into(),
            outcome: Ok(drover_core::remote_agents_shared::CommandResult::PaneText {
                text: "stale live".into(),
            }),
        })
        .unwrap();
    ui.drain_jobs();
    assert_eq!(
        ui.screen, "fresh live frame",
        "live text never hangs under scrolled"
    );
}

// --- the scrolled ask rides at least the frame on display (wave 1321) -----
//
// The wire's `history:0` answer carries the pane's FULL scrollback (the
// protocol comment's "visible screen only" is the lie wave 1320 measured
// live: `-S -`, not `-S 0`). The configured 400-line ask on a longer
// frame then SHRANK the reachable world: one PPage collapsed
// `[-1863 of 1863]` to `[-37 of 387]`, the landing clamped the operator
// off their rows, and the lines above the ask were unreachable from
// scroll and copy mode. The ask must carry at least the frame we show
// (`scrolled_history`); the pin family guards every door that computes
// it — the crossing, the tick poll, the landing gate, copy mode's entry.

/// Per-test PaneRead recorder: `(target, history)` pairs — the shape the
/// ui_on_engine fixture records as bare targets.
type ReadRecorder = std::sync::Arc<std::sync::Mutex<Vec<(String, u32)>>>;

/// A Ui on a per-test fake engine that RECORDS every PaneRead ask as
/// `(target, history)` and answers per the wire's own contract (the
/// peer's panes.rs, read-only): `history:0` = `-S -` = the full text;
/// `history:N` = the last N lines beyond a stand-in visible screen,
/// clamped to what the pane keeps. The truncation is the point: the
/// landed frame must stay as tall as the ask was wide. No shared
/// statics — the pins stay deterministic under parallel tests.
fn ui_on_pane_recorder(panes: Vec<PaneInfo>, full_text: String) -> (Ui, ReadRecorder) {
    const VIS: usize = 10; // a stand-in for the visible screen every `-S -N` adds
    let (mut ui, _seen, _targets) = ui_on_engine(panes, false);
    let (req, mut rx) = mpsc::channel::<UiRequest>(64);
    let reads: ReadRecorder = Default::default();
    let reads_t = reads.clone();
    std::thread::spawn(move || {
        while let Some(msg) = rx.blocking_recv() {
            if let UiRequest::Cmd { cmd, reply, .. } = msg {
                let out = match &cmd {
                    drover_core::remote_agents_shared::Command::PaneRead {
                        target,
                        history,
                        ..
                    } => {
                        reads_t.lock().unwrap().push((target.clone(), *history));
                        let lines: Vec<&str> = full_text.lines().collect();
                        let keep = if *history == 0 {
                            lines.len()
                        } else {
                            (*history as usize + VIS).min(lines.len())
                        };
                        let start = lines.len().saturating_sub(keep);
                        drover_core::remote_agents_shared::CommandResult::PaneText {
                            text: lines[start..].join("\n"),
                        }
                    }
                    _ => drover_core::remote_agents_shared::CommandResult::Ok,
                };
                let _ = reply.send(Ok(out));
            }
        }
    });
    // The freeze fixture's workers answer the OLD channel; fresh ones
    // ride the recorder (the old threads idle out with their channels).
    let (job_tx, jobs) = std::sync::mpsc::channel::<JobDone>();
    let (send_tx, send_rx) = std::sync::mpsc::sync_channel::<SendJob>(SEND_QUEUE_CAP);
    let (read_tx, read_rx) = std::sync::mpsc::sync_channel::<ReadJob>(READ_QUEUE_CAP);
    spawn_send_worker(req.clone(), send_rx, job_tx.clone());
    spawn_read_worker(req.clone(), read_rx, job_tx.clone());
    ui.req = req;
    ui.job_tx = job_tx;
    ui.jobs = jobs;
    ui.send_tx = send_tx;
    ui.read_tx = read_tx;
    (ui, reads)
}

fn long_frame(from: usize, to: usize) -> String {
    (from..to)
        .map(|i| format!("f{i}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The crossing's ask carries at least the frame on display — and the
/// landed frame stays that tall. On the old form the ask was the
/// configured 400: the 1900-line world collapsed to 410 rows and the
/// badge's ceiling dropped with it.
#[test]
fn the_scrolled_ask_never_rides_below_the_frame_on_display() {
    let frame = long_frame(0, 1900);
    let (mut ui, reads) = ui_on_pane_recorder(vec![pane_of("ra:test.0")], frame.clone());
    ui.screen = frame; // the live frame: the wire's history:0 truth
    ui.scroll_by(10); // the crossing into history
    ui.drain_until(&|ui| ui.history == 1900); // the ask crossed, the answer landed
    let saw = reads.lock().unwrap().clone();
    let ask = saw
        .iter()
        .filter(|(t, _)| t == "ra:test.0")
        .map(|(_, h)| *h)
        .max()
        .expect("the crossing's ask crossed the recorder");
    assert!(
        ask >= 1900,
        "the ask must carry at least the frame on display, saw history {ask}"
    );
    assert_eq!(
        ui.history, 1900,
        "the landed frame keeps the whole reachable world"
    );
    assert_eq!(
        ui.screen.lines().count(),
        1900,
        "the ceiling did not collapse under the ask"
    );
}

/// The tick's scrolled poll rides the same computation: while the
/// operator reads history, the 1 Hz poll keeps asking for the world it
/// shows, not the configured floor below it.
#[test]
fn the_scrolled_tick_poll_asks_for_the_frame_it_shows() {
    let frame = long_frame(0, 1900);
    let (mut ui, reads) = ui_on_pane_recorder(vec![pane_of("ra:test.0")], frame.clone());
    ui.screen = frame;
    ui.scroll = 5; // the operator is in history: the poll's regime
    ui.poll_screen_detached();
    std::thread::sleep(std::time::Duration::from_millis(80));
    ui.drain_jobs();
    let saw = reads.lock().unwrap().clone();
    let ask = saw
        .iter()
        .filter(|(t, _)| t == "ra:test.0")
        .map(|(_, h)| *h)
        .max()
        .expect("the tick's poll crossed the recorder");
    assert!(
        ask >= 1900,
        "the scrolled poll must ask for the frame it shows, saw history {ask}"
    );
}

/// The landing gate computes the surface's want with the SAME helper:
/// a frame-sized scrolled ask is accepted, the fresh text lands, the
/// scrolled screen is not frozen. On the old form the gate computed the
/// configured 400 against the frame-sized ask and dropped every landing
/// — the scrolled screen hung on its stale text forever.
#[test]
fn a_frame_sized_scrolled_landing_is_accepted_by_the_gate() {
    let (mut ui, _cap) = ui_with_engine();
    ui.screen = long_frame(0, 1900);
    ui.scroll = 10;
    ui.history = 1900; // the ask the crossing carried (the frame's depth)
    let landing = JobDone::Read {
        kind: ReadKind::Screen {
            target: "ra:test.0".into(),
            history: 1900,
        },
        agent: "local".into(),
        outcome: Ok(drover_core::remote_agents_shared::CommandResult::PaneText {
            text: long_frame(3, 1910), // the world moved on by 3 printed lines
        }),
    };
    ui.job_tx.send(landing).unwrap();
    ui.drain_jobs();
    assert_eq!(ui.history, 1900, "the gate accepted the frame-sized ask");
    assert_eq!(
        ui.screen.lines().count(),
        1907,
        "the fresh frame landed — the scrolled screen is not frozen"
    );
}

/// Copy mode's entry reads history through the same door: the snapshot
/// reaches the whole frame, not the configured window of it. You copy
/// from scrollback — all of it the wire already delivers.
#[test]
fn copy_mode_snapshot_reaches_the_whole_frame() {
    let frame = long_frame(0, 1900);
    let (mut ui, reads) = ui_on_pane_recorder(vec![pane_of("ra:test.0")], frame.clone());
    ui.screen = frame.clone();
    ui.enter_copy_mode(); // inline entry: the ask rides the recorder
    let saw = reads.lock().unwrap().clone();
    let ask = saw
        .iter()
        .filter(|(t, _)| t == "ra:test.0")
        .map(|(_, h)| *h)
        .max()
        .expect("copy mode's entry ask crossed the recorder");
    assert!(
        ask >= 1900,
        "copy mode must ask for at least the frame, saw history {ask}"
    );
    assert_eq!(
        ui.screen.lines().count(),
        1900,
        "the snapshot is the whole frame, not the configured window"
    );
    assert!(ui.copy.is_some(), "copy mode took the snapshot");
}
