//! P2 #6: `/` starts a live filter on the workflows board, printable +
//! Backspace type it, Enter keeps it applied, Esc clears + exits. Pins the
//! routing on the REAL handler so a new layer can't regrow the "dead key"
//! class: the filter owns letters while typing, and board actions (`y`,
//! `x`, `t`, `a`) are frozen until it closes.
use super::render::header_spans;
use super::*;

fn press(code: KeyCode) -> KeyEvent {
    let mut k = KeyEvent::new(code, KeyModifiers::NONE);
    k.kind = KeyEventKind::Press;
    k
}

fn press_ctrl_u() -> KeyEvent {
    let mut k = KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL);
    k.kind = KeyEventKind::Press;
    k
}

fn bare_ui() -> Ui {
    let (wake, _wr) = mpsc::channel::<()>(1);
    let (req, _rr) = mpsc::channel::<UiRequest>(1);
    let (job_tx, jobs) = std::sync::mpsc::channel::<JobDone>();
    let (send_tx, _send_rx) = std::sync::mpsc::sync_channel::<SendJob>(SEND_QUEUE_CAP);
    let (read_tx, _read_rx) = std::sync::mpsc::sync_channel::<ReadJob>(READ_QUEUE_CAP);
    Ui {
        own_session: None,
        board: drover_core::board::shared(),
        store: Arc::new(Store::load(std::env::temp_dir().join("drover-wffilter.db"))),
        wake,
        locally_failed_mail: Vec::new(),
        locally_cancelled_wf: Vec::new(),
        req,
        job_tx,
        jobs,
        send_tx,
        read_tx,
        companion_runner: None,
        log_mouth: None,
        strip_host: None,
        view: View::Workflows,
        agent_idx: 0,
        sel_id: String::new(),
        sel_name: String::new(),
        roster_seen: false,
        panes: Vec::new(),
        pane_idx: 0,
        pane_sel: None,
        last_pane_sel: Default::default(),
        pending_pane: None,
        fleet_search: None,
        search_pending: None,
        src_pending: None,
        cited_pending: None,
        screen: String::new(),
        scroll: 0,
        screen_h: 0,
        screen_w: 150,
        tree_h: 0,
        history: 0,
        input: crate::text_editor::TextEditor::new("", false),
        hist: crate::input_history::InputHistory::default(),
        direct: false,
        direct_buf: String::new(),
        clip: String::new(),
        ticks: 0,
        wf_idx: 0,
        wf_sel_id: String::new(),
        wf_multi: Vec::new(),
        wf_filter: crate::wf_filter::WfFilter::default(),
        seen_wf: std::collections::HashMap::new(),
        wf_boot_seeded: false,
        seen_env: std::collections::HashMap::new(),
        mail_boot_seeded: false,
        hit: Hit::default(),
        wf_item_of: Vec::new(),
        tree_idx: 0,
        tree_sel: None,
        tree_offset: 0,
        expanded: std::collections::HashSet::new(),
        pane_activity: std::collections::HashMap::new(),
        fleet: Default::default(),
        prev_aim: None,
        copy: None,
        copy_search: None,
        copy_search_back: false,
        copy_last_back: false,
        copy_last: None,
        copy_hit: None,
        mouse_sel: None,
        mouse_gest: Default::default(),
        link_hover: None,
        modal: None,
        detail: None,
        detail_scroll: 0,
        detail_hx: 0,
        detail_h: 0,
        card_scroll: std::collections::HashMap::new(),
        card_h: 0,
        card_agent: None,
        modal_h: 0,
        toasts: Vec::new(),
        notify_mode: crate::notify::NotifyMode::Off,
        term_caps: crate::notify::TermCaps::default(),
        notif_prev: None,
        cfg: drover_core::config::UiConfig::default(),
        scrollback: drover_core::config::DEFAULT_SCROLLBACK,
        poll_ticks: 1,
    }
}

