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
