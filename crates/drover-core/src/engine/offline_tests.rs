//! The offline law (waves 1228/1192/1193): the tick judges a stale row
//! WITHOUT a wire — the stall-sweep speaks the tick's own words, needs_human
//! never stalls, the vacuous-gate park takes the online words, and the
//! silence is not re-announced when the link returns.

use super::*;

use super::tests::*;

/// The offline word's journal edge (wave 1307): the connect failure's
/// own word journals ONCE per cause — a steady backoff retry must not
/// flood F3, a CHANGED word is news, and a hostile io chain is truncated
/// char-safe. Red on the old form by construction: there was no word in
/// the journal at all (the log alone made auth-refused and relay-down
/// indistinguishable — the wave-652 debug loop died on it).
#[test]
fn the_offline_word_journals_once_per_cause_and_not_per_retry() {
    let auth = "relay auth failed: invalid token".to_string();
    let mut last: Option<String> = None;
    // The first failure speaks.
    let line = offline_word_line(&mut last, auth.clone()).expect("the first word is news");
    assert_eq!(line, "offline: relay auth failed: invalid token");
    // The SAME word on every retry says nothing (the backoff flood dies).
    assert!(offline_word_line(&mut last, auth).is_none());
    assert!(offline_word_line(&mut last, "relay auth failed: invalid token".into()).is_none());
    // A CHANGED word is news: auth refused → relay down = the world moved.
    let line = offline_word_line(&mut last, "connect relay: connection refused".into())
        .expect("the changed word is news");
    assert!(line.contains("connect relay: connection refused"));
    // A hostile io chain is truncated, char-safe (the 1292 law).
    let hostile = "connect relay: ".to_string() + &"д".repeat(500);
    let line = offline_word_line(&mut last, hostile).expect("the long word is news");
    assert!(
        line.chars().count() < 260,
        "capped: {}",
        line.chars().count()
    );
    assert!(line.contains("…(truncated)"), "the cut names itself");
}

#[tokio::test]
async fn a_fired_task_running_on_a_dead_host_stalls() {
    // The commonest real-world death: fired, the dst host vanished,
    // the task stuck RUNNING forever. The stall arm covers Fired —
    // 7h without a transition → ended:stalled (the vanish-to-failed
    // case is different: a MISSING task is already the failure).
    let hour = 60 * 60 * 1000;
    let s = tmp_store("stall-fired");
    let mut wf = wf_all(&[("a", "t1")]);
    wf.state = "fired:waiting for the host".into();
    wf.dst_agent = "local".into();
    wf.fired_task = Some("t-9".into());
    s.insert(&wf).unwrap();
    let fleet = FakeFleet::with_task("local", "t-9", TaskStatus::Running, "");
    let now = crate::now_ms();

    tick_at(
        &s,
        &fleet,
        "drover",
        now,
        6 * hour,
        &mut DeliveryCooldown::default(),
    )
    .await;
    assert_eq!(
        state(&s, "w1").await,
        WfState::Fired,
        "the task runs: the workflow waits"
    );

    tick_at(
        &s,
        &fleet,
        "drover",
        now + 7 * hour,
        6 * hour,
        &mut DeliveryCooldown::default(),
    )
    .await;
    assert_eq!(
        state(&s, "w1").await,
        WfState::Ended {
            ending: Ending::Stalled
        },
        "7h without a transition → stalled"
    );
}

// --- the offline stall sweep (BACKLOG #46's remainder) ---------------
//
// The run loop's offline branch calls `sweep_stalled` every pass: the
// deadline is a wall-clock fact, not a wire fact, so a stale row ends
// while the link is down instead of lying `armed` until the relay
// returns. The online tick calls the SAME function (one implementation,
// two callers — the fired-row test above still pins the tick's path).