#[test]
fn slash_starts_typing_and_scans_a_real_query() {
    let mut ui = bare_ui();
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press(KeyCode::Char('/'))).unwrap();
    assert!(ui.wf_filter.typing, "`/` enters filter-typing");
    // Board actions are frozen while typing: `y` must go INTO the query.
    handle_key(&mut ui, &board, press(KeyCode::Char('y'))).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Char('a'))).unwrap();
    assert_eq!(ui.wf_filter.text(), "ya");
    assert!(ui.detail.is_none(), "no action fired while typing");
}

#[test]
fn backspace_edits_and_esc_clears_for_real() {
    let mut ui = bare_ui();
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press(KeyCode::Char('/'))).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Char('f'))).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Char('a'))).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Backspace)).unwrap();
    assert_eq!(ui.wf_filter.text(), "f");
    handle_key(&mut ui, &board, esc()).unwrap();
    assert_eq!(ui.wf_filter.text(), "", "Esc empties the query");
    assert!(!ui.wf_filter.typing, "Esc exits typing");
}

#[test]
fn enter_keeps_the_filter_applied() {
    let mut ui = bare_ui();
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press(KeyCode::Char('/'))).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Char('l'))).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    assert!(!ui.wf_filter.typing, "Enter closes typing");
    assert_eq!(ui.wf_filter.text(), "l", "but the filter stays applied");
}

#[test]
fn the_board_row_verbs_freeze_mid_word_and_cannot_cancel() {
    // The freeze contract as a guard (the arm comment, now pinned):
    // mid-word, a stray verb is a LETTER — the dangerous direction is
    // the destructive one. `x` mid-word must not cancel the row the
    // cursor sits on (with the board owning the keys it opens a
    // confirm); y cannot approve, R/s/n cannot act.
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let w = drover_core::workflow::Workflow {
        id: "w-one".into(),
        name: "one".into(),
        sources: Vec::new(),
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        prompt: "p".into(),
        verify: None,
        max_iterations: 1,
        require_gate: true,
        state: "needs_human:no sources — the join is vacuously met".into(),
        iterations: 0,
        fired_task: None,
        note: None,
        created_at: 0,
        state_changed_at: 0,
        wake_at: None,
        fired_task_status: None,
    };
    let _ = ui.store.insert(&w);
    {
        let mut board = ui.board.blocking_write();
        board.workflows = vec![w.clone()];
    }
    ui.view = View::Workflows;
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press(KeyCode::Char('/'))).unwrap();
    for c in "w8".chars() {
        handle_key(&mut ui, &board, press(KeyCode::Char(c))).unwrap();
    }
    handle_key(&mut ui, &board, press(KeyCode::Char('x'))).unwrap();
    assert_eq!(ui.wf_filter.text(), "w8x", "x typed into the query");
    assert!(ui.modal.is_none(), "no confirm opened mid-word");
    let stored = ui
        .store
        .get(&w.id)
        .unwrap()
        .expect("the row is still there");
    assert!(
        stored.state.starts_with("needs_human"),
        "x did not cancel the gated row"
    );
    // The whole verb family freezes: y, R, s, n are letters too.
    for c in ['y', 'R', 's', 'n'] {
        handle_key(&mut ui, &board, press(KeyCode::Char(c))).unwrap();
    }
    assert_eq!(ui.wf_filter.text(), "w8xyRsn", "every verb typed");
    let stored = ui.store.get(&w.id).unwrap().expect("row");
    assert!(
        stored.state.starts_with("needs_human"),
        "nothing acted mid-word"
    );
    assert!(ui.modal.is_none(), "no verb opened its surface");
}

