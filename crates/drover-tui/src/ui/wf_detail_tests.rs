/// P2 parity: a timed workflow's contract shows WHEN it fires — the
/// deadline is part of the contract the operator armed.
#[test]
fn wf_detail_shows_the_wake_deadline() {
    let now = drover_core::now_ms();
    let mut w = drover_core::workflow::Workflow {
        id: "w".into(),
        name: "timed".into(),
        sources: Vec::new(),
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        prompt: "p".into(),
        verify: None,
        max_iterations: 1,
        require_gate: false,
        state: "armed".into(),
        iterations: 0,
        fired_task: None,
        note: None,
        created_at: now,
        state_changed_at: now,
        wake_at: Some(now + 120_000),
        fired_task_status: None,
    };
    let board = drover_core::board::shared();
    {
        let mut b = board.blocking_write();
        b.updated_at = now;
    }
    let text = crate::detail::wf_detail(&w, &board.blocking_read()).to_string();
    assert!(
        text.contains("wake    fires in"),
        "the deadline is in the contract: {text}"
    );
    // A passed deadline says "now", not a negative nonsense.
    w.wake_at = Some(now - 5_000);
    let text = crate::detail::wf_detail(&w, &board.blocking_read()).to_string();
    assert!(
        text.contains("wake    fires now"),
        "passed deadline: {text}"
    );
    // No wake → no wake line at all.
    w.wake_at = None;
    let text = crate::detail::wf_detail(&w, &board.blocking_read()).to_string();
    assert!(!text.contains("wake    "), "no timer, no line: {text}");
}

/// The wave-735 live find: an `ended:done` contract still wore the
/// countdown "wake fires now" (nothing will fire anymore — the deadline
/// is history) and the red "human approval required" the human had
/// released long ago. A dead contract advertises no live requirements.
#[test]
fn a_dead_contract_does_not_advertise_live_requirements() {
    let now = drover_core::now_ms();
    let w = drover_core::workflow::Workflow {
        id: "w".into(),
        name: "spent".into(),
        sources: Vec::new(),
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        prompt: "p".into(),
        verify: None,
        max_iterations: 1,
        require_gate: true,
        state: "ended:done".into(),
        iterations: 1,
        fired_task: None,
        note: Some("follow-up done: ok".into()),
        created_at: now,
        state_changed_at: now,
        wake_at: Some(now - 60_000),
        fired_task_status: None,
    };
    let board = drover_core::board::shared();
    {
        let mut b = board.blocking_write();
        b.updated_at = now;
    }
    let text = crate::detail::wf_detail(&w, &board.blocking_read()).to_string();
    assert!(
        !text.contains("wake    "),
        "a dead timer is not a countdown: {text}"
    );
    assert!(
        !text.contains("approval required"),
        "nothing is required on a corpse: {text}"
    );
    assert!(
        text.contains("gate    released by a human"),
        "only an approval dispatches — the gate speaks the past: {text}"
    );
}

/// Parked behind a gate the contract stays loud — and honest about the
/// wake: the deadline is due, and it is the GATE that holds the row —
/// the clock never fires it (the 1026 invariant; wave 1044 unified the
/// grammar with the arm receipt's own "the gate holds, never fires" —
/// the old "fires now" promised an event the parked row can never
/// deliver, and the ambiguity bit a live session within seconds).
#[test]
fn a_parked_gated_contract_stays_loud() {
    let now = drover_core::now_ms();
    let w = drover_core::workflow::Workflow {
        id: "w".into(),
        name: "held".into(),
        sources: Vec::new(),
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        prompt: "p".into(),
        verify: None,
        max_iterations: 1,
        require_gate: true,
        state: "needs_human:no sources — the join is vacuously met: approve to dispatch".into(),
        iterations: 0,
        fired_task: None,
        note: None,
        created_at: now,
        state_changed_at: now,
        wake_at: Some(now - 5_000),
        fired_task_status: None,
    };
    let board = drover_core::board::shared();
    {
        let mut b = board.blocking_write();
        b.updated_at = now;
    }
    let text = crate::detail::wf_detail(&w, &board.blocking_read()).to_string();
    assert!(
        text.contains("gate    human approval required"),
        "the gate is the loud truth while parked: {text}"
    );
    assert!(
        text.contains("wake    now — the gate holds it: the approval fires, never the deadline"),
        "a due wake says now — and WHO holds the row: {text}"
    );
    assert!(
        !text.contains("wake    fires"),
        "the clock's firing promise is gone from the parked row: {text}"
    );
}