#[tokio::test]
async fn the_offline_sweep_ends_a_stale_row_with_the_ticks_own_words() {
    let hour = 60 * 60 * 1000;
    let s = tmp_store("offline-sweep");
    let mut wf = wf_all(&[]); // state_changed_at = now: fresh within the budget
    wf.name = "swept".into();
    s.insert(&wf).unwrap();
    let now = crate::now_ms();

    // Fresh within the budget: untouched, no journal line.
    let notes = sweep_stalled(&s, now, 6 * hour);
    assert!(notes.is_empty(), "nothing to sweep yet: {notes:?}");
    assert_eq!(state(&s, "w1").await, WfState::Armed);

    // Past the budget: ended with the tick's own words — the note on the
    // row, the journal line `workflow w1 stalled`, no agent (the store's
    // own verdict, not a host's).
    let notes = sweep_stalled(&s, now + 7 * hour, 6 * hour);
    assert_eq!(notes.len(), 1, "one stale row = one note: {notes:?}");
    assert_eq!(notes[0].agent, None, "the store's verdict, not a host's");
    let row = s.get("w1").unwrap().unwrap();
    // The tick's own words carry the WHY now (wave 1434): the journal row
    // and the row's note speak together.
    assert_eq!(
        notes[0].line,
        stall_line_why("swept", row.note.as_deref().unwrap_or(""))
    );
    assert_eq!(
        row.state_of(),
        Some(WfState::Ended {
            ending: Ending::Stalled
        })
    );
    let note = row.note.unwrap_or_default();
    assert!(
        note.contains("no progress in 'armed'") && note.contains("— stalled"),
        "the tick's own words: {note}"
    );

    // Idempotent: the row is ended — the sweep never re-speaks it.
    let again = sweep_stalled(&s, now + 8 * hour, 6 * hour);
    assert!(again.is_empty(), "history is not news: {again:?}");
}

#[tokio::test]
async fn the_offline_sweep_never_stalls_a_human_or_a_row_it_cannot_parse() {
    // The invariant, offline too: needs_human waits on a PERSON, not on
    // the fleet — no age makes it stalled. And an unreadable state row
    // is not stallable either — the tick's own note speaks for it, the
    // sweep never guesses.
    let hour = 60 * 60 * 1000;
    let s = tmp_store("offline-sweep-human");
    let mut human = wf_all(&[]);
    human.id = "w-human".into();
    human.name = "human".into();
    human.state = "needs_human:join met (1 source): approve to dispatch".into();
    human.state_changed_at = crate::now_ms() - 30 * hour;
    s.insert(&human).unwrap();
    let mut bogus = wf_all(&[]);
    bogus.id = "w-bogus".into();
    bogus.name = "bogus".into();
    bogus.state = "unreadable-garbage".into();
    bogus.state_changed_at = crate::now_ms() - 30 * hour;
    s.insert(&bogus).unwrap();

    let notes = sweep_stalled(&s, crate::now_ms() + hour, 6 * hour);
    assert!(
        notes.is_empty(),
        "a human and garbage are never swept: {notes:?}"
    );
    assert!(
        matches!(human.state_of().unwrap(), WfState::NeedsHuman { .. }),
        "needs_human stands"
    );
    assert_eq!(
        s.get("w-human").unwrap().unwrap().note,
        None,
        "the sweep wrote nothing"
    );
    assert_eq!(s.get("w-bogus").unwrap().unwrap().note, None);
}