#[test]
fn enter_releases_the_freeze_and_y_acts_on_the_shown_row() {
    // The designed road from typing to verbs: Enter KEEPS the query and
    // hands the board back — the freeze releases exactly there, and `y`
    // approves the row the narrowed board shows (the store row moves).
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let w = drover_core::workflow::Workflow {
        id: "w-one".into(),
        name: "one".into(),
        sources: Vec::new(),
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        prompt: "p".into(),
        verify: None,
        max_iterations: 1,
        require_gate: true,
        state: "needs_human:no sources — the join is vacuously met".into(),
        iterations: 0,
        fired_task: None,
        note: None,
        created_at: 0,
        state_changed_at: 0,
        wake_at: None,
        fired_task_status: None,
    };
    let _ = ui.store.insert(&w);
    {
        let mut board = ui.board.blocking_write();
        board.workflows = vec![w.clone()];
    }
    ui.view = View::Workflows;
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press(KeyCode::Char('/'))).unwrap();
    for c in "one".chars() {
        handle_key(&mut ui, &board, press(KeyCode::Char(c))).unwrap();
    }
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    assert!(!ui.wf_filter.typing, "the freeze is off");
    assert_eq!(ui.wf_filter.text(), "one", "the filter stays applied");
    handle_key(&mut ui, &board, press(KeyCode::Char('y'))).unwrap();
    let stored = ui.store.get(&w.id).unwrap().expect("row");
    assert_eq!(stored.state, "approved", "y approved the shown row");
    assert!(ui.toasts.iter().any(|t| t.text.contains("approved one")));
}

#[test]
fn esc_while_typing_returns_query_to_board_hands() {
    // After Esc, letters belong to the board again (`a` arms a workflow).
    let mut ui = bare_ui();
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press(KeyCode::Char('/'))).unwrap();
    handle_key(&mut ui, &board, esc()).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Char('a'))).unwrap();
    assert!(
        matches!(ui.modal, Some(Modal::ArmForm(_))),
        "`a` arms again"
    );
    assert!(!ui.wf_filter.typing && ui.wf_filter.text().is_empty());
}

#[test]
fn the_board_filter_edits_mid_line_like_every_typed_line() {
    // Wave 794 (the 792/793 class): the query is a real editor —
    // arrows move the caret once the query has text, the insert lands
    // AT the caret, ctrl+u kills back to its start. Fixing one missed
    // letter no longer means retyping the whole query.
    let mut ui = bare_ui();
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press(KeyCode::Char('/'))).unwrap();
    for c in "flter".chars() {
        handle_key(&mut ui, &board, press(KeyCode::Char(c))).unwrap();
    }
    // ← ← ← parks the caret between `l` and `t`; the missing `i` lands
    // exactly there — mid-line, not appended.
    handle_key(&mut ui, &board, press(KeyCode::Left)).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Left)).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Left)).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Char('i'))).unwrap();
    assert_eq!(
        ui.wf_filter.text(),
        "fliter",
        "the insert lands at the caret"
    );
    assert_eq!(
        ui.wf_filter.edit.cursor(),
        3,
        "the caret rides past the insert"
    );
    handle_key(&mut ui, &board, press_ctrl_u()).unwrap();
    assert_eq!(
        ui.wf_filter.text(),
        "ter",
        "ctrl+u kills from the CARET back and lands the caret at the kill point"
    );
    handle_key(&mut ui, &board, press(KeyCode::End)).unwrap();
    handle_key(&mut ui, &board, press_ctrl_u()).unwrap();
    assert_eq!(
        ui.wf_filter.text(),
        "",
        "caret to the end, kill again: empty"
    );
    assert!(ui.wf_filter.typing, "editing keys never close the filter");
    // An empty query has no caret to move: the arrows stay inert, the
    // board keeps its frozen contract (nothing arms, nothing jumps).
    handle_key(&mut ui, &board, press(KeyCode::Left)).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Right)).unwrap();
    assert!(ui.wf_filter.typing && ui.wf_filter.text().is_empty());
    assert!(ui.detail.is_none(), "no board action fired while typing");
    // The globals that carry board actions (`r` rescan-wake, `M`
    // inbox) yield to the typing context — wave 726's digit guard,
    // family complete. Found by THIS pin: the `r` in "flter" used to
    // fire the rescan path and silently drop from the query.
    handle_key(&mut ui, &board, press(KeyCode::Char('r'))).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Char('M'))).unwrap();
    assert_eq!(ui.wf_filter.text(), "rM", "r and M type into the filter");
    assert!(ui.modal.is_none(), "no inbox opened mid-filter");
    assert!(ui.wf_filter.typing, "still typing");
}