/// A cancelled contract's gate is neither pending nor released — the
/// human never approved (cancel from the park) or the release is moot
/// (cancel mid-run); the honest line is that the gate died with it.
#[test]
fn a_cancelled_gate_neither_requires_nor_claims_release() {
    let now = drover_core::now_ms();
    let w = drover_core::workflow::Workflow {
        id: "w".into(),
        name: "axed".into(),
        sources: Vec::new(),
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        prompt: "p".into(),
        verify: None,
        max_iterations: 1,
        require_gate: true,
        state: "ended:cancelled".into(),
        iterations: 0,
        fired_task: None,
        note: Some("cancelled by operator".into()),
        created_at: now,
        state_changed_at: now,
        wake_at: Some(now + 60_000),
        fired_task_status: None,
    };
    let board = drover_core::board::shared();
    {
        let mut b = board.blocking_write();
        b.updated_at = now;
    }
    let text = crate::detail::wf_detail(&w, &board.blocking_read()).to_string();
    assert!(
        !text.contains("approval required") && !text.contains("released by a human"),
        "cancelled claims neither: {text}"
    );
    assert!(
        text.contains("gate    cancelled with the workflow"),
        "the gate died with the workflow: {text}"
    );
    assert!(
        !text.contains("wake    "),
        "a cancelled contract fires never — no countdown: {text}"
    );
}

/// The wave-735 live find, healed: the contract of a `fired` workflow
/// says whether the host has STARTED the task (`running`) or it sits in
/// the companion's serialized queue (`queued`). A stale word is history
/// — a terminal row renders no task line; an unprobed flight renders
/// none either (honest absence, never a fabricated state).
#[test]
fn a_fired_contract_says_whether_the_host_started_the_task() {
    let now = drover_core::now_ms();
    let mut w = drover_core::workflow::Workflow {
        id: "w".into(),
        name: "flight".into(),
        sources: Vec::new(),
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        prompt: "p".into(),
        verify: None,
        max_iterations: 1,
        require_gate: false,
        state: "fired".into(),
        iterations: 1,
        fired_task: Some("t-1".into()),
        note: None,
        created_at: now,
        state_changed_at: now,
        wake_at: None,
        fired_task_status: Some("running".into()),
    };
    let board = drover_core::board::shared();
    {
        let mut b = board.blocking_write();
        b.updated_at = now;
    }
    let text = crate::detail::wf_detail(&w, &board.blocking_read()).to_string();
    assert!(
        text.contains("task    running on local"),
        "the live flight names its state: {text}"
    );

    // The serialized companion queues it — the word flips.
    w.fired_task_status = Some("queued".into());
    let text = crate::detail::wf_detail(&w, &board.blocking_read()).to_string();
    assert!(
        text.contains("task    queued on local"),
        "queued is a state the operator must see: {text}"
    );

    // A terminal row's word is history — no task line at all.
    w.state = "ended:done".into();
    let text = crate::detail::wf_detail(&w, &board.blocking_read()).to_string();
    assert!(
        !text.contains("task    "),
        "a stale word is not a live state: {text}"
    );

    // Not probed yet — honest absence, no fabricated line.
    w.state = "fired".into();
    w.fired_task_status = None;
    let text = crate::detail::wf_detail(&w, &board.blocking_read()).to_string();
    assert!(!text.contains("task    "), "no probe, no claim: {text}");
}

/// The age line speaks only facts the row CARRIES (the 1407 derivation on
/// its detail face): a row with no timestamp fact (`state_changed_at == 0`
/// — older than the field) printed a saturating `99d+` for a moment that
/// never happened (the 153/154 class). The carried half keeps its grammar;
/// the missing half is silent.
#[test]
fn the_age_line_speaks_only_carried_facts() {
    let now = drover_core::now_ms();
    let mk = |created_at: u64, state_changed_at: u64| drover_core::workflow::Workflow {
        id: "w".into(),
        name: "aged".into(),
        sources: Vec::new(),
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        prompt: "p".into(),
        verify: None,
        max_iterations: 1,
        require_gate: false,
        state: "armed".into(),
        iterations: 0,
        fired_task: None,
        note: None,
        created_at,
        state_changed_at,
        wake_at: None,
        fired_task_status: None,
    };
    let board = drover_core::board::shared();
    {
        let mut b = board.blocking_write();
        b.updated_at = now;
    }

    // Both facts carried — the old grammar stands.
    let text = crate::detail::wf_detail(&mk(now - 120_000, now - 180_000), &board.blocking_read())
        .to_string();
    assert!(
        text.contains("age     created 2m ago · last transition 3m ago"),
        "both halves ride: {text}"
    );

    // A factless transition (a row older than the field): the half is
    // silent, the fake 99d+ is gone, the carried fact still speaks.
    let text = crate::detail::wf_detail(&mk(now - 60_000, 0), &board.blocking_read()).to_string();
    assert!(
        text.contains("age     created 1m ago"),
        "the created half rides: {text}"
    );
    assert!(
        !text.contains("last transition") && !text.contains("99d+"),
        "no fake age on a factless row: {text}"
    );

    // Both missing — the line is (no machinery words at all).
    let text = crate::detail::wf_detail(&mk(0, 0), &board.blocking_read()).to_string();
    assert!(!text.contains("age     "), "no line, no lie: {text}");
}