#[tokio::test]
async fn the_offline_sweep_speaks_in_the_journal_of_the_board() {
    // The offline caller's journal merge: the verdict is a STORE word, so
    // F3 hears it while the room is silent — same merge, same dedup key
    // as the online path.
    let hour = 60 * 60 * 1000;
    let board = crate::board::Board::default();
    let shared = std::sync::Arc::new(tokio::sync::RwLock::new(board));
    let s = tmp_store("offline-sweep-journal");
    let mut wf = wf_all(&[]);
    wf.name = "w1228".into();
    wf.state_changed_at = crate::now_ms() - 7 * hour;
    s.insert(&wf).unwrap();

    let stalls = sweep_stalled(&s, crate::now_ms() + hour, 6 * hour);
    assert_eq!(stalls.len(), 1);
    let why = stalls[0].line.clone();
    let t = crate::now_ms();
    let lines: Vec<crate::board::JournalLine> = stalls
        .into_iter()
        .map(|n| crate::board::JournalLine {
            t,
            agent: n.agent,
            line: n.line,
        })
        .collect();
    {
        let mut b = shared.write().await;
        b.journal =
            crate::board::merge_journal(&b.journal, &lines, crate::board::JOURNAL_BOARD_CAP);
    }
    let b = shared.read().await;
    assert!(
        b.journal.iter().any(|l| l.line == why),
        "the stall speaks in F3 (why included): {:?}",
        b.journal
    );
}

#[tokio::test]
async fn the_offline_stall_is_not_re_announced_when_the_link_returns() {
    // The rejoin seam, lived at wave 1230: the offline branch speaks the
    // stall into the journal (`workflow w stalled`) — and at rejoin the
    // edge detector saw an unremembered end and spoke it AGAIN under the
    // verdict grammar (`workflow w ended stalled`), against ONE store
    // transition. The sweep's own verdict rides its own carrier, so the
    // once-only law (983/1016) must cover it: remember the stall and the
    // detector stays silent — across a rejoin AND in the online pass
    // itself (same disease: the tick's events carry `stall_line`, the
    // detector speaks `end_line`, the twin-guard compares words and
    // misses).
    let hour = 60 * 60 * 1000;
    let s = tmp_store("stall-once");
    let mut wf = wf_all(&[]);
    wf.name = "once".into();
    wf.state_changed_at = crate::now_ms() - 7 * hour;
    s.insert(&wf).unwrap();

    let mut ends_seen = EndsSeen::new();

    // Offline leg: the sweep speaks (the carrier), then the offline
    // branch remembers its own verdict.
    let stalls = sweep_stalled(&s, crate::now_ms() + hour, 6 * hour);
    assert_eq!(stalls.len(), 1, "the sweep speaks the stall: {stalls:?}");
    let once_line = stalls[0].line.clone();
    remember_own_stalls(&s, &mut ends_seen);

    // Rejoin leg: the edge detector's pass over the same store — the
    // verdict is history now, not news. The spoken list carries the
    // sweep's ACTUAL words (the twin law compares words).
    let spoken = vec![once_line.clone()];
    let rejoin = foreign_end_notes(&s, &mut ends_seen, &spoken);
    assert!(
        rejoin.is_empty(),
        "a stall the sweep already spoke is not re-announced: {rejoin:?}"
    );

    // Online leg, same disease at the same root: the tick's events carry
    // the stall line, then the pass remembers before the detector looks.
    let mut wf2 = wf_all(&[]);
    wf2.id = "w2".into();
    wf2.name = "online-once".into();
    wf2.state_changed_at = crate::now_ms() - 7 * hour;
    s.insert(&wf2).unwrap();
    let events = sweep_stalled(&s, crate::now_ms() + 2 * hour, 6 * hour);
    assert_eq!(events.len(), 1, "the online sweep speaks too: {events:?}");
    let mut spoken: Vec<String> = events.iter().map(|e| e.line.clone()).collect();
    spoken.extend(std::iter::once(once_line));
    remember_own_stalls(&s, &mut ends_seen);
    let notes = foreign_end_notes(&s, &mut ends_seen, &spoken);
    assert!(
        notes.is_empty(),
        "an online stall speaks once — through its own event: {notes:?}"
    );

    // The filter stays honest: a FOREIGN end (an operator's cancel while
    // we were between passes) is not a stall — it still speaks (1016).
    let mut wf3 = wf_all(&[]);
    wf3.id = "w3".into();
    wf3.name = "cancelled".into();
    wf3.state = "ended:cancelled".into();
    wf3.state_changed_at = crate::now_ms();
    s.insert(&wf3).unwrap();
    let foreign = foreign_end_notes(&s, &mut ends_seen, &spoken);
    assert_eq!(foreign.len(), 1, "the foreign verdict speaks: {foreign:?}");
    assert_eq!(
        foreign[0].line,
        end_line("cancelled", "cancelled"),
        "the verdict grammar for ends this console did not cause"
    );
}