#[test]
fn the_board_filter_takes_the_letters_j_and_k() {
    // Wave 884 (the inbox's 795 rule, found live in the journal): a
    // board query naming a workflow with a j or a k was untypeable —
    // the letters moved the shown rows instead. While typing, j/k
    // type; the rows move with the arrows.
    let mut ui = bare_ui();
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press(KeyCode::Char('/'))).unwrap();
    for c in "job".chars() {
        handle_key(&mut ui, &board, press(KeyCode::Char(c))).unwrap();
    }
    assert_eq!(ui.wf_filter.text(), "job", "every letter lands");
    assert!(
        ui.detail.is_none() && ui.modal.is_none(),
        "typing opens nothing, moves nothing"
    );
    // The arrows keep walking the SHOWN rows mid-filter.
    handle_key(&mut ui, &board, press(KeyCode::Down)).unwrap();
    assert!(ui.wf_filter.typing, "the arrows keep the editor open");
    // Esc hands the letters back to the board (the 726 contract).
    handle_key(&mut ui, &board, esc()).unwrap();
    assert!(!ui.wf_filter.typing && ui.wf_filter.text().is_empty());
}

fn board_with_wfs(names: &[String]) -> Board {
    let workflows = names
        .iter()
        .enumerate()
        .map(|(i, n)| drover_core::workflow::Workflow {
            id: format!("{i}"),
            name: n.clone(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: String::new(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: "ended:ok".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: 0,
            state_changed_at: 0,
            wake_at: None,
            fired_task_status: None,
        })
        .collect();
    Board {
        workflows,
        ..Default::default()
    }
}

// --- the header's width tiers (BACKLOG #23) ---------------------------

fn parked_board(name: &str) -> Board {
    let mut b = board_with_wfs(&[name.to_string()]);
    b.workflows[0].state = "needs_human".into();
    b.room = "drover".into();
    b.session = "abcd1234-ef90-4c2f-9b1a-555555555555".into();
    b
}

fn foreign_board(peer: &str, count: usize, parked: &[(&str, &str)]) -> Board {
    let mut b = parked_board("w740");
    b.foreign_needs = vec![drover_core::board::ForeignNeeds {
        peer: peer.to_string(),
        count,
        parked: parked
            .iter()
            .map(|(i, n)| ((*i).to_string(), (*n).to_string()))
            .collect(),
    }];
    b
}

fn spans_text(spans: &[Span]) -> String {
    spans.iter().map(|s| s.content.to_string()).collect()
}

#[test]
fn verbs_line_yields_whole_segments_from_the_tail_and_keeps_the_last() {
    // Wave 773: the hint-line rule (the 741 header rule's sibling) —
    // whole segments give way, the kept tail survives the narrowest
    // frame, nothing is ever clipped mid-segment.
    let segs = ["a first", "b second", "c third", "d fourth", "e kept"];
    let wide = crate::ui::verbs_line(200, &segs, 1);
    assert_eq!(wide, "a first · b second · c third · d fourth · e kept");
    let mid = crate::ui::verbs_line(40, &segs, 1);
    assert!(
        mid.chars().count() <= 40 && mid.ends_with("e kept"),
        "yields from the tail, keeps the last: {mid}"
    );
    assert!(!mid.contains("d fourth"), "whole segments only: {mid}");
    let narrow = crate::ui::verbs_line(12, &segs, 1);
    assert_eq!(narrow, "e kept", "the kept tail survives: {narrow}");
}

#[test]
fn header_at_full_width_keeps_brand_room_counts_view_and_hints() {
    let b = parked_board("w740");
    let spans = header_spans(&b, View::Screen, 200);
    let text = spans_text(&spans);
    assert!(text.contains("drover"), "brand: {text}");
    assert!(
        text.contains("room drover session abcd1234"),
        "title: {text}"
    );
    assert!(
        text.contains("0 hosts"),
        "counts ride the wide header: {text}"
    );
    assert!(text.contains("[screen]"), "the place: {text}");
    assert!(text.contains("!! 1 needs you"), "the alarm: {text}");
    assert!(
        text.contains("tab views"),
        "the hints still ride at 200: {text}"
    );
}

/// The 1287 word: another console's needs-you parks shout in OUR header —
/// quieter than the local alarm (red words, no filled ground), with the
/// count, the peer and the parked handle. The y lives over there; the
/// header says so without a board sync and without a protocol change.
#[test]
fn the_foreign_needs_you_shouts_after_the_local_alarm() {
    let b = foreign_board("drover-b", 2, &[("e5f6a7b8", "fix the auth flow")]);
    let text = spans_text(&header_spans(&b, View::Screen, 200));
    assert!(
        text.contains("!! 2 on drover-b (e5f6a7b8…)"),
        "the foreign word names count, peer and handle: {text}"
    );
    assert!(
        text.contains("!! 1 needs you"),
        "the LOCAL alarm still leads: {text}"
    );
}

/// A quiet room paints no foreign segment (regression: the alarm-only
/// header grammar is unchanged when `foreign_needs` is empty).
#[test]
fn a_quiet_room_paints_no_foreign_word() {
    let b = parked_board("w740");
    let text = spans_text(&header_spans(&b, View::Screen, 200));
    assert!(
        !text.contains(" on "),
        "no foreign segment without announcements: {text}"
    );
    assert!(text.contains("!! 1 needs you"), "the local alarm: {text}");
}

/// Two consoles, one local park: both words ride — ours filled, theirs
/// plain red; the order is local first, foreign after.
#[test]
fn two_foreign_consoles_both_speak_two_at_most() {
    let mut b = foreign_board("drover-b", 1, &[]);
    b.foreign_needs.push(drover_core::board::ForeignNeeds {
        peer: "drover-c".into(),
        count: 3,
        parked: vec![],
    });
    b.foreign_needs.push(drover_core::board::ForeignNeeds {
        peer: "drover-d".into(),
        count: 9,
        parked: vec![],
    });
    let text = spans_text(&header_spans(&b, View::Screen, 200));
    assert!(text.contains("!! 1 on drover-b"), "first peer: {text}");
    assert!(text.contains("!! 3 on drover-c"), "second peer: {text}");
    assert!(
        !text.contains("drover-d"),
        "two segments max — more is a report, not a shout: {text}"
    );
}

/// The find: at 60 columns the flat header clipped from the right — the
/// view marker and the NEEDS YOU alarm died FIRST while the static
/// session identity survived. The tiers invert that: the identity
/// yields whole segments, the loud words survive.
#[test]
fn at_60_columns_the_alarm_and_view_survive_the_session_id_dies() {
    let b = parked_board("w740");
    let spans = header_spans(&b, View::Hosts, 60);
    let text = spans_text(&spans);
    let total: usize = spans.iter().map(Span::width).sum();
    assert!(total <= 60, "the header fits: {total} — {text}");
    assert!(text.contains("[hosts]"), "the place survives: {text}");
    assert!(
        text.contains("!! 1 needs you"),
        "the alarm survives: {text}"
    );
    assert!(
        !text.contains("abcd1234"),
        "the static session id yields first: {text}"
    );
}

#[test]
fn identity_yields_whole_segments_before_the_loud_tail() {
    // 70 columns: the full identity does not fit next to the alarm, so
    // the room/session segment yields WHOLE — counts stay, nothing
    // fragments. The link is offline (`○ offline`, 9 wide), so after
    // brand+link+counts+tail (66) even the shortest hint does not fit
    // (66+1+7 > 70) — the hint tiers honestly to NOTHING, no fragment.
    let b = parked_board("w740");
    let spans = header_spans(&b, View::Screen, 70);
    let text = spans_text(&spans);
    let total: usize = spans.iter().map(Span::width).sum();
    assert!(total <= 70, "the header fits: {total} — {text}");
    assert!(
        !text.contains("room drover"),
        "the title yields before the tail: {text}"
    );
    assert!(text.contains("0 hosts"), "counts outrank hints: {text}");
    assert!(text.contains("!! 1 needs you"), "the alarm: {text}");
    assert!(!text.contains("F1 h"), "no half-cut hint fragment: {text}");
}

#[test]
fn at_sliver_width_the_alarm_outlives_the_view_marker() {
    let b = parked_board("w740");
    let spans = header_spans(&b, View::Hosts, 24);
    let text = spans_text(&spans);
    assert!(text.contains("drover"), "the brand stays: {text}");
    assert!(
        text.contains("!! 1 needs you"),
        "the alarm is the last word to die: {text}"
    );
    assert!(
        !text.contains("[hosts]"),
        "the place name yields at sliver width: {text}"
    );
}

#[test]
fn without_parked_workflows_the_view_marker_is_the_loud_state() {
    let mut b = board_with_wfs(&["w740".to_string()]);
    b.room = "drover".into();
    let spans = header_spans(&b, View::Screen, 24);
    let text = spans_text(&spans);
    assert!(
        text.contains("[screen]"),
        "no alarm: the place name is the loud state: {text}"
    );
    assert!(!text.contains("!!"), "no parked run, no alarm: {text}");
}

#[test]
fn page_down_jumps_a_page_on_the_real_handler() {
    let mut ui = bare_ui();
    let names: Vec<String> = (0..25).map(|i| format!("w{i}")).collect();
    let board = board_with_wfs(&names);
    handle_key(&mut ui, &board, press(KeyCode::PageDown)).unwrap();
    assert_eq!(ui.wf_idx, crate::wf_filter::WF_PAGE, "PgDn moves a page");
    handle_key(&mut ui, &board, press(KeyCode::PageDown)).unwrap();
    assert_eq!(ui.wf_idx, 2 * crate::wf_filter::WF_PAGE, "again");
    // clamping at the end: keep paging stays on the last row
    for _ in 0..3 {
        handle_key(&mut ui, &board, press(KeyCode::PageDown)).unwrap();
    }
    assert_eq!(ui.wf_idx, 24, "clamps to the last row");
}

#[test]
fn page_up_retreats_a_page_and_stops_at_zero() {
    let mut ui = bare_ui();
    let names: Vec<String> = (0..25).map(|i| format!("w{i}")).collect();
    let board = board_with_wfs(&names);
    ui.wf_idx = 24;
    handle_key(&mut ui, &board, press(KeyCode::PageUp)).unwrap();
    assert_eq!(ui.wf_idx, 24 - crate::wf_filter::WF_PAGE);
    handle_key(&mut ui, &board, press(KeyCode::PageUp)).unwrap();
    assert_eq!(ui.wf_idx, 24 - 2 * crate::wf_filter::WF_PAGE);
    handle_key(&mut ui, &board, press(KeyCode::PageUp)).unwrap();
    assert_eq!(ui.wf_idx, 0, "stops at the top");
}

#[test]
fn page_pages_the_filtered_list_on_the_real_handler() {
    // The Добор exists for a LONG *filtered* board: PgDn must page within
    // the shown matches, not the whole board.
    let mut ui = bare_ui();
    let mut names: Vec<String> = (0..30).map(|i| format!("alpha-{i:02}")).collect();
    for i in 0..2 {
        names.push(format!("beta-{i:02}"));
    }
    let board = board_with_wfs(&names);
    ui.wf_filter.set_text("alpha");
    handle_key(&mut ui, &board, press(KeyCode::PageDown)).unwrap();
    assert_eq!(ui.wf_idx, crate::wf_filter::WF_PAGE, "pages within matches");
    handle_key(&mut ui, &board, press(KeyCode::PageDown)).unwrap();
    assert_eq!(ui.wf_idx, 2 * crate::wf_filter::WF_PAGE);
    // 30 alpha matches: from row 20, PgDn clamps to 29 (the last match),
    // never into the beta rows beyond the filtered set.
    handle_key(&mut ui, &board, press(KeyCode::PageDown)).unwrap();
    assert_eq!(ui.wf_idx, 29, "clamps inside the filtered matches");
    handle_key(&mut ui, &board, press(KeyCode::PageUp)).unwrap();
    assert_eq!(ui.wf_idx, 19);
}

fn esc() -> KeyEvent {
    let mut k = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
    k.kind = KeyEventKind::Press;
    k
}