// --- the offline park (BACKLOG #46, option б slice) ------------------
//
// A gated arm with NO sources is vacuously met — a store fact, not a
// wire fact. The offline branch parks it with the online park's own
// words: the `!! 1 needs you` badge speaks without the network.

#[tokio::test]
async fn the_offline_park_parks_a_vacuous_gate_with_the_online_words() {
    let s = tmp_store("offline-park");
    let mut wf = wf_all(&[]);
    wf.name = "gated".into();
    wf.require_gate = true;
    wf.sources = Vec::new();
    s.insert(&wf).unwrap();

    let notes = park_vacuous_offline(&s);
    assert_eq!(notes.len(), 1, "one vacuous gate parks: {notes:?}");
    assert_eq!(notes[0].agent, None);
    let reason = "no sources — the join is vacuously met: approve to dispatch";
    assert_eq!(notes[0].line, park_line("gated", reason));
    let row = s.get("w1").unwrap().unwrap();
    assert_eq!(
        row.state_of(),
        Some(WfState::NeedsHuman {
            reason: reason.into()
        })
    );
    assert_eq!(row.note.as_deref(), Some(reason), "the park's own words");

    // Idempotent: parked rows are never re-parked (needs_human skips).
    let again = park_vacuous_offline(&s);
    assert!(again.is_empty(), "the park speaks once: {again:?}");
}

#[tokio::test]
async fn the_offline_park_never_touches_sourced_ungated_or_fired_rows() {
    // The wire's judgments stay the wire's: a join over sources waits for
    // the room's word on its sources, an ungated arm's FIRE is a
    // dispatch, and a row past its gate (fired) is not re-judged here.
    let s = tmp_store("offline-park-skip");
    let mut sourced = wf_all(&[("a", "t1")]);
    sourced.id = "w-src".into();
    sourced.require_gate = true;
    s.insert(&sourced).unwrap();
    let mut ungated = wf_all(&[]);
    ungated.id = "w-free".into();
    ungated.name = "free".into();
    ungated.require_gate = false;
    s.insert(&ungated).unwrap();
    let mut fired = wf_all(&[]);
    fired.id = "w-fired".into();
    fired.name = "gone".into();
    fired.require_gate = true;
    fired.state = "fired:x".into();
    s.insert(&fired).unwrap();

    let notes = park_vacuous_offline(&s);
    assert!(notes.is_empty(), "nothing parks: {notes:?}");
    assert_eq!(state(&s, "w-src").await, WfState::Armed);
    assert_eq!(state(&s, "w-free").await, WfState::Armed);
    assert_eq!(state(&s, "w-fired").await, WfState::Fired);
}

#[tokio::test]
async fn the_offline_park_parks_a_wake_gated_row_the_gate_still_holds() {
    // The §5 invariant, offline too: the deadline is a loophole for the
    // JOIN, never for the HUMAN — a gated vacuous arm parks even with a
    // wake deadline set (the online receipt already promised "parks now
    // (no sources) — the deadline won't fire it").
    let s = tmp_store("offline-park-wake");
    let mut wf = wf_all(&[]);
    wf.name = "wakegate".into();
    wf.require_gate = true;
    wf.wake_at = Some(crate::now_ms() + 60_000);
    s.insert(&wf).unwrap();

    let notes = park_vacuous_offline(&s);
    assert_eq!(notes.len(), 1, "the gate parks: {notes:?}");
    assert_eq!(
        state(&s, "w1").await,
        WfState::NeedsHuman {
            reason: "no sources — the join is vacuously met: approve to dispatch".into()
        },
        "the deadline never fires a human's gate"
    );
}
