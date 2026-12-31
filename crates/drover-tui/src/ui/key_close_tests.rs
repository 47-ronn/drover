//! (0.12 slice 2: this family moves verbatim from the inline block — the
//! path `crate::ui::key_close_tests` is unchanged, fixtures stay pub(crate).)

//! Escape must CLOSE every modal, on the real handler — not just in the
//! routing sketch. Two live bugs came from forms that re-created
//! themselves after the Esc arm had set `ui.modal = None`, so the console
//! looked normal while the invisible modal ate every key.
//!
//! (wave 1285 slice: the notify, pane-announce, transcript and
//! footer/header families moved verbatim to their own siblings —
//! notify_tests / pane_announce_tests / transcript_tests /
//! chrome_tests. The shared fixtures (bare_ui, esc, key,
//! form_frame_at, sample_task) stay pub(crate) here: the harness
//! path `crate::ui::key_close_tests::…` is unchanged.)

use super::*;
/// Wave 32-добор: yank inside tmux rides BOTH transports — the raw
/// OSC52 (modern tmux forwards it with `set-clipboard external`) AND
/// the tmux-passthrough wrapper (old/locked-down tmuxes forward it when
/// `allow-passthrough` is on). Outside tmux: raw only, byte-identical
/// to the plain sequence.

#[test]
fn osc52_bytes_wraps_the_sequence_when_in_tmux() {
    use crate::notify;
    let raw = copy_mode::osc52_sequence("hi");
    // Outside tmux: raw only.
    assert_eq!(osc52_bytes("hi", false), raw.as_bytes());
    // Inside tmux: raw first, then the wrapped copy.
    let both = osc52_bytes("hi", true);
    let raw_bytes = raw.clone().into_bytes();
    assert!(
        both.starts_with(&raw_bytes),
        "the raw sequence goes first: {:?}",
        String::from_utf8_lossy(&both)
    );
    let wrapped = notify::wrap_tmux_passthrough(raw.as_bytes());
    assert!(
        both.ends_with(&wrapped),
        "then the passthrough copy: {:?}",
        String::from_utf8_lossy(&both)
    );
    // The wrapped copy carries the same payload between the DCS wrapper.
    let inner = String::from_utf8_lossy(&both[raw_bytes.len()..]).to_string();
    assert!(inner.starts_with("\x1bPtmux;"));
    assert!(inner.contains(&raw));
    assert!(inner.ends_with("\x1b\\"));
}

/// The suite is not a terminal: a yank through the REAL copy-mode door
/// puts exactly the terminal-bound bytes into the test sink — and none
/// of them reach the harness's stdout. The old emitter wrote `]52;c;…`
/// straight to fd 1 (bypassing the capture), so every `cargo test` run
/// carried ten raw clipboard writes — any OSC52-capable viewer of the
/// log applied them.
#[test]
fn yank_through_the_real_door_feeds_the_sink_never_the_terminal() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Screen;
    ui.screen = "PINBODY".into();
    ui.screen_h = 10;
    ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
        target: "ra:1.0".into(),
        pane_id: "%1".into(),
        session: "ra".into(),
        window: "1".into(),
        command: "bash".into(),
        dead: false,
    }];
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    handle_key(&mut ui, &board, key(KeyCode::F(2), KeyModifiers::NONE)).unwrap();
    assert!(ui.copy.is_some(), "F2 must enter copy mode");
    handle_key(&mut ui, &board, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
    assert!(ui.copy.is_none(), "y yanks and exits copy mode");
    // No selection: the whole CURRENT line, no trailing newline —
    // exactly what the terminal would have received.
    let want = osc52_bytes("PINBODY", ui.term_caps.tmux);
    // Other yank tests share this process's sink and may interleave —
    // the pin owns its payload: PINBODY's bytes appear verbatim. The
    // message never carries the sink's bytes themselves (a dump here
    // would spray escapes back into the log it guards).
    let sink = osc52_sink().lock().expect("osc52 sink");
    assert!(
        sink.windows(want.len()).any(|w| w == want),
        "the yank's OSC52 bytes (PINBODY) never reached the sink — sink len {}",
        sink.len()
    );
}

/// `o` inside copy mode: a miss speaks in words and copy mode STAYS
/// (the cursor is the reading place — the operator may walk to the
/// next link). The HIT path hands the URL to the platform opener; it
/// is proven live in tmux (BROWSER stub), never spawned by tests.
#[test]
fn o_on_a_linkless_line_says_so_and_copy_mode_stays() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Screen;
    ui.screen = "no url on this line".into();
    ui.screen_h = 10;
    ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
        target: "ra:1.0".into(),
        pane_id: "%1".into(),
        session: "ra".into(),
        window: "1".into(),
        command: "bash".into(),
        dead: false,
    }];
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    handle_key(&mut ui, &board, key(KeyCode::F(2), KeyModifiers::NONE)).unwrap();
    assert!(ui.copy.is_some(), "F2 must enter copy mode");
    handle_key(&mut ui, &board, key(KeyCode::Char('o'), KeyModifiers::NONE)).unwrap();
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("no link under the cursor")),
        "the miss speaks: {:?}",
        ui.toasts.iter().map(|t| &t.text).collect::<Vec<_>>()
    );
    assert!(ui.copy.is_some(), "a miss must not leave copy mode");
    // The walk onto a link is the door's own motion (`w` = next word);
    // from there the hit path is live-E2E only (it spawns the opener).
    ui.screen = "see https://example.com/x here".into();
    handle_key(&mut ui, &board, key(KeyCode::Char('w'), KeyModifiers::NONE)).unwrap();
    let cp = ui.copy.expect("copy mode held");
    assert_eq!(
        crate::copy_mode::link_at(
            &ui.screen.lines().map(str::to_string).collect::<Vec<_>>(),
            cp.cursor.row,
            cp.cursor.col
        )
        .as_deref(),
        Some("https://example.com/x"),
        "the cursor parked on a URL opens it"
    );
}

/// The backward search (`?`) through the REAL router (herdr #1230's
/// contract, ported): the prompt aims UP — the commit lands on a match
/// ABOVE the cursor — and the direction is remembered: `n` repeats the
/// search's own way, `N` inverts. Before any search the legacy contract
/// holds (`n` down, `N` up = "no search yet" is the only honest answer),
/// a cancelled prompt leaves no stale aim, and a fresh `/` search resets
/// the memory to forward.
#[test]
fn the_backward_search_commits_up_and_the_repeat_rides_its_direction() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Screen;
    ui.screen = "alpha ERROR top\nbeta quiet\nalpha error bottom".into();
    ui.screen_h = 10;
    ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
        target: "ra:1.0".into(),
        pane_id: "%1".into(),
        session: "ra".into(),
        window: "1".into(),
        command: "bash".into(),
        dead: false,
    }];
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    handle_key(&mut ui, &board, key(KeyCode::F(2), KeyModifiers::NONE)).unwrap();
    assert!(ui.copy.is_some(), "F2 must enter copy mode");
    // Copy mode enters at the BOTTOM row (the live edge) — the natural
    // place to search up from.
    let cp = ui.copy.expect("entered");
    assert_eq!(cp.cursor.row, 2, "the entry cursor sits on the last line");

    // Legacy: before any search `N` has nothing to repeat — it says so.
    handle_key(&mut ui, &board, key(KeyCode::Char('N'), KeyModifiers::NONE)).unwrap();
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("no search yet")),
        "no memory yet: {:?}",
        ui.toasts.iter().map(|t| &t.text).collect::<Vec<_>>()
    );

    // The `?` prompt is born aimed up; Esc cancels it AND the aim (a
    // stale aim must not leak into a later prompt).
    handle_key(&mut ui, &board, key(KeyCode::Char('?'), KeyModifiers::NONE)).unwrap();
    assert!(
        ui.copy_search.is_some() && ui.copy_search_back,
        "? opens the up-aimed prompt"
    );
    handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
    assert!(
        ui.copy_search.is_none() && !ui.copy_search_back,
        "cancel clears the aim"
    );

    // Reopen, type a LOWERCASE needle, commit: the jump goes UP from the
    // bottom row onto the uppercase hit — smart-case matched it.
    handle_key(&mut ui, &board, key(KeyCode::Char('?'), KeyModifiers::NONE)).unwrap();
    for ch in "error".chars() {
        handle_key(&mut ui, &board, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
    }
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    let cp = ui.copy.expect("a commit keeps copy mode");
    assert!(ui.copy_last_back, "the memory carries the ? aim");
    assert_eq!(
        cp.cursor.row, 0,
        "the commit jumped UP onto the uppercase hit"
    );
    assert_eq!(ui.copy_hit, Some((0, 2)), "smart-case counted both rows");

    // `n` repeats the search's OWN way (up): strictly before row 0 wraps
    // to the last match — the bottom row.
    handle_key(&mut ui, &board, key(KeyCode::Char('n'), KeyModifiers::NONE)).unwrap();
    let cp = ui.copy.expect("copy mode held");
    assert_eq!(
        cp.cursor.row, 2,
        "`n` rides the backward memory (wraps down here)"
    );

    // `N` inverts (down): from the bottom row it wraps to the top hit.
    handle_key(&mut ui, &board, key(KeyCode::Char('N'), KeyModifiers::NONE)).unwrap();
    let cp = ui.copy.expect("copy mode held");
    assert_eq!(cp.cursor.row, 0, "`N` inverts the memory");

    // A fresh `/` search resets the memory to forward: from row 0 the
    // commit jumps DOWN, and `n` keeps walking forward (wrap).
    handle_key(&mut ui, &board, key(KeyCode::Char('/'), KeyModifiers::NONE)).unwrap();
    assert!(!ui.copy_search_back, "the / prompt is born forward");
    for ch in "error".chars() {
        handle_key(&mut ui, &board, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
    }
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    let cp = ui.copy.expect("copy mode held");
    assert!(!ui.copy_last_back, "the forward commit reset the memory");
    assert_eq!(
        cp.cursor.row, 2,
        "the forward commit jumped DOWN past the cursor"
    );
    handle_key(&mut ui, &board, key(KeyCode::Char('n'), KeyModifiers::NONE)).unwrap();
    let cp = ui.copy.expect("copy mode held");
    assert_eq!(
        cp.cursor.row, 0,
        "`n` rides the forward memory (wraps up here)"
    );
}

pub(crate) fn bare_ui() -> Ui {
    bare_ui_at(std::env::temp_dir().join("drover-keys.db"))
}

/// The bare console over a NAMED store: tests that assert store CONTENT
/// (counts, rows) need isolation — the shared `drover-keys.db` is a
/// parallel-test hazard (a name a sibling test armed flips a plain
/// receipt into a twin receipt; wave 1418's pin flaked exactly so).
pub(crate) fn bare_ui_at(db: std::path::PathBuf) -> Ui {
    let (wake, _wr) = mpsc::channel::<()>(1);
    let (req, _rr) = mpsc::channel::<UiRequest>(1);
    let (job_tx, jobs) = std::sync::mpsc::channel::<JobDone>();
    let (send_tx, _send_rx) = std::sync::mpsc::sync_channel::<SendJob>(SEND_QUEUE_CAP);
    let (read_tx, _read_rx) = std::sync::mpsc::sync_channel::<ReadJob>(READ_QUEUE_CAP);
    Ui {
        own_session: None,
        board: drover_core::board::shared(),
        store: Arc::new(Store::load(db)),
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
        view: View::Hosts,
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

pub(crate) fn esc() -> KeyEvent {
    let mut k = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
    k.kind = KeyEventKind::Press;
    k
}

pub(crate) fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
    let mut k = KeyEvent::new(code, mods);
    k.kind = KeyEventKind::Press;
    k
}

/// Wave 637 (live find 636): HELP documents "ctrl+e (or End) snap to
/// live", but `screen_keys` never handled `KeyCode::End` — a documented
/// key that did nothing. The frame must not lie: End snaps exactly like
/// ctrl+e and never leaks into the agent's input line.
#[test]
fn end_snaps_the_screen_to_live_and_never_leaks_into_the_input() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Screen;
    ui.screen = (1..=30)
        .map(|i| format!("line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    ui.screen_h = 10;
    ui.scroll_by(i32::from(ui.max_scroll()));
    assert!(ui.scroll > 0, "precondition: scrolled back");
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, key(KeyCode::End, KeyModifiers::NONE)).unwrap();
    assert_eq!(ui.scroll, 0, "End snaps to live");
    assert!(
        ui.input.as_str().is_empty(),
        "End never types into the input line"
    );
    assert!(ui.modal.is_none(), "End opens nothing");
    // ctrl+e stays the same snap (pair regression on the same arm).
    ui.scroll_by(i32::from(ui.max_scroll()));
    assert!(ui.scroll > 0, "scrolled back again");
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('e'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert_eq!(ui.scroll, 0, "ctrl+e unchanged");
}

/// Wave 1047 (the 637 class): ctrl+b/f are ADVERTISED word steps — the F1
/// help ("ctrl+b/f word step"), the README's input-line row, and the
/// router's own arm ("the editor takes it in both regimes") — and the
/// editor refused them: the router fed the editor, the editor's
/// `_ => handled = false` dropped the key, the caret stood still. A
/// documented dead key on the product's main keyboard. The pin holds the
/// REAL grammar through the REAL router: with a draft the caret steps
/// words and NOTHING else moves (the fleet/pane aim stays — the
/// no-switch-under-a-draft rule); on an empty line the keys change
/// nothing at all (no browse, no fleet switch, no typing).
#[test]
fn ctrl_b_f_word_step_moves_the_caret_and_never_the_fleet() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Screen;
    ui.screen = "PINBODY".into();
    ui.screen_h = 10;
    ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
        target: "ra:1.0".into(),
        pane_id: "%1".into(),
        session: "ra".into(),
        window: "1".into(),
        command: "bash".into(),
        dead: false,
    }];
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    // A draft on the line: the editor owns ctrl+b/f — the caret steps
    // words, the pane aim (and the view, and the text) stay put.
    for ch in "two words here".chars() {
        handle_key(&mut ui, &board, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
    }
    assert_eq!(
        ui.input.as_str(),
        "two words here",
        "the draft rode in whole"
    );
    assert_eq!(
        ui.input.cursor(),
        ui.input.as_str().len(),
        "caret at the tail"
    );
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('b'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert_eq!(
        &ui.input.as_str()[ui.input.cursor()..],
        "here",
        "ctrl+b stepped to the word's head"
    );
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('b'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert_eq!(
        &ui.input.as_str()[ui.input.cursor()..],
        "words here",
        "the second b crossed the space"
    );
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('f'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert_eq!(
        &ui.input.as_str()[ui.input.cursor()..],
        " here",
        "ctrl+f stepped to the word's end"
    );
    assert_eq!(ui.pane_idx, 0, "the pane aim never moved");
    assert_eq!(ui.view, View::Screen, "no view switch under a draft");
    // The empty line: the router's arm feeds the editor in BOTH regimes —
    // and the editor's word step on an empty line is an honest no-op (no
    // pane browse, no fleet move, no stray typing).
    handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
    assert!(ui.input.as_str().is_empty(), "esc cleared the draft");
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('b'), KeyModifiers::CONTROL),
    )
    .unwrap();
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('f'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert!(
        ui.input.as_str().is_empty(),
        "b/f on an empty line type nothing"
    );
    assert_eq!(ui.pane_idx, 0, "the empty line's b/f never browses panes");
    assert_eq!(ui.view, View::Screen, "no view switch on the empty regime");
}

/// The 726 live find: the board's `/` filter is a typing context, but
/// the global digit arm ran first — `w726` lost the `2` (same view,
/// invisible) and `1` yanked the console to [screen] mid-word. While
/// the filter types, digits are QUERY TEXT; with the filter closed
/// they jump views (the unchanged contract).
#[test]
fn digits_type_into_the_board_filter_instead_of_switching_views() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Workflows;
    ui.wf_filter.typing = true;
    let board = ui.board.blocking_read().clone();
    for ch in ['1', '2', '3'] {
        handle_key(&mut ui, &board, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
        assert_eq!(
            ui.view,
            View::Workflows,
            "`{ch}` must not switch the view while the filter types"
        );
        assert!(
            ui.wf_filter.text().contains(ch),
            "`{ch}` must land in the filter query"
        );
        assert!(ui.wf_filter.typing, "typing stays on");
    }
    // Esc closes the filter (the honest exit) — and THEN the digits
    // jump views again.
    handle_key(&mut ui, &board, esc()).unwrap();
    assert!(!ui.wf_filter.typing, "esc leaves the filter");
    handle_key(&mut ui, &board, key(KeyCode::Char('3'), KeyModifiers::NONE)).unwrap();
    assert_eq!(ui.view, View::Hosts, "closed filter: digits jump again");
}

/// Wave 637 (live find 636): the footer said "2 workflows" — a literal
/// from the first commit, never wired to the board (0 on the board, 2 in
/// the footer). The footer is the keys of the moment; the honest counts
/// live in the header (hosts · active · needs-you). The pin: keys render,
/// counts don't.
#[test]
fn the_screen_footer_carries_keys_not_counts() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let board = ui.board.blocking_read().clone();
    let backend = ratatui::backend::TestBackend::new(150, 44);
    let mut term = ratatui::Terminal::new(backend).unwrap();
    term.draw(|f| render(f, &board, &mut ui)).unwrap();
    let buf = term.backend().buffer();
    let footer: String = (0..150).map(|x| buf[(x, 43)].symbol()).collect();
    assert!(
        footer.contains("ctrl+q quit"),
        "the keys footer renders: {footer}"
    );
    assert!(
        !footer.contains("workflows"),
        "no counts in the keys footer: {footer}"
    );
}

/// Wave 650 (live find, NEEDS YOU under load): four parked runs made the
/// badge "!! 4 need you" — a pluralized one-off while every other surface
/// (toasts, the OSC9 notification, the screen-view box, README) keeps the
/// fixed phrase. The badge is THE alarm: it says needs you, the same way,
/// at any count.
#[test]
fn the_badge_says_needs_you_at_any_count() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let now = drover_core::now_ms();
    let mk = |id: &str, name: &str| drover_core::workflow::Workflow {
        id: id.into(),
        name: name.into(),
        sources: Vec::new(),
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        prompt: "p".into(),
        verify: None,
        max_iterations: 1,
        require_gate: true,
        state: "needs_human".into(),
        iterations: 0,
        fired_task: None,
        note: None,
        created_at: now,
        state_changed_at: now,
        wake_at: None,
        fired_task_status: None,
    };
    {
        let mut b = ui.board.blocking_write();
        b.workflows = vec![
            mk("a", "w650a"),
            mk("b", "w650b"),
            mk("c", "w650c"),
            mk("m", "w650m"),
        ];
    }
    let board = ui.board.blocking_read().clone();
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 44)).unwrap();
    term.draw(|f| render(f, &board, &mut ui)).unwrap();
    let buf = term.backend().buffer();
    let header: String = (0..150).map(|x| buf[(x, 0)].symbol()).collect();
    assert!(
        header.contains("!! 4 needs you"),
        "the fixed phrase at any count: {header}"
    );
    assert!(
        !header.contains("4 need you"),
        "no pluralized one-off: {header}"
    );
}

/// Wave 637 (live find 636): README, the host card title and the [3]
/// footer document `m model`; HELP (F1) omitted it. The discoverability
/// surface must carry the same verb set as the surfaces it explains.
#[test]
fn help_documents_every_hosts_view_verb() {
    for verb in [
        "m model",
        "K key",
        "d re-scan",
        "/ search",
        "S search the whole fleet",
    ] {
        assert!(crate::help::HELP.contains(verb), "HELP carries `{verb}`");
    }
}

/// Wave 640 (live find): the arm form's popup was a static 14 rows while
/// its content wraps to 15–17 — on the STANDARD 150×44 a gated re-arm
/// (`R` on an ended gated workflow) hid the gate row below the fold at
/// focus 0, the very field that says a human must approve. The popup
/// now sizes itself from its rows' wrap math (`form_height`).
#[test]
fn the_gated_rearm_form_shows_its_gate_row_at_the_standard_size() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    ui.view = View::Workflows;
    ui.modal = Some(Modal::ArmForm(ArmFormData {
        field: 0,
        name: TextEditor::from("w640-base"),
        dst: TextEditor::from("local"),
        prompt: TextEditor::from("reply with the single token BASE640_OK and nothing else"),
        verify: TextEditor::new("", true),
        verify_on: TextEditor::new("", true),
        max_iter: TextEditor::from("1"),
        wake_in: TextEditor::new("", true),
        join_any: false,
        gate: true,
        src: TextEditor::new("", true),
    }));
    let frame = form_frame(&mut ui);
    assert!(
        frame.contains("gate    YES — parked for a human"),
        "the gate row renders without any scrolling:\n{frame}"
    );
}

/// Same class: the fresh arm form (gate off) fits entirely too — the
/// submit hint used to be the budget's first casualty even at 150×44.
#[test]
fn the_fresh_arm_form_shows_its_submit_hint() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    ui.view = View::Workflows;
    ui.modal = Some(Modal::ArmForm(ArmFormData {
        field: 0,
        name: TextEditor::new("", true),
        dst: TextEditor::new("", true),
        prompt: TextEditor::new("", true),
        verify: TextEditor::new("", true),
        verify_on: TextEditor::new("", true),
        max_iter: TextEditor::new("", true),
        wake_in: TextEditor::new("", true),
        join_any: false,
        gate: false,
        src: TextEditor::new("", true),
    }));
    let frame = form_frame(&mut ui);
    assert!(
        frame.contains("tab next · ⏎ arm · ctrl+j newline · esc cancel"),
        "the submit hint renders at the standard size:\n{frame}"
    );
}

/// The other stretched popups carry their tails too: the pane form's
/// "name optional (defaults to the cli)" and the key form's "esc
/// cancel" were the fold's regular victims at the static heights.
#[test]
fn the_pane_and_key_forms_show_their_tail_hints() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    ui.view = View::Screen;
    ui.modal = Some(Modal::PaneForm {
        field: 0,
        agent: TextEditor::from("local"),
        name: TextEditor::new("", true),
        cwd: crate::text_editor::TextEditor::new("", true),
        cli_idx: 0,
        clis: vec![0],
        job: None,
    });
    let frame = form_frame(&mut ui);
    assert!(
        frame.contains("name optional (defaults to") && frame.contains("the cli)"),
        "the pane form's name hint renders (wrapped):\n{frame}"
    );
    ui.modal = Some(Modal::KeyForm {
        agent: "local".into(),
        kind: AgentKind::Opencode,
        provider: "openrouter".into(),
        value: TextEditor::new("", true),
        path: "/home/kkk/.local/share/opencode/auth.json".into(),
    });
    let frame = form_frame(&mut ui);
    assert!(
        frame.contains("esc cancel"),
        "the key form's esc hint renders:\n{frame}"
    );
}

/// Wave 804: the key form's editor renders BULLETS — the hint
/// "(shown masked: the key never renders in full)" used to lie (the
/// raw text rode form_line and the whole secret sat in the frame).
/// Pinned through a REAL frame render, paste included.
#[test]
fn the_key_form_never_renders_the_secret() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    ui.modal = Some(Modal::KeyForm {
        agent: "local".into(),
        kind: AgentKind::Opencode,
        provider: "openrouter".into(),
        value: TextEditor::from("sk-abc123def456ghi789"),
        path: "/home/kkk/.local/share/opencode/auth.json".into(),
    });
    let frame = form_frame(&mut ui);
    assert!(
        !frame.contains("abc123def456"),
        "the secret leaks into the frame:\n{frame}"
    );
    assert!(
        !frame.contains("sk-"),
        "the key's head leaks into the frame:\n{frame}"
    );
    assert!(
        frame.matches('•').count() >= 21,
        "one bullet per character of the key:\n{frame}"
    );
    assert!(
        frame.contains("(shown masked: the key never renders in full)"),
        "the hint stays:\n{frame}"
    );
}

/// Wave 642 (live find 641): the pickers sat in the PERCENT bucket
/// (`centered(60, 50)`) and a percent height clips the modal's OWN
/// rows when the content grows — the src picker's keys line was below
/// the fold at the STANDARD 150×44. Heights are now content-sized
/// (`picker_popup`); the elastic scrollers keep the percent bucket.
#[test]
fn the_src_picker_shows_its_keys_line_at_the_standard_size() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    ui.view = View::Workflows;
    let mut form = ArmFormData {
        field: 8,
        name: TextEditor::new("", true),
        dst: TextEditor::from("local"),
        prompt: TextEditor::new("", true),
        verify: TextEditor::new("", true),
        verify_on: TextEditor::new("", true),
        max_iter: TextEditor::new("", true),
        wake_in: TextEditor::new("", true),
        join_any: false,
        gate: false,
        src: TextEditor::new("", true),
    };
    form.dst = TextEditor::from("local");
    ui.modal = Some(Modal::SrcPicker(SrcPickerState {
        form,
        agent: "local".into(),
        hosts: vec!["local".into()],
        host_idx: 0,
        tasks: (0..40u16)
            .map(|i| drover_core::remote_agents_shared::AutonomousTask {
                id: format!("t{i}"),
                initiator: None,
                prompt: format!("task {i}"),
                status: drover_core::remote_agents_shared::TaskStatus::Done,
                result: None,
                error: None,
                created_at: 1,
                started_at: None,
                finished_at: None,
                exit_code: None,
            })
            .collect(),
        picked: vec![],
        cursor: 0,
        query: TextEditor::new("", true),
        typing: false,
        win: 0,
    }));
    let frame = form_frame(&mut ui);
    assert!(
        frame.contains("PgUp/PgDn page"),
        "the src picker's keys line renders (the 641 live find):\n{frame}"
    );
}

/// Same class, the other three fixed-content modals: the dialogs tail
/// counter, the model hint and the confirm keys all fit their popup
/// now — and stay visible when the terminal is SHORTER than the old
/// percent would have cared about.
#[test]
fn the_dialogs_models_and_confirm_modals_fit_their_rows() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    ui.view = View::Hosts;
    use drover_core::remote_agents_shared::SessionMeta;
    let mk = |id: &str| SessionMeta {
        provider: "opencode".into(),
        id: id.into(),
        title: format!("dialog {id}"),
        updated: 0,
        cwd: Some("/tmp".into()),
        resumable: true,
    };
    let sessions: Vec<SessionMeta> = (0..40).map(|i| mk(&format!("s{i}"))).collect();
    ui.modal = Some(Modal::DialogPicker {
        query: crate::text_editor::TextEditor::new("", false),
        typing: false,
        win: 0,
        agent: "local".into(),
        agent_id: "aid".into(),
        sessions,
        active: vec![],
        cursor: 0,
    });
    let frame = form_frame(&mut ui);
    assert!(
        frame.contains("… 14 of 40"),
        "the dialogs tail renders in the popup:\n{frame}"
    );
    ui.modal = Some(Modal::ModelPicker(crate::model_picker::ModelPickerState {
        path: String::new(),
        query: crate::text_editor::TextEditor::new("", false),
        typing: false,
        win: 0,
        agent: "local".into(),
        kind: AgentKind::Opencode,
        models: (0..30).map(|i| format!("opencode/model-{i:02}")).collect(),
        current: None,
        cursor: 0,
        job: None,
    }));
    let frame = form_frame(&mut ui);
    assert!(
        frame.contains("a letter jumps to its first match · / filters the list"),
        "the model picker's hint renders:\n{frame}"
    );
    ui.modal = Some(Modal::Confirm {
        question: "cancel workflow 'w642'?".into(),
        then_do: Box::new(Action::CancelWorkflow {
            id: "w642".into(),
            name: "w642".into(),
        }),
        restore: None,
    });
    let frame = form_frame(&mut ui);
    assert!(
        frame.contains("y yes · any other key no") && frame.contains("cancel workflow 'w642'?"),
        "the confirm question and keys render:\n{frame}"
    );
}

/// Wave 944 (the screen's x-word reaches the info reader): the help's
/// hand-wrapped lines SLICE at narrow widths and the tails are
/// unreachable (the help has no horizontal reader) — an unstated cut
/// hides content forever. The title names the cut (` x{N}+`, the
/// screen's badge word) whenever any info row exceeds the slice.
/// Wave 945 restored the hand-wrap contract (every line ≤ 72): the
/// STANDARD slice (73) now fits the real help and reads bare — the
/// badge speaks only where the geometry is genuinely below contract
/// (60 cols → slice 55 < 72).
#[test]
fn the_info_title_speaks_the_crop_at_narrow_geometry() {
    let (mut ui, _cap) = direct_mode_tests::ui_with_engine();
    ui.modal = Some(Modal::Info {
        title: " help ".into(),
        body: crate::help::HELP.into(),
        scroll: 0,
        filter: None,
        applied: String::new(),
    });
    let wide = form_frame_at(&mut ui, 150, 44);
    let total = crate::help::HELP.lines().count();
    assert!(
        wide.contains(&format!("┌ help  ▕ 1-18 of {total}─")),
        "the standard help honors the wrap contract (≤72 ≤ slice 73) and speaks \
         its reading position (the 884 family — the window is named):\n{wide}"
    );
    let narrow = form_frame_at(&mut ui, 60, 16);
    // The full render's modal body is the frame minus the rails (60×14):
    // the popup clamps to 12 (inner 10), the body window is 9 + footer.
    assert!(
        narrow.contains(&format!(" help  ▕ 1-9 of {total} x55+")),
        "below contract the cut is named with the family x-word, the position \
         rides the shrunken window:\n{narrow}"
    );
    // A body that fits both ways reads bare — the badge never lies.
    ui.modal = Some(Modal::Info {
        title: " help ".into(),
        body: "short body".into(),
        scroll: 0,
        filter: None,
        applied: String::new(),
    });
    let bare = form_frame_at(&mut ui, 150, 44);
    assert!(
        bare.contains("┌ help ─"),
        "a fitting info reads bare:\n{bare}"
    );
}

/// Wave 644 (live find): the palette was the LAST fixed-content modal in
/// the percent bucket (`centered(44, 50)`): at the STANDARD 150×44 the
/// popup carried ~8 dead rows under its hint, and on a short terminal
/// `j` could move the cursor onto items the fold had clipped (blind
/// Enter). The popup sizes from its own rows now (`popup_height`) — the
/// hint is the last inner row, the border hugs it.
/// The palette popup hugs its rows at the standard size (wave 644 —
/// the 642 lesson's last straggler): the popup sizes from its own rows
/// now (`popup_height`) — the hint is the last inner row, the border
/// hugs it.
#[test]
fn the_palette_popup_hugs_its_rows_at_the_standard_size() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    ui.view = View::Workflows;
    ui.modal = Some(Modal::Palette {
        items: crate::palette::cmds_for(true),
        query: crate::text_editor::TextEditor::default(),
        cursor: 0,
    });
    let frame = form_frame(&mut ui);
    let lines: Vec<&str> = frame.lines().collect();
    let (hint_row, hint_col) = lines
        .iter()
        .enumerate()
        .find_map(|(i, l)| {
            l.find("type to filter")
                .map(|b| (i, l[..b].chars().count()))
        })
        .expect("the palette hint renders at 150x44");
    // The width is the same elastic 44% the geometry arm computes; the
    // hint is the popup's last inner row, so the row below is the
    // popup's own bottom border (before the fix, percent rows sat
    // between them).
    let w = crate::palette::popup_width(150) as usize;
    let chars: Vec<char> = lines[hint_row + 1].chars().collect();
    let x = hint_col - 1; // the popup's left border (rows start one col in)
    assert_eq!(chars[x], '└', "the border hugs the hint:\n{frame}");
    assert_eq!(chars[x + w - 1], '┘', "the border hugs the hint:\n{frame}");
    assert!(
        chars[x + 1..x + w - 1].iter().all(|&c| c == '─'),
        "the border hugs the hint (no dead rows below):\n{frame}"
    );
}

/// Wave 645 (live find): on a NARROW terminal the pickers' elastic
/// percent width cut their own header hints mid-phrase — the palette
/// lost its `close` (`…⏎ run · esc`), the dialogs and model hints
/// wrapped onto a second line. The popup width now fits the popup's
/// own rows (the elastic percent is only the floor): at 100×26 every
/// hint renders whole, on one line.
#[test]
fn the_picker_hints_survive_a_narrow_terminal() {
    use drover_core::remote_agents_shared::SessionMeta;
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    ui.view = View::Hosts;

    ui.modal = Some(Modal::Palette {
        items: crate::palette::cmds_for(true),
        query: crate::text_editor::TextEditor::default(),
        cursor: 0,
    });
    let frame = form_frame_at(&mut ui, 100, 26);
    assert!(
        frame.contains("⏎ run · esc close"),
        "the palette hint renders whole at 100x26:\n{frame}"
    );

    let mk = |id: &str| SessionMeta {
        provider: "opencode".into(),
        id: id.into(),
        title: "(без названия)".into(),
        updated: 1,
        cwd: None,
        resumable: true,
    };
    ui.modal = Some(Modal::DialogPicker {
        query: crate::text_editor::TextEditor::new("", false),
        typing: false,
        win: 0,
        agent: "local".into(),
        agent_id: "aid".into(),
        sessions: (0..40).map(|i| mk(&format!("s{i}"))).collect(),
        active: vec![],
        cursor: 0,
    });
    let frame = form_frame_at(&mut ui, 100, 26);
    assert!(
        frame.contains("g/G ends · ⏎ resume · esc cancel"),
        "the dialogs hint renders whole at 100x26:\n{frame}"
    );

    ui.modal = Some(Modal::ModelPicker(crate::model_picker::ModelPickerState {
        path: String::new(),
        query: crate::text_editor::TextEditor::new("", false),
        typing: false,
        win: 0,
        agent: "local".into(),
        kind: AgentKind::Opencode,
        models: (0..30).map(|i| format!("opencode/model-{i:02}")).collect(),
        current: None,
        cursor: 0,
        job: None,
    }));
    let frame = form_frame_at(&mut ui, 100, 26);
    assert!(
        frame.contains("⏎ set · esc cancel"),
        "the model hint renders whole at 100x26:\n{frame}"
    );
}

/// Wave 643: the history-search hits page like every other list (the
/// wave-10 pattern via `page_cursor`): PgUp/PgDn move HITS_VISIBLE rows
/// with a clamp, g/G jump the ends, ⏎/esc keep their contracts. On the
/// real `handle_key` routing.
#[test]
fn search_hits_page_jump_and_keep_their_contracts() {
    use drover_core::remote_agents_shared::SessionSearchHit;
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    ui.view = View::Workflows;
    let mk = |i: usize| SessionSearchHit {
        provider: "opencode".into(),
        session_id: format!("s{i}"),
        title: format!("dialog {i}"),
        role: "user".into(),
        snippet: format!("match {i}"),
        ts: None,
        seq: i as u32,
        score: 1.0,
        match_count: 1,
        cwd: None,
    };
    let hits: Vec<SessionSearchHit> = (0..30).map(mk).collect();
    let board = ui.board.blocking_read().clone();
    let open = |ui: &mut Ui, cursor: usize| {
        ui.modal = Some(Modal::SearchHits {
            agent: "local".into(),
            hits: hits.clone(),
            cursor,
            win: 0,
        });
    };
    let cursor_of = |ui: &Ui| match &ui.modal {
        Some(Modal::SearchHits { cursor, .. }) => *cursor,
        other => panic!("the hits stay, got {other:?}"),
    };
    open(&mut ui, 0);
    handle_key(&mut ui, &board, key(KeyCode::PageDown, KeyModifiers::NONE)).unwrap();
    assert_eq!(
        cursor_of(&ui),
        crate::transcript::HITS_VISIBLE,
        "one page down"
    );
    open(&mut ui, 29);
    handle_key(&mut ui, &board, key(KeyCode::PageDown, KeyModifiers::NONE)).unwrap();
    assert_eq!(cursor_of(&ui), 29, "clamped at the last hit");
    open(&mut ui, 29);
    handle_key(&mut ui, &board, key(KeyCode::Char('g'), KeyModifiers::NONE)).unwrap();
    assert_eq!(cursor_of(&ui), 0, "g = first hit");
    open(&mut ui, 0);
    handle_key(&mut ui, &board, key(KeyCode::Char('G'), KeyModifiers::NONE)).unwrap();
    assert_eq!(cursor_of(&ui), 29, "G = last hit");
    open(&mut ui, 5);
    handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
    assert!(ui.modal.is_none(), "esc still closes the hits");
}

/// Full-frame text of the standard 150×44 stand with the current modal.
fn form_frame(ui: &mut Ui) -> String {
    form_frame_at(ui, 150, 44)
}

/// Full-frame text at an arbitrary size (the narrow-terminal pins of
/// wave 645 live at 100×26).
pub(crate) fn form_frame_at(ui: &mut Ui, w: u16, h: u16) -> String {
    let board = ui.board.blocking_read().clone();
    let backend = ratatui::backend::TestBackend::new(w, h);
    let mut term = ratatui::Terminal::new(backend).unwrap();
    term.draw(|f| render(f, &board, ui)).unwrap();
    let buf = term.backend().buffer();
    (0..h)
        .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

fn modals() -> Vec<(&'static str, Modal)> {
    vec![
        (
            "PaneForm",
            Modal::PaneForm {
                field: 0,
                agent: TextEditor::from("local"),
                name: TextEditor::new("", true),
                cwd: crate::text_editor::TextEditor::new("", true),
                cli_idx: 0,
                clis: vec![0],
                job: None,
            },
        ),
        (
            "ArmForm",
            Modal::ArmForm(ArmFormData {
                join_any: false,
                field: 0,
                name: TextEditor::new("", true),
                dst: TextEditor::new("", true),
                prompt: TextEditor::new("", true),
                verify: TextEditor::new("", true),
                verify_on: TextEditor::new("", true),
                max_iter: TextEditor::new("", true),
                wake_in: TextEditor::new("", true),
                gate: false,
                src: TextEditor::new("", true),
            }),
        ),
        (
            "SendForm",
            Modal::SendForm {
                field: 0,
                to: TextEditor::from("local"),
                topic: TextEditor::new("", true),
                payload: TextEditor::new("", true),
                inbox_return: None,
            },
        ),
        (
            "ModelPicker",
            Modal::ModelPicker(crate::model_picker::ModelPickerState {
                path: String::new(),
                agent: "local".into(),
                kind: AgentKind::Opencode,
                models: vec!["openrouter/x".into(), "openrouter/y".into()],
                current: None,
                cursor: 0,
                job: None,
                query: crate::text_editor::TextEditor::new("", false),
                typing: false,
                win: 0,
            }),
        ),
        (
            "ModelPicker (loading)",
            Modal::ModelPicker(crate::model_picker::ModelPickerState {
                path: String::new(),
                agent: "local".into(),
                kind: AgentKind::Opencode,
                models: Vec::new(),
                current: None,
                cursor: 0,
                job: Some(9),
                query: crate::text_editor::TextEditor::new("", false),
                typing: false,
                win: 0,
            }),
        ),
        (
            "KeyForm",
            Modal::KeyForm {
                agent: "local".into(),
                kind: AgentKind::Opencode,
                provider: "openrouter".into(),
                value: TextEditor::new("", true),
                path: "/home/kkk/.local/share/opencode/auth.json".into(),
            },
        ),
        (
            "ModelForm",
            Modal::ModelForm {
                path: String::new(),
                agent: "local".into(),
                kind: AgentKind::Opencode,
                value: TextEditor::new("", true),
            },
        ),
        (
            "DialogPicker",
            Modal::DialogPicker {
                agent: "local".into(),
                agent_id: "aid".into(),
                sessions: vec![drover_core::remote_agents_shared::SessionMeta {
                    provider: "opencode".into(),
                    id: "ses_1".into(),
                    title: "t".into(),
                    updated: 0,
                    cwd: None,
                    resumable: true,
                }],
                active: Vec::new(),
                cursor: 0,
                query: crate::text_editor::TextEditor::new("", false),
                typing: false,
                win: 0,
            },
        ),
        (
            "ResumeForm",
            Modal::ResumeForm {
                agent: "local".into(),
                agent_id: "aid".into(),
                provider: "opencode".into(),
                id: "ses_1".into(),
                title: "t".into(),
                prompt: TextEditor::new("", true),
            },
        ),
        (
            "SearchForm",
            Modal::SearchForm {
                agent: "local".into(),
                query: TextEditor::new("", true),
            },
        ),
        (
            "SearchHits",
            Modal::SearchHits {
                agent: "local".into(),
                hits: vec![],
                cursor: 0,
                win: 0,
            },
        ),
        (
            "FleetSearchForm",
            Modal::FleetSearchForm {
                query: TextEditor::new("", true),
            },
        ),
        (
            "FleetHits",
            Modal::FleetHits {
                rows: vec![crate::fleet_search::FleetRow {
                    agent: "local".into(),
                    hit: sample_hit(),
                }],
                cursor: 0,
                notes: Vec::new(),
                win: 0,
            },
        ),
        // FleetTranscript is deliberately absent (like TranscriptView /
        // SrcPicker): Esc goes BACK to the fleet hits — "still a modal"
        // is the contract there, pinned by a dedicated routing test.
        (
            "Confirm",
            Modal::Confirm {
                question: "sure?".into(),
                then_do: Box::new(Action::CancelWorkflow {
                    id: "x".into(),
                    name: "x".into(),
                }),
                restore: None,
            },
        ),
        (
            "Info",
            Modal::Info {
                title: "t".into(),
                body: "b".into(),
                scroll: 0,
                filter: None,
                applied: String::new(),
            },
        ),
        (
            "TaskTranscript",
            Modal::TaskTranscript {
                verify: Vec::new(),
                wf_id: None,
                verify_ts: 0,
                wf_name: "w".into(),
                agent: "local".into(),
                task: Some(sample_task()),
                scroll: 0,
                hx: 0,
                at_tail: false,
                receipt: None,
                job: None,
                restore: None,
                filter: None,
                applied: String::new(),
                history: Vec::new(),
                hcur: 0,
            },
        ),
        (
            "TaskTranscript (loading)",
            Modal::TaskTranscript {
                verify: Vec::new(),
                wf_id: None,
                verify_ts: 0,
                wf_name: "w".into(),
                agent: "local".into(),
                task: None,
                scroll: 0,
                hx: 0,
                at_tail: false,
                receipt: None,
                job: Some(9),
                restore: None,
                filter: None,
                applied: String::new(),
                history: Vec::new(),
                hcur: 0,
            },
        ),
        (
            "Inbox",
            Modal::Inbox {
                mail: Vec::new(),
                cursor: 0,
                query: crate::text_editor::TextEditor::default(),
                typing: false,
            },
        ),
        (
            "EnvelopeDetail",
            Modal::EnvelopeDetail {
                env: drover_core::envelope::Envelope {
                    id: "e".into(),
                    to_agent: "local".into(),
                    topic: "t".into(),
                    payload: "p".into(),
                    from: "drover-kkk".into(),
                    state: "replied".into(),
                    task_id: None,
                    reply: Some("r".into()),
                    created_at: 1,
                    delivered_at: None,
                    delivery_note: None,
                },
                scroll: 0,
                hx: 0,
                row: 0,
                query: crate::text_editor::TextEditor::default(),
            },
        ),
        (
            "Palette",
            Modal::Palette {
                items: palette::workflow_cmds(),
                query: crate::text_editor::TextEditor::default(),
                cursor: 0,
            },
        ),
        (
            "Navigator",
            Modal::Navigator {
                query: crate::text_editor::TextEditor::default(),
                cursor: 0,
            },
        ),
        (
            "Journal",
            Modal::Journal {
                can_stop: false,
                can_read: false,
                entries: vec![
                    drover_core::board::JournalLine {
                        t: 0,
                        agent: Some("kkk".into()),
                        line: "host joined".into(),
                    },
                    drover_core::board::JournalLine {
                        t: 0,
                        agent: None,
                        line: "connected · session ab12".into(),
                    },
                ],
                query: crate::text_editor::TextEditor::default(),
                cursor: 0,
                hx: 0,
            },
        ),
        ("Settings", Modal::Settings),
        (
            "HostDiag",
            Modal::HostDiag {
                name: "kkk".into(),
                job: 1,
                res: Some(Ok("wire answered in 12 ms\n\nup 2 days".into())),
            },
        ),
    ]
}

pub(crate) fn sample_task() -> drover_core::remote_agents_shared::AutonomousTask {
    drover_core::remote_agents_shared::AutonomousTask {
        id: "t-1".into(),
        initiator: None,
        prompt: "p".into(),
        status: drover_core::remote_agents_shared::TaskStatus::Done,
        result: Some("all green".into()),
        error: None,
        created_at: 0,
        started_at: None,
        finished_at: None,
        exit_code: Some(0),
    }
}

fn sample_hit() -> drover_core::remote_agents_shared::SessionSearchHit {
    drover_core::remote_agents_shared::SessionSearchHit {
        provider: "opencode".into(),
        session_id: "s1".into(),
        title: "dialog".into(),
        role: "user".into(),
        snippet: "match".into(),
        ts: None,
        seq: 0,
        score: 1.0,
        match_count: 1,
        cwd: None,
    }
}

#[test]
fn esc_closes_every_modal_for_real() {
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    for (name, modal) in modals() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        ui.modal = Some(modal);
        let m = ui.modal.clone().unwrap();
        modal_key(&mut ui, &board, m, &esc()).unwrap();
        let still_open = ui.modal.is_some();
        // Esc on a transcript goes BACK to the hits (still a modal), Esc
        // on the src picker (P3 #10) goes BACK to the arm form (the
        // typed fields are carried — never dropped), and Esc on the
        // envelope detail (wave 62) goes BACK to the inbox (the mail
        // list re-derives from the board) — the three deliberate
        // exceptions, and none is in this list.
        if name == "EnvelopeDetail" {
            assert!(
                matches!(ui.modal, Some(Modal::Inbox { .. })),
                "{name}: Esc returns to the inbox (the documented exception)"
            );
            continue;
        }
        assert!(
            !still_open,
            "{name}: Esc must close the modal, it stayed open"
        );
    }
}

#[test]
fn a_bare_esc_from_the_board_says_where_the_console_landed() {
    // The 1310/1313/1315/1316 bites: the esc meant for an already-closed
    // modal landed BARE on the board and silently re-aimed the console at
    // [1] — the next n/y typed into the pane instead of the board. The
    // jump is the documented affordance (832, the footers sell `esc
    // screen`); the silence was the defect. Feedback is never invisible.
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Workflows;
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    handle_key(&mut ui, &board, esc()).unwrap();
    assert_eq!(ui.view, View::Screen, "home is the screen (the 832 law)");
    assert!(
        ui.toasts.iter().any(|t| t.text().contains("→ screen")),
        "the landing speaks — no silent re-aim"
    );
}

#[test]
fn the_hosts_tree_esc_speaks_the_same_landing() {
    // One helper serves both management views — the tree's esc is the
    // same jump and says the same word.
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Hosts;
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    handle_key(&mut ui, &board, esc()).unwrap();
    assert_eq!(ui.view, View::Screen, "home is the screen (the 832 law)");
    assert!(
        ui.toasts.iter().any(|t| t.text().contains("→ screen")),
        "the landing speaks from the tree too"
    );
}

#[test]
fn an_esc_closing_a_modal_is_not_the_jump_and_stays_quiet() {
    // The modal esc is its own door: it closes the surface and keeps the
    // view — no jump word, no re-aim. Only the SECOND esc (bare, on the
    // list) jumps, and that one now speaks.
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Workflows;
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    handle_key(&mut ui, &board, key(KeyCode::F(1), KeyModifiers::NONE)).unwrap();
    assert!(ui.modal.is_some(), "F1 opened the help over the board");
    handle_key(&mut ui, &board, esc()).unwrap();
    assert!(ui.modal.is_none(), "esc closed the help");
    assert_eq!(ui.view, View::Workflows, "the view stays on the board");
    assert!(ui.toasts.is_empty(), "the modal close is no jump: quiet");
}

#[test]
fn the_filter_esc_stays_put_and_stays_silent() {
    // Esc while the board filter holds: it clears the filter (the 726
    // law) and touches neither the view nor the toast layer.
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Workflows;
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    handle_key(&mut ui, &board, key(KeyCode::Char('/'), KeyModifiers::NONE)).unwrap();
    handle_key(&mut ui, &board, key(KeyCode::Char('w'), KeyModifiers::NONE)).unwrap();
    assert!(!ui.wf_filter.is_off(), "the filter is typing");
    handle_key(&mut ui, &board, esc()).unwrap();
    assert!(ui.wf_filter.is_off(), "esc cleared the filter");
    assert_eq!(ui.view, View::Workflows, "the filter esc never jumps");
    assert!(ui.toasts.is_empty(), "and stays silent");
}

#[test]
fn esc_exits_copy_mode_for_real() {
    // Same guard class as modals: a copy-mode state that survives Esc
    // would eat every key on the screen view ("dead keyboard").
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Screen;
    ui.screen = "hello world\nsecond line".into();
    ui.screen_h = 10;
    ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
        target: "ra:1.0".into(),
        pane_id: "%1".into(),
        session: "ra".into(),
        window: "1".into(),
        command: "bash".into(),
        dead: false,
    }];
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    // Enter with ctrl+y on the screen view.
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('y'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert!(ui.copy.is_some(), "ctrl+y must enter copy mode");
    // Movement does NOT leak into pane input, and does not exit.
    handle_key(&mut ui, &board, key(KeyCode::Char('j'), KeyModifiers::NONE)).unwrap();
    assert!(ui.copy.is_some());
    assert!(
        ui.input.as_str().is_empty(),
        "copy mode must not type into the pane"
    );
    // Esc closes it for real.
    handle_key(&mut ui, &board, esc()).unwrap();
    assert!(ui.copy.is_none(), "Esc must exit copy mode");
    // And ordinary typing works again afterwards.
    handle_key(&mut ui, &board, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
    assert_eq!(ui.input.as_str(), "x");
}

#[test]
fn copy_search_jumps_repeats_and_esc_cancels_the_prompt_not_copy_mode() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Screen;
    ui.screen = "alpha err beta\nmid err tail\nplain".into();
    ui.screen_h = 10;
    ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
        target: "ra:1.0".into(),
        pane_id: "%1".into(),
        session: "ra".into(),
        window: "1".into(),
        command: "bash".into(),
        dead: false,
    }];
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    let k = |c: KeyCode| key(c, KeyModifiers::NONE);
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('y'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert!(ui.copy.is_some(), "ctrl+y must enter copy mode");
    // `/` opens the prompt; typed chars land in it, NOT in the pane.
    handle_key(&mut ui, &board, k(KeyCode::Char('/'))).unwrap();
    assert_eq!(ui.copy_search.as_deref(), Some(""));
    for c in "err".chars() {
        handle_key(&mut ui, &board, k(KeyCode::Char(c))).unwrap();
    }
    assert_eq!(ui.copy_search.as_deref(), Some("err"));
    assert!(
        ui.input.as_str().is_empty(),
        "the prompt must not type into the pane"
    );
    // Enter commits: prompt closes, cursor lands on the first match
    // ("alpha err beta": col 6), footer indicator 1/2.
    handle_key(&mut ui, &board, k(KeyCode::Enter)).unwrap();
    assert!(ui.copy.is_some());
    assert!(ui.copy_search.is_none());
    assert_eq!(ui.copy.unwrap().cursor, Pos { row: 0, col: 6 });
    assert_eq!(ui.copy_hit, Some((0, 2)));
    // `n` repeats forward: the second match (row 1, col 4), 2/2.
    handle_key(&mut ui, &board, k(KeyCode::Char('n'))).unwrap();
    assert_eq!(ui.copy.unwrap().cursor, Pos { row: 1, col: 4 });
    assert_eq!(ui.copy_hit, Some((1, 2)));
    // `N` goes back.
    handle_key(&mut ui, &board, k(KeyCode::Char('N'))).unwrap();
    assert_eq!(ui.copy.unwrap().cursor, Pos { row: 0, col: 6 });
    assert_eq!(ui.copy_hit, Some((0, 2)));
    // Esc cancels the PROMPT first — copy mode must survive it.
    handle_key(&mut ui, &board, k(KeyCode::Char('/'))).unwrap();
    assert!(ui.copy_search.is_some());
    handle_key(&mut ui, &board, esc()).unwrap();
    assert!(ui.copy_search.is_none(), "Esc cancels the prompt");
    assert!(ui.copy.is_some(), "copy mode stays open after the prompt");
    // Empty prompt + Enter: closes without jumping or inventing a query.
    handle_key(&mut ui, &board, k(KeyCode::Char('/'))).unwrap();
    handle_key(&mut ui, &board, k(KeyCode::Enter)).unwrap();
    assert!(ui.copy_search.is_none());
    assert_eq!(ui.copy_last.as_deref(), Some("err"), "no phantom query");
    // Second Esc leaves copy mode for real (and the search state with it).
    handle_key(&mut ui, &board, esc()).unwrap();
    assert!(ui.copy.is_none());
    assert!(ui.copy_search.is_none() && ui.copy_last.is_none() && ui.copy_hit.is_none());
    // Ordinary typing works again.
    handle_key(&mut ui, &board, k(KeyCode::Char('x'))).unwrap();
    assert_eq!(ui.input.as_str(), "x");
}

#[test]
fn copy_search_without_a_query_toasts_and_exit_clears_the_state() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Screen;
    ui.screen = "one err two".into();
    ui.screen_h = 10;
    ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
        target: "ra:1.0".into(),
        pane_id: "%1".into(),
        session: "ra".into(),
        window: "1".into(),
        command: "bash".into(),
        dead: false,
    }];
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    let k = |c: KeyCode| key(c, KeyModifiers::NONE);
    handle_key(&mut ui, &board, k(KeyCode::F(2))).unwrap();
    // `n` before any `/`: no crash, an honest toast.
    handle_key(&mut ui, &board, k(KeyCode::Char('n'))).unwrap();
    assert!(ui.copy.is_some());
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("no search yet")),
        "toast says what happened"
    );
    // Search a needle that does not match: a toast, no stale indicator.
    handle_key(&mut ui, &board, k(KeyCode::Char('/'))).unwrap();
    handle_key(&mut ui, &board, k(KeyCode::Char('z'))).unwrap();
    handle_key(&mut ui, &board, k(KeyCode::Enter)).unwrap();
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("no match")),
        "no match is said, not silent"
    );
    assert!(ui.copy_hit.is_none());
    // yank exits via exit_copy: nothing of the search survives.
    ui.copy_last = Some("err".into());
    ui.copy_hit = Some((0, 1));
    handle_key(&mut ui, &board, k(KeyCode::Char('y'))).unwrap();
    assert!(ui.copy.is_none(), "y yanks and exits");
    assert!(ui.copy_last.is_none() && ui.copy_hit.is_none());
}

#[test]
fn copy_mode_yank_copies_and_exits() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Screen;
    ui.screen = "alpha\nbeta".into();
    ui.screen_h = 10;
    ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
        target: "ra:1.0".into(),
        pane_id: "%1".into(),
        session: "ra".into(),
        window: "1".into(),
        command: "bash".into(),
        dead: false,
    }];
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    handle_key(&mut ui, &board, key(KeyCode::F(2), KeyModifiers::NONE)).unwrap();
    assert!(ui.copy.is_some(), "F2 must enter copy mode");
    handle_key(&mut ui, &board, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
    assert!(ui.copy.is_none(), "y yanks and exits copy mode");
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("copied")),
        "toast says what happened"
    );
}

/// Wave 30: `V` starts a whole-line selection — the yank carries WHOLE
/// lines (with the trailing newline), and `v` inside drops to char-wise
/// while `V` again leaves selection. On the real handler.
#[test]
fn capital_v_selects_whole_lines_and_yanks_them() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Screen;
    ui.screen = "first row here\nsecond row\nthird".into();
    ui.screen_h = 10;
    ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
        target: "ra:1.0".into(),
        pane_id: "%1".into(),
        session: "ra".into(),
        window: "1".into(),
        command: "bash".into(),
        dead: false,
    }];
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    handle_key(&mut ui, &board, key(KeyCode::F(2), KeyModifiers::NONE)).unwrap();
    handle_key(&mut ui, &board, key(KeyCode::Char('g'), KeyModifiers::NONE)).unwrap();
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('V'), KeyModifiers::SHIFT),
    )
    .unwrap();
    let cp = ui.copy.as_ref().expect("still in copy mode");
    assert!(cp.linewise, "V enters linewise");
    assert_eq!(cp.anchor, Some(Pos { row: 0, col: 0 }));
    handle_key(&mut ui, &board, key(KeyCode::Char('j'), KeyModifiers::NONE)).unwrap();
    // y: the whole first two lines, trailing newline kept.
    handle_key(&mut ui, &board, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
    assert!(ui.copy.is_none(), "y exits");
    let toast = ui
        .toasts
        .iter()
        .find(|t| t.text.contains("copied"))
        .expect("yank toast");
    // "first row here\nsecond row\n" = 14 + 1 + 10 + 1 = 26 chars.
    assert!(
        toast.text.contains("26"),
        "whole lines yanked, got: {}",
        toast.text
    );
    // Fresh session: v inside a linewise selection drops to char-wise.
    handle_key(&mut ui, &board, key(KeyCode::F(2), KeyModifiers::NONE)).unwrap();
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('V'), KeyModifiers::SHIFT),
    )
    .unwrap();
    handle_key(&mut ui, &board, key(KeyCode::Char('v'), KeyModifiers::NONE)).unwrap();
    let cp = ui.copy.as_ref().expect("still in copy mode");
    assert!(!cp.linewise, "v drops to char-wise");
    assert!(cp.anchor.is_some(), "anchor kept");
}

#[test]
fn enter_does_not_resurrect_a_closed_picker() {
    // The live bug: Enter set modal=None, then the arm's tail re-created
    // the picker. Enter here would touch the wire (set_model) — so pin the
    // shape instead: the picker must not be re-created when the handler
    // reported a close. Esc covers the same code path (closed flag).
    let mut ui = crate::ui::key_close_tests::bare_ui();
    let modal = Modal::ModelPicker(crate::model_picker::ModelPickerState {
        path: String::new(),
        query: crate::text_editor::TextEditor::new("", false),
        typing: false,
        win: 0,
        agent: "local".into(),
        kind: AgentKind::Opencode,
        models: vec!["a/b".into()],
        current: None,
        cursor: 0,
        job: None,
    });
    ui.modal = Some(modal);
    let m = ui.modal.clone().unwrap();
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    modal_key(&mut ui, &board, m, &esc()).unwrap();
    assert!(ui.modal.is_none(), "picker came back after Esc");
}

#[test]
fn ctrl_k_opens_the_palette_on_the_workflows_view() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Workflows;
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('k'), KeyModifiers::CONTROL),
    )
    .unwrap();
    match &ui.modal {
        Some(Modal::Palette {
            items,
            query,
            cursor,
        }) => {
            assert_eq!(items, &palette::workflow_cmds());
            assert!(query.is_empty());
            assert_eq!(*cursor, 0);
        }
        other => panic!("ctrl+k must open the palette, got {other:?}"),
    }
}

#[test]
fn ctrl_k_still_means_kill_pane_on_the_screen_view() {
    // The palette is management-views-only: on the agent's terminal
    // ctrl+k must keep its live meaning (kill the pane), not open a menu.
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Screen;
    ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
        target: "ra:1.0".into(),
        pane_id: "%1".into(),
        session: "ra".into(),
        window: "1".into(),
        command: "bash".into(),
        dead: false,
    }];
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('k'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert!(
        matches!(ui.modal, Some(Modal::Confirm { .. })),
        "screen ctrl+k must keep killing the pane, got {:?}",
        ui.modal
    );
}

#[test]
fn palette_typing_filters_and_enter_runs_the_action() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Workflows;
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('k'), KeyModifiers::CONTROL),
    )
    .unwrap();
    // Typing narrows the list ("arm" → arm workflow); it is NOT dispatched.
    for ch in ['a', 'r', 'm'] {
        handle_key(&mut ui, &board, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
        assert!(matches!(ui.modal, Some(Modal::Palette { .. })));
    }
    // ⏎ on the filtered item runs the underlying `a` shortcut → ArmForm.
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(
        matches!(ui.modal, Some(Modal::ArmForm(_))),
        "palette ⏎ on 'arm' must dispatch the a-shortcut → ArmForm, got {:?}",
        ui.modal
    );
}

#[test]
fn palette_esc_closes_for_real() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Workflows;
    let board = drover_core::board::shared();
    let board = board.blocking_read().clone();
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('k'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert!(ui.modal.is_some());
    handle_key(&mut ui, &board, esc()).unwrap();
    assert!(ui.modal.is_none(), "Esc must close the palette for real");
}

pub(crate) fn wf(fired: Option<String>) -> drover_core::Workflow {
    drover_core::Workflow {
        id: "w1".into(),
        name: "w".into(),
        sources: vec![],
        join: drover_core::Join::All,
        dst_agent: "local".into(),
        prompt: "p".into(),
        verify: None,
        max_iterations: 1,
        require_gate: false,
        state: "ended:done".into(),
        iterations: 1,
        fired_task: fired,
        note: None,
        created_at: 0,
        state_changed_at: 0,
        wake_at: None,
        fired_task_status: None,
    }
}

#[test]
fn t_on_unfired_workflow_toasts_and_opens_nothing() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Workflows;
    let board = drover_core::board::shared();
    {
        let mut b = board.blocking_write();
        b.workflows = vec![wf(None)];
    }
    let b = board.blocking_read().clone();
    handle_key(&mut ui, &b, key(KeyCode::Char('t'), KeyModifiers::NONE)).unwrap();
    assert!(ui.modal.is_none(), "nothing fired → no modal");
    assert!(ui.toasts.iter().any(|t| t.text.contains("no fired task")));
}

/// Wave 919 (live find): `x` on an ENDED row ran a full confirm for an
/// action that cannot happen — asking a question whose answer is
/// predetermined (two doomed confirms answered yes in one session).
/// y refuses dead ends directly ("not parked at a gate"); x now
/// matches: the verdict words at press time, no confirm. An ACTIVE
/// row keeps the question — a real outcome exists there.
#[test]
fn x_speaks_an_ended_verdict_without_asking_and_an_active_row_still_confirms() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Workflows;
    let board = drover_core::board::shared();
    {
        let mut b = board.blocking_write();
        let mut active = wf(None);
        active.id = "w-live".into();
        active.name = "w-live".into();
        active.state = "armed".into();
        let mut ended = wf(None);
        ended.id = "w-done".into();
        ended.name = "w-done".into();
        ended.state = "ended:failed".into();
        b.workflows = vec![active, ended];
    }
    let b = board.blocking_read().clone();
    // The cursor starts on the ACTIVE row: the confirm still asks.
    handle_key(&mut ui, &b, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
    match ui.modal {
        Some(Modal::Confirm { ref question, .. }) => assert!(
            question.contains("cancel workflow 'w-live'?"),
            "an active row has a real outcome — the question stays: {question}"
        ),
        other => panic!("x on an active row confirms, got {other:?}"),
    }
    handle_key(&mut ui, &b, esc()).unwrap();
    assert!(ui.modal.is_none(), "esc declines");
    // ↓ to the ENDED row: the verdict speaks, no question.
    handle_key(&mut ui, &b, key(KeyCode::Down, KeyModifiers::NONE)).unwrap();
    handle_key(&mut ui, &b, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
    assert!(ui.modal.is_none(), "an ended row is not worth a question");
    assert!(
        ui.toasts.iter().any(|t| t
            .text
            .contains("w-done already ended:failed — the verdict stands")),
        "the verdict words at press time: {:?}",
        ui.toasts
    );
}

/// The contract's own `x` twin (wave 919): an ended row in the detail
/// speaks the verdict without a confirm — and the reading surface
/// stays (the 800 rule: a reading surface never closes itself).
#[test]
fn the_details_x_speaks_an_ended_verdict_without_asking() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Workflows;
    ui.detail = Some(Detail::Workflow("w-done".into()));
    {
        // The detail's x reads the UI's OWN board (the press-time
        // truth), not the handler's snapshot.
        let mut b = ui.board.blocking_write();
        let mut ended = wf(None);
        ended.id = "w-done".into();
        ended.name = "w-done".into();
        ended.state = "ended:failed".into();
        b.workflows = vec![ended];
    }
    let b = ui.board.blocking_read().clone();
    handle_key(&mut ui, &b, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
    assert!(ui.modal.is_none(), "no doomed confirm from the contract");
    assert!(ui.detail.is_some(), "the reading surface stays");
    assert!(
        ui.toasts.iter().any(|t| t
            .text
            .contains("w-done already ended:failed — the verdict stands")),
        "the verdict words: {:?}",
        ui.toasts
    );
}

/// Wave 860 (the 800 rule reaches the detail's own `x`): the confirm
/// rides ON TOP of the reading surface — `x` from an open detail never
/// closes it, and BOTH answers return to the contract (`y`'s cancelled
/// state re-renders from the board; a declined cancel keeps the
/// operator's place). Was: `ui.detail = None` before the confirm — a
/// declined `x` threw the reader onto the bare board (the exact class
/// wave 800 fixed for the journal: a reading surface never closes
/// itself).
#[test]
fn the_x_confirm_rides_on_top_of_the_detail_and_both_answers_return_to_it() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Workflows;
    ui.detail = Some(Detail::Workflow("w1".into()));
    let b = Board::default();

    // x opens the confirm WITHOUT dropping the reading surface.
    handle_key(&mut ui, &b, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
    assert!(ui.detail.is_some(), "the detail survives the x press");
    match ui.modal {
        Some(Modal::Confirm { ref question, .. }) => {
            assert!(
                question.contains("cancel workflow 'w1'?"),
                "the question names the workflow: {question}"
            );
        }
        other => panic!("x from the detail opens the cancel confirm, got {other:?}"),
    }

    // A DECLINED cancel keeps the detail (was: the bare board).
    handle_key(&mut ui, &b, key(KeyCode::Char('n'), KeyModifiers::NONE)).unwrap();
    assert!(ui.modal.is_none(), "n closes the confirm");
    assert!(
        ui.detail.is_some(),
        "n returns to the contract, not the board"
    );

    // The yes runs and returns to the detail too — the store has no
    // such row here, so the action speaks its honest no-op words while
    // the surface stays.
    handle_key(&mut ui, &b, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
    handle_key(&mut ui, &b, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
    assert!(ui.modal.is_none(), "y closes the confirm");
    assert!(ui.detail.is_some(), "y returns to the contract");
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("w1") || t.text.contains("cancelled")),
        "the yes speaks in words (the 840 rule): {:?}",
        ui.toasts
    );

    // Esc finally leaves the detail (the plain contract, unchanged).
    handle_key(&mut ui, &b, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
    assert!(ui.detail.is_none(), "esc backs out of the detail");
}

/// Wave 646 (live find): `t` on the FULL-SCREEN contract opened the task
/// transcript with the detail overlay still up — and the detail painted
/// the whole body OVER the modal. The transcript was invisible while its
/// key handler ate every key: t/R/Esc all dead until a blind Esc closed
/// the hidden modal (the historic "invisible modal eats keys" class, by
/// paint order). The render now layers views → detail → modal → toasts;
/// this pin renders BOTH and requires the modal's title in the frame.
#[test]
fn the_transcript_modal_paints_over_the_detail_overlay() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Workflows;
    let board = drover_core::board::shared();
    {
        let mut b = board.blocking_write();
        b.workflows = vec![wf(Some("t-1".into()))];
    }
    ui.detail = Some(Detail::Workflow("w1".into()));
    ui.modal = Some(Modal::TaskTranscript {
        wf_name: "w".into(),
        agent: "local".into(),
        task: Some(drover_core::remote_agents_shared::AutonomousTask {
            id: "t-1".into(),
            initiator: None,
            prompt: "p".into(),
            status: drover_core::remote_agents_shared::TaskStatus::Done,
            result: Some("T646_OK".into()),
            error: None,
            created_at: 1,
            started_at: None,
            finished_at: None,
            exit_code: Some(0),
        }),
        scroll: 0,
        hx: 0,
        at_tail: false,
        verify: vec![],
        wf_id: None,
        verify_ts: 0,
        receipt: None,
        job: None,
        restore: None,
        filter: None,
        applied: String::new(),
        history: Vec::new(),
        hcur: 0,
    });
    let frame = form_frame(&mut ui);
    assert!(
        frame.contains(" task transcript — w "),
        "the modal renders OVER the detail (646: it painted under and ate the keys):\n{frame}"
    );
}

/// §5: toasts are the LAST layer of render — over the detail overlay
/// AND over a modal; feedback is never invisible (wave 134). The pin
/// makes both overlaps REAL, not coincidental: the detail Clear-wipes
/// the whole body (any toast painted before it is gone entirely), and
/// at 60×16 the journal popup (centered 92×70% of the 14-row body =
/// rows 3–11) shares rows 9–11 with a wrapping toast — if the popup
/// painted after the toast, its Clear would eat the marker's rows.
#[test]
fn toasts_paint_over_the_detail_and_the_modal() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Workflows;
    let board = drover_core::board::shared();
    {
        let mut b = board.blocking_write();
        b.workflows = vec![wf(None)];
    }
    // Leg 1 — the detail overlay covers the whole body; the toast wins.
    ui.detail = Some(Detail::Workflow("w1".into()));
    toast(
        &mut ui,
        "TOAST_OVER_DETAIL the feedback rides last".into(),
        false,
    );
    let frame = form_frame_at(&mut ui, 60, 16);
    assert!(
        frame.contains("TOAST_OVER_DETAIL"),
        "the toast survives the whole-body detail overlay (§5, wave 134):\n{frame}"
    );
    assert!(
        frame.contains("y approve"),
        "the detail itself still painted: {frame}"
    );
    // Leg 2 — the journal popup at 60×16 shares rows with a wrapping
    // toast by construction; the marker rides ON the popup's rows.
    ui.detail = None;
    ui.modal = Some(Modal::Journal {
        entries: vec![drover_core::board::JournalLine {
            t: 1,
            agent: None,
            line: "connected".into(),
        }],
        query: crate::text_editor::TextEditor::default(),
        cursor: 0,
        can_stop: false,
        can_read: false,
        hx: 0,
    });
    toast(
        &mut ui,
        format!("TOAST_LAST_LAYER {}", "feedback stays visible ".repeat(12)),
        false,
    );
    let frame = form_frame_at(&mut ui, 60, 16);
    assert!(
        frame.contains("event journal"),
        "the popup itself painted (the overlap is real, not vacuous):\n{frame}"
    );
    assert!(
        frame.contains("TOAST_LAST_LAYER"),
        "the toast rides ON the popup's rows — its Clear must not eat it:\n{frame}"
    );
}

/// The toast stack CLEARS its rect (wave 954, live find at 60×16): two
/// refusals alive together (x refused an ended row, y refused too — both
/// toasts live for 5 s) stack the box to two rows, and the box's top
/// line lands ON a live board row. Without the clear the toast's words
/// painted glyph-by-glyph over the row and the row's tail survived
/// beside them — the frame read `▸ not parked at a gate/1  → cancelled`,
/// one line lying twice. With the clear the covered row is gone and the
/// feedback stands alone.
#[test]
fn the_toast_stack_clears_its_rect_over_a_live_board_row() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Workflows;
    let board = ui.board.clone();
    {
        let mut b = board.blocking_write();
        // 11 parked rows: the group header + 11 rows exactly fill the
        // visible list — the LAST row sits on the toast box's top line.
        b.workflows = (0..10)
            .map(|i| {
                let mut w = wf(None);
                w.id = format!("w954fill{i}");
                w.name = format!("w954fill{i}");
                w.state = "needs_human".into();
                w
            })
            .collect();
        let mut last = wf(None);
        last.id = "w954bleed".into();
        last.name = "w954bleed".into();
        last.state = "needs_human".into();
        b.workflows.push(last);
    }
    toast(&mut ui, "REFUSAL-A the first refusal words".into(), true);
    toast(&mut ui, "REFUSAL-B the second refusal".into(), true);
    let frame = form_frame_at(&mut ui, 60, 16);
    assert!(
        frame.contains("REFUSAL-A") && frame.contains("REFUSAL-B"),
        "both toasts paint (§5: feedback is never invisible):\n{frame}"
    );
    assert!(
        frame.contains("w954fill0"),
        "the rows above the box still paint:\n{frame}"
    );
    // The discriminator: the NEWEST toast paints on the box's top line —
    // the covered row's own line. Without the clear the row's tail
    // survives beside the toast's words; with it the line carries the
    // words alone.
    let line = frame
        .lines()
        .find(|l| l.contains("REFUSAL-B"))
        .expect("the newest toast painted");
    assert!(
            !line.contains("you") && !line.contains("0/1"),
            "the toast box must clear the row it covers — no surviving row tail on the toast's line:\n{frame}"
        );
}

/// The Screen view's LAST body row is the operator's own line — the
/// compose text, the direct keys, the copy `/` prompt. The toast box
/// RESERVES it (wave 955, live at 60×16: a needs-you toast painted over
/// `input ▏ …ast▍` and the operator typed blind for the toast's whole
/// 5 s) — the box lands one row higher, and the words and the typing
/// each keep a row of their own.
#[test]
fn the_toast_reserves_the_compose_row_on_the_screen_view() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Screen;
    ui.input = crate::text_editor::TextEditor::from("w955compose");
    toast(&mut ui, "TOAST_RESERVES the needs-you banner".into(), true);
    let frame = form_frame_at(&mut ui, 60, 16);
    assert!(
        frame.contains("TOAST_RESERVES"),
        "the feedback still paints (§5):\n{frame}"
    );
    let input_line = frame
        .lines()
        .find(|l| l.contains("input ▏ "))
        .unwrap_or_else(|| {
            panic!(
                "the compose prefix survives the toast window (the box reserved the row):\n{frame}"
            )
        });
    assert!(
        !input_line.contains("TOAST_RESERVES"),
        "the words and the typing live on different rows:\n{frame}"
    );
}

/// The walk-out contract the live session proved by accident: Esc with
/// the transcript over the contract closes the MODAL and keeps the
/// detail (back to the contract), a second Esc closes the detail. On
/// the real `handle_key`.
#[test]
fn esc_over_detail_transcript_walks_modal_then_detail() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Workflows;
    let board = drover_core::board::shared();
    {
        let mut b = board.blocking_write();
        b.workflows = vec![wf(Some("t-1".into()))];
    }
    ui.detail = Some(Detail::Workflow("w1".into()));
    ui.modal = Some(Modal::TaskTranscript {
        wf_name: "w".into(),
        agent: "local".into(),
        task: None,
        scroll: 0,
        hx: 0,
        at_tail: false,
        verify: vec![],
        wf_id: None,
        verify_ts: 0,
        receipt: None,
        job: None,
        restore: None,
        filter: None,
        applied: String::new(),
        history: Vec::new(),
        hcur: 0,
    });
    let b = board.blocking_read().clone();
    handle_key(&mut ui, &b, esc()).unwrap();
    assert!(ui.modal.is_none(), "Esc closes the modal");
    assert!(
        ui.detail.is_some(),
        "the detail survives (back to the contract)"
    );
    handle_key(&mut ui, &b, esc()).unwrap();
    assert!(ui.detail.is_none(), "the second Esc closes the detail");
}

/// Wave 862: the contract READS WHOLE (the transcript family's last
/// missing surface) — j/k/↑↓/PgUp/PgDn/g/G move the reading window,
/// ←/→ slice long lines, and the OVERLAY'S OWN verbs keep their
/// meaning while scrolled: `y` approves from the tail as from the head,
/// esc leaves (and resets the window — a next contract opens at its
/// head). detail_h is the renderer's own window (the screen_h pattern):
/// a page is what you SEE, not a constant.
#[test]
fn the_contract_reads_whole_and_the_verbs_keep_meaning_while_scrolled() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    // A PERSONAL board (the 799 lesson): detail_key bounds the scroll
    // against ui.board's own lines.
    ui.board = std::sync::Arc::new(tokio::sync::RwLock::new(Board::default()));
    let wf = drover_core::workflow::Workflow {
        id: "w-tall".into(),
        name: "tall".into(),
        sources: Vec::new(),
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        // 60 prompt lines: the contract cannot fit the body — the tail
        // must be REACHABLE, not clipped.
        prompt: (0..60)
            .map(|i| format!("prompt line {i}"))
            .collect::<Vec<_>>()
            .join("\n"),
        verify: None,
        max_iterations: 1,
        require_gate: false,
        state: "ended:done".into(),
        iterations: 1,
        fired_task: None,
        note: None,
        created_at: 0,
        state_changed_at: 0,
        wake_at: None,
        fired_task_status: None,
    };
    {
        let mut b = ui.board.blocking_write();
        b.workflows = vec![wf.clone()];
    }
    let board = ui.board.blocking_read().clone();
    ui.view = View::Workflows;
    ui.detail = Some(Detail::Workflow("w-tall".into()));
    ui.detail_h = 10; // the renderer's window (the screen_h pattern)
    let total = crate::detail::wf_detail(&wf, &board).lines.len();
    assert!(total > 20, "the fixture is tall: {total}");
    let max = total - 10;
    // PgDn pages by the SEEN window.
    handle_key(&mut ui, &board, key(KeyCode::PageDown, KeyModifiers::NONE)).unwrap();
    assert_eq!(ui.detail_scroll, 10, "a page is what you see");
    // G reaches the end (clamped to the last full page).
    handle_key(&mut ui, &board, key(KeyCode::Char('G'), KeyModifiers::NONE)).unwrap();
    assert_eq!(ui.detail_scroll, max, "G lands on the last full page");
    // The verbs keep their meaning while scrolled: y answers (the row
    // is ended:done — the honest refusal, not silence), esc leaves.
    handle_key(&mut ui, &board, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("not parked at a gate")),
        "y works from the tail: {:?}",
        ui.toasts
    );
    assert!(ui.detail.is_some(), "y does not close the contract");
    handle_key(&mut ui, &board, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
    assert!(ui.detail.is_none(), "esc leaves the contract");
    assert_eq!(ui.detail_scroll, 0, "the window resets on exit");
    // A NEXT contract opens at its head — the walk-out reset, through
    // the REAL open path (⏎ on the board row after esc; a stale window
    // from a previous read must not leak into the fresh contract).
    ui.detail_scroll = max;
    ui.detail_hx = 5;
    handle_key(&mut ui, &board, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(ui.detail.is_some(), "⏎ opens the contract");
    assert_eq!(ui.detail_scroll, 0, "a contract opens at its head");
    assert_eq!(ui.detail_hx, 0, "a contract opens at its left edge");
    handle_key(&mut ui, &board, key(KeyCode::Char('j'), KeyModifiers::NONE)).unwrap();
    handle_key(&mut ui, &board, key(KeyCode::Char('k'), KeyModifiers::NONE)).unwrap();
    assert_eq!(ui.detail_scroll, 0, "j/k walk from the head");
    // ←/→ slice long lines (the hscroll family).
    handle_key(&mut ui, &board, key(KeyCode::Right, KeyModifiers::NONE)).unwrap();
    assert_eq!(ui.detail_hx, 1);
    handle_key(&mut ui, &board, key(KeyCode::Left, KeyModifiers::NONE)).unwrap();
    assert_eq!(ui.detail_hx, 0);
}

/// The render side (TestBackend): at the head the tail is BELOW the
/// fold and the title names the place; at G the tail renders; a
/// fitting contract keeps the quiet title (the 773 rule — a hint only
/// where it acts).
#[test]
fn the_tall_contract_scrolls_to_its_tail_and_the_title_names_the_place() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    ui.board = std::sync::Arc::new(tokio::sync::RwLock::new(Board::default()));
    let tall = drover_core::workflow::Workflow {
        id: "w-tall".into(),
        name: "tall".into(),
        sources: Vec::new(),
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        prompt: (0..60)
            .map(|i| format!("prompt line {i}"))
            .collect::<Vec<_>>()
            .join("\n"),
        verify: None,
        max_iterations: 1,
        require_gate: false,
        state: "ended:done".into(),
        iterations: 1,
        fired_task: None,
        note: None,
        created_at: 0,
        state_changed_at: 0,
        wake_at: None,
        fired_task_status: None,
    };
    let short = drover_core::workflow::Workflow {
        id: "w-short".into(),
        name: "short".into(),
        sources: Vec::new(),
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        prompt: "bump and commit".into(),
        verify: None,
        max_iterations: 1,
        require_gate: false,
        state: "ended:done".into(),
        iterations: 1,
        fired_task: None,
        note: None,
        created_at: 0,
        state_changed_at: 0,
        wake_at: None,
        fired_task_status: None,
    };
    {
        let mut b = ui.board.blocking_write();
        b.workflows = vec![tall, short];
    }
    let board = ui.board.blocking_read().clone();
    ui.view = View::Workflows;
    ui.detail = Some(Detail::Workflow("w-tall".into()));
    let frame_of = |ui: &mut Ui| -> String {
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 44)).unwrap();
        term.draw(|f| render(f, &board, ui)).unwrap();
        let buf = term.backend().buffer();
        (0..44)
            .flat_map(|y| (0..150).map(move |x| buf[(x, y)].symbol()))
            .collect()
    };
    let frame = frame_of(&mut ui);
    assert!(
        frame.contains("↑↓ scroll 1/"),
        "the title names the place at the head: {frame}"
    );
    assert!(
        !frame.contains("prompt line 59"),
        "the tail is below the fold at scroll 0"
    );
    // G through the REAL key path → the tail renders, the place says
    // the end.
    handle_key(&mut ui, &board, key(KeyCode::Char('G'), KeyModifiers::NONE)).unwrap();
    let frame = frame_of(&mut ui);
    assert!(
        frame.contains("prompt line 59"),
        "the tail is reachable: {frame}"
    );
    assert!(frame.contains("/"), "the place rides the scrolled title");
    // The fitting contract keeps the quiet verb line (no fake place).
    ui.detail = Some(Detail::Workflow("w-short".into()));
    ui.detail_scroll = 0;
    ui.detail_hx = 0;
    let frame = frame_of(&mut ui);
    assert!(
        !frame.contains("↑↓ scroll"),
        "a hint that does not act is a lie (773): {frame}"
    );
    assert!(
        frame.contains("y approve"),
        "the quiet title still carries the verbs: {frame}"
    );
}

/// Wave 648 (the 647 tier lesson reaches the bottom footers): at the
/// stand's real ~92×42 the FULL key lists clipped their tails — the
/// exit contracts (`ctrl+q quit`, `esc screen`) were invisible. Every
/// tier must FIT its budget with the exit riding last, and the widest
/// budget earns the full list.
#[test]
fn f4_opens_the_settings_modal_on_the_real_handler() {
    // P3 #11: F4 must open (and Esc re-close) the settings modal from any
    // view — the "settings != nothing" guarantee. F1 stays help.
    let mut ui = crate::ui::key_close_tests::bare_ui();
    let board = drover_core::board::shared();
    let b = board.blocking_read().clone();
    handle_key(&mut ui, &b, key(KeyCode::F(4), KeyModifiers::NONE)).unwrap();
    match &ui.modal {
        Some(Modal::Settings) => {
            // The modal carries no snapshot: the VALUES live in ui.cfg
            // (the renderer reads them there every frame).
            assert_eq!(ui.cfg.scrollback, drover_core::config::DEFAULT_SCROLLBACK);
            assert_eq!(ui.cfg.poll_ms, drover_core::config::DEFAULT_POLL_MS);
            assert_eq!(ui.cfg.notify, "osc9");
        }
        other => panic!("F4 must open Settings, got {other:?}"),
    }
    // Esc closes for real (guard: no invisible modal eating keys). The
    // Esc goes through handle_key — the real routing, not modal_key.
    let _m = ui.modal.clone().unwrap();
    handle_key(&mut ui, &b, esc()).unwrap();
    assert!(ui.modal.is_none(), "Esc closes the settings modal");
    // F1 still shows help, not settings — the two readonly modals do not
    // overlap.
    handle_key(&mut ui, &b, key(KeyCode::F(1), KeyModifiers::NONE)).unwrap();
    assert!(matches!(ui.modal, Some(Modal::Info { .. })));
}

#[test]
fn the_open_settings_modal_reads_the_running_config_not_a_snapshot() {
    // The 1021 live find: the modal carried an OPEN-TIME clone of ui.cfg —
    // a config.toml reload while it was open left it selling osc9/1000 ms
    // against its own words ("shows what you are actually running"; the
    // reload line already said "notify bell, poll 750 ms" in the very file
    // the modal names). The renderer reads ui.cfg — the one source the
    // live reload updates — so an OPEN modal follows the reload.
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.cfg = drover_core::config::UiConfig {
        scrollback: 1500,
        poll_ms: 500,
        ..drover_core::config::UiConfig::default()
    };
    let board = drover_core::board::shared();
    let b = board.blocking_read().clone();
    handle_key(&mut ui, &b, key(KeyCode::F(4), KeyModifiers::NONE)).unwrap();
    assert!(matches!(ui.modal, Some(Modal::Settings)));
    // The custom values render (the old "carries the resolved config" pin,
    // on the new one-source path).
    let s = draw_modal(&mut ui, 150, 44);
    assert!(
        s.contains("1500 lines"),
        "the resolved scrollback renders: {s}"
    );
    assert!(s.contains("500 ms"), "the resolved poll renders: {s}");

    // The REAL reload path: apply_ui_config is what the tick loop calls
    // when config.toml changes on disk — under the OPEN modal.
    let fresh = drover_core::config::UiConfig {
        notify: "bell".into(),
        poll_ms: 750,
        path: Some("/tmp/opencode/e2e-cfg/config.toml".into()),
        ..drover_core::config::UiConfig::default()
    };
    ui.apply_ui_config(&fresh);
    let s = draw_modal(&mut ui, 150, 44);
    assert!(s.contains("bell"), "the reload reached the OPEN modal: {s}");
    assert!(
        s.contains("750 ms"),
        "the reload reached the OPEN modal: {s}"
    );
    assert!(
        s.contains("config.toml"),
        "the file row follows the reload too: {s}"
    );
    assert!(
        !s.contains("500 ms"),
        "no stale snapshot tail survives: {s}"
    );

    // The broken-file word reaches the OPEN modal (the 1116 class at
    // the config mouth): defaults ride and the row SAYS the file died.
    let fresh = drover_core::config::UiConfig {
        notify: "osc9".into(),
        poll_ms: 1000,
        path: Some("/tmp/opencode/e2e-cfg/config.toml".into()),
        broken: Some("TOML parse error at line 1, column 5".into()),
        ..drover_core::config::UiConfig::default()
    };
    ui.apply_ui_config(&fresh);
    let s = draw_modal(&mut ui, 150, 44);
    assert!(
        s.contains("BROKEN: TOML parse error"),
        "the breakage speaks in the settings: {s}"
    );
    assert!(
        s.contains("defaults ride"),
        "the row names the consequence: {s}"
    );
}

/// Draws ONLY the open modal (the pin's subject) — the modal_window_fact
/// style: the renderer reads ui.cfg, the frame must follow it.
fn draw_modal(ui: &mut Ui, w: u16, h: u16) -> String {
    let backend = ratatui::backend::TestBackend::new(w, h);
    let mut term = ratatui::Terminal::new(backend).unwrap();
    let mut modal = ui.modal.take().expect("the pin drives an open modal");
    term.draw(|f| {
        crate::ui::render_modal::render_modal(
            f,
            ratatui::layout::Rect::new(0, 0, w, h),
            ui,
            &mut modal,
        )
    })
    .unwrap();
    ui.modal = Some(modal);
    let buf = term.backend().buffer();
    (0..h)
        .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn enter_on_a_show_more_row_reveals_every_pane() {
    // P2 #8: the "… N more" row is a door, not a leaf — Enter on it must
    // drop the whole pane list into the tree (via the more_key), or a host
    // with 30 panes is unusable.
    use drover_core::models::Detected;
    use drover_core::remote_agents_shared::PaneInfo;
    use drover_core::AgentKind;
    let mut b = drover_core::Board {
        agents: vec![drover_core::AgentInfo {
            id: "a1".into(),
            name: "kkk".into(),
            mode: drover_core::remote_agents_shared::AgentMode::Bypass,
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "h".into(),
            tags: Vec::new(),
            platform: Default::default(),
            version: "0.1.52".into(),
            autonomous: true,
            accepts_commands: true,
            connected_at: 0,
            connections: None,
            session_id: None,
            update_available: None,
        }],
        ..Default::default()
    };
    b.detected.insert(
        "a1".into(),
        vec![Detected {
            kind: AgentKind::Opencode,
            home: "/home/kkk".into(),
            config_root: String::new(),
            data_root: String::new(),
        }],
    );
    let panes: Vec<PaneInfo> = (0..12)
        .map(|i| PaneInfo {
            target: format!("ra:op{i}.0"),
            pane_id: format!("%{i}"),
            session: "ra".into(),
            window: format!("op{i}"),
            command: "opencode".into(),
            dead: false,
        })
        .collect();
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Hosts;
    ui.agent_idx = 0;
    ui.panes = panes;
    ui.expanded.insert("host:a1".into());
    ui.expanded.insert("cli:a1:opencode".into());
    let idx = hosts_tree(&b, &ui)
        .iter()
        .position(|r| r.kind == TreeKind::More)
        .expect("over-cap shows a More row");
    ui.tree_idx = idx;
    crate::hosts::host_keys(&mut ui, &b, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(
        ui.expanded.contains("more:a1:opencode"),
        "Enter on the More row must reveal all: {:?}",
        ui.expanded
    );
}

/// Wave 1101's live ghost, pinned on the pure layer (the handoff's
/// prescription): `x` on an active row OPENS the Confirm — and the
/// full-frame render DRAWS its box. The state that holds the keyboard and
/// the paint are one fact on this layer; the live ghost was invisible for
/// 14+ minutes while functional, so the hunt moved BETWEEN the key and the
/// draw. If this ever reddens, the root is here (state or paint), not in
/// the loop.
#[test]
fn x_on_an_active_row_opens_a_confirm_whose_box_paints_in_the_frame() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let now = drover_core::now_ms();
    let wf = drover_core::workflow::Workflow {
        id: "w1102".into(),
        name: "w1102g".into(),
        sources: Vec::new(),
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        prompt: "p".into(),
        verify: None,
        max_iterations: 1,
        require_gate: true,
        state: "needs_human".into(),
        iterations: 0,
        fired_task: None,
        note: None,
        created_at: now,
        state_changed_at: now,
        wake_at: None,
        fired_task_status: None,
    };
    {
        let mut b = ui.board.blocking_write();
        b.workflows = vec![wf];
    }
    ui.view = View::Workflows;
    let board = ui.board.blocking_read().clone();
    ui.record_wf_sel(&board, 0);
    handle_key(&mut ui, &board, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
    assert!(
        matches!(ui.modal, Some(Modal::Confirm { .. })),
        "x on an active row opens the confirm"
    );
    // The FULL frame (views → detail → modal → toasts), not the modal
    // alone: the ghost lived in the layering, so the pin watches the same
    // composite the screen shows.
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 44)).unwrap();
    term.draw(|f| render(f, &board, &mut ui)).unwrap();
    let buf = term.backend().buffer();
    let frame: String = (0..44)
        .map(|y| (0..150).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        frame.contains("cancel workflow 'w1102g'?"),
        "the confirm's question paints IN the frame buffer"
    );
    assert!(
        frame.contains("┌ confirm"),
        "the confirm's box border paints IN the frame buffer"
    );
    // The answer hand the modal's own hint promises must be in frame too —
    // the box the operator cannot see must still say how to answer it.
    assert!(
        frame.contains("y yes · any other key no"),
        "the confirm's keys hint paints"
    );
    // Wave 1103 ties the flush eye to this path: the question is the
    // NEEDLE the loop extracts from the modal and looks for in the
    // backend's written bytes — here the needle and the frame agree, so
    // a live divergence (bytes without the question under a paint claim)
    // is the diff's lie, not the state's.
    let Some(Modal::Confirm { question, .. }) = &ui.modal else {
        panic!("the confirm is still up after the draw");
    };
    assert!(
        frame.contains(question.as_str()),
        "the flush eye's needle reads back from the frame"
    );
    // And this exact open is a transition — the anti-diff-blind guard
    // must have re-armed the baseline before the frame that painted it.
    assert!(
        paint_watch::repaint_on_modal_transition(false, ui.modal.is_some()),
        "x opening the confirm is an opening transition"
    );
}

/// The flush eye pinned against the REAL byte layout (wave 1103): the
/// live open frame said `carried=false` on 4883 bytes while the capture
/// showed the question — the diff skips cells equal to the baseline
/// (a default-styled space equals a blank), so the question's spaces
/// never reach the bytes and the words arrive separated by cursor moves.
/// This renders the REAL confirm through the real backend+watch and
/// pins the whole chain: raw bytes do NOT carry the question, the
/// squashed match DOES — the instrument's `carried` is true exactly
/// when the words went out the door.
#[test]
fn the_flush_eye_reads_the_confirm_through_the_real_backend_bytes() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    let now = drover_core::now_ms();
    let wf = drover_core::workflow::Workflow {
        id: "w1103".into(),
        name: "w1104".into(),
        sources: Vec::new(),
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        prompt: "p".into(),
        verify: None,
        max_iterations: 1,
        require_gate: true,
        state: "needs_human".into(),
        iterations: 0,
        fired_task: None,
        note: None,
        created_at: now,
        state_changed_at: now,
        wake_at: None,
        fired_task_status: None,
    };
    {
        let mut b = ui.board.blocking_write();
        b.workflows = vec![wf];
    }
    ui.view = View::Workflows;
    let board = ui.board.blocking_read().clone();
    ui.record_wf_sel(&board, 0);
    handle_key(&mut ui, &board, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
    let watch = paint_watch::FrameWatch::new();
    let backend = ratatui::backend::CrosstermBackend::new(paint_watch::WatchWriter::new(
        std::io::sink(),
        watch.clone(),
    ));
    // The frame geometry is PINNED (Viewport::Fixed): Terminal::new() would ask
    // the backend for the terminal size, and CrosstermBackend's size walks the
    // environment (/dev/tty -> ioctl -> tput); on a tty-less runner it falls
    // through to a STALE errno — a runner-image roll on 2026-12-16 turned CI
    // red with `WouldBlock` while the suite stayed green locally. The bytes
    // under test are the diff engine's, not the window's; 150x44 is the house
    // grid (the same frame every other render test pins via TestBackend).
    let mut term = ratatui::Terminal::with_options(
        backend,
        ratatui::TerminalOptions {
            viewport: ratatui::Viewport::Fixed(ratatui::layout::Rect::new(0, 0, 150, 44)),
        },
    )
    .unwrap();
    term.draw(|f| render(f, &board, &mut ui)).unwrap();
    let (bytes, text) = watch.drain();
    let Some(Modal::Confirm { question, .. }) = &ui.modal else {
        panic!("the confirm is up after the draw");
    };
    let plain = paint_watch::strip_ansi(&text);
    assert!(bytes > 1000, "a full-frame paint wrote {bytes} bytes");
    assert!(
        !plain.contains(question.as_str()),
        "precondition: the RAW stripped stream lost the question's spaces"
    );
    assert!(
        paint_watch::carries(&plain, question),
        "the squashed match carries the question the terminal really received"
    );
}

/// The trace's short word (wave 1104): the per-frame/swallow traces must
/// name the modal without printing its payload — the help body flooded
/// the log 6.9MB a minute during the 1103 hunt and trim_log evicted the
/// hunt's own evidence. The exhaustive match itself (no wildcard arm) is
/// the structural guard: a future variant must name itself to compile.
#[test]
fn the_modal_trace_names_are_short_and_explicit() {
    let named = |m: &Modal| modal_name(m);
    // The hunt's protagonists, by their exact words.
    let confirm = Modal::Confirm {
        question: "cancel workflow 'w1104'?".into(),
        then_do: Box::new(Action::CancelWorkflow {
            id: "id".into(),
            name: "w1104".into(),
        }),
        restore: None,
    };
    assert_eq!(named(&confirm), "confirm");
    let info = Modal::Info {
        title: " help ".into(),
        body: "the whole help body would flood here".into(),
        scroll: 0,
        filter: None,
        applied: String::new(),
    };
    assert_eq!(named(&info), "info");
    // Every name is a lowercase word — greppable, no Debug noise.
    for name in [named(&confirm), named(&info), modal_name(&Modal::Settings)] {
        assert!(!name.is_empty());
        assert!(
            name.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
            "the name {name} is a short word, not Debug"
        );
        assert!(name.len() < 24, "the name {name} stays short");
    }
    // And none of the names carries the payload it replaced.
    assert!(!named(&info).contains("help body"));
}

/// The approve verdict's ERROR leg, live through the REAL board key
/// handler: a store that cannot write (a corrupt file — sqlite's own
/// words) must speak `approve failed: …` and the console must STAY. The
/// old board path `?`-ed the store error into the run loop, which ends
/// the process — one transient sqlite hiccup (the 5 s busy timeout
/// exhausted, a disk error) was a farewell, not a verdict.
#[test]
fn a_broken_store_speaks_its_approve_error_and_the_console_stays() {
    let mut ui = bare_ui();
    let broken = std::env::temp_dir().join("drover-approve-broken.db");
    std::fs::write(&broken, b"not a sqlite database at all").unwrap();
    ui.store = std::sync::Arc::new(Store::load(broken));
    let wf = Workflow {
        id: "w1125".into(),
        name: "w1125".into(),
        sources: vec![],
        join: drover_core::Join::All,
        dst_agent: "local".into(),
        prompt: "p".into(),
        verify: None,
        max_iterations: 1,
        require_gate: true,
        state: "needs_human:no sources — the join is vacuously met: approve to dispatch".into(),
        iterations: 0,
        fired_task: None,
        note: None,
        created_at: 0,
        state_changed_at: 0,
        wake_at: None,
        fired_task_status: None,
    };
    {
        let mut b = ui.board.blocking_write();
        b.workflows = vec![wf];
    }
    let board = ui.board.blocking_read().clone();
    ui.view = View::Workflows;
    ui.record_wf_sel(&board, 0);
    let res = handle_key(&mut ui, &board, key(KeyCode::Char('y'), KeyModifiers::NONE));
    assert!(
        res.is_ok(),
        "a store error is a verdict now, not a quit: {res:?}"
    );
    let t = ui.toasts.last().expect("the verdict spoke").text.clone();
    assert!(
        t.starts_with("approve failed: "),
        "the error names itself: {t}"
    );
    assert!(
        !t.contains("not parked"),
        "an error never claims the refusal: {t}"
    );
    assert!(
        !t.contains("approved"),
        "an error never claims the release: {t}"
    );
}

/// The detail card's `y` ERROR leg: the old `_` arm turned "the write
/// failed" into "not parked at a gate" — a lie about a row that may well
/// be parked. The same broken store now speaks its own words through the
/// shared verdict, and the contract stays open (a reading surface never
/// closes itself).
#[test]
fn the_details_y_names_a_store_error_instead_of_the_refusal_lie() {
    let mut ui = bare_ui();
    let broken = std::env::temp_dir().join("drover-approve-broken.db");
    std::fs::write(&broken, b"not a sqlite database at all").unwrap();
    ui.store = std::sync::Arc::new(Store::load(broken));
    {
        let mut b = ui.board.blocking_write();
        b.workflows = Vec::new(); // the name falls through to the store, then the id8
    }
    let board = ui.board.blocking_read().clone();
    ui.view = View::Workflows;
    ui.detail = Some(Detail::Workflow("1125aa00".into()));
    handle_key(&mut ui, &board, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
    let t = ui.toasts.last().expect("the verdict spoke").text.clone();
    assert!(
        t.starts_with("approve failed: "),
        "the error names itself: {t}"
    );
    assert!(
        !t.contains("not parked"),
        "an error never claims the refusal (the old lie): {t}"
    );
    assert!(ui.detail.is_some(), "the contract stays open");
}

// ── the surface verbs over the reading modals (wave 1311) ──────────────
//
// The 759 family made total: F1 help, F3 journal, F4 settings and ctrl+k
// palette are global verbs — over the console's READ-ONLY overlays they
// open (the same verb toggles its own closed, the 891 rule). The old
// per-modal catch-alls ate the verb instead — three surfaces, three ways
// to lose one press: F3 over help closed the help and the journal never
// came (the live 1311 find), settings closed on any key, the journal's
// editor swallowed F1/F4 in silence. Authored modals (forms, confirm,
// palette) keep the swallow — a verb never destroys typed text.

fn journal_board() -> drover_core::board::Board {
    let board = drover_core::board::shared();
    let snap = board.blocking_read().clone();
    snap
}

#[test]
fn f3_over_help_opens_the_journal_not_a_silence() {
    let mut ui = bare_ui();
    let board = journal_board();
    handle_key(&mut ui, &board, key(KeyCode::F(1), KeyModifiers::NONE)).unwrap();
    assert!(matches!(ui.modal, Some(Modal::Info { .. })), "help is open");
    // The live 1311 find: this press used to close the help and open
    // NOTHING — the operator asked for the journal and got a blank.
    handle_key(&mut ui, &board, key(KeyCode::F(3), KeyModifiers::NONE)).unwrap();
    assert!(
        matches!(ui.modal, Some(Modal::Journal { .. })),
        "F3 over help opens the journal"
    );
}

#[test]
fn f1_over_journal_opens_the_help() {
    let mut ui = bare_ui();
    let board = journal_board();
    handle_key(&mut ui, &board, key(KeyCode::F(3), KeyModifiers::NONE)).unwrap();
    assert!(
        matches!(ui.modal, Some(Modal::Journal { .. })),
        "journal open"
    );
    // Old form: the editor arm ate the F-chord — the journal stayed and
    // the help never came.
    handle_key(&mut ui, &board, key(KeyCode::F(1), KeyModifiers::NONE)).unwrap();
    assert!(
        matches!(ui.modal, Some(Modal::Info { .. })),
        "F1 over the journal opens the help"
    );
}

#[test]
fn f4_over_help_opens_settings_and_f3_over_settings_the_journal() {
    let mut ui = bare_ui();
    let board = journal_board();
    handle_key(&mut ui, &board, key(KeyCode::F(1), KeyModifiers::NONE)).unwrap();
    // Old form: settings_key's any-key close ate the verb — modal None.
    handle_key(&mut ui, &board, key(KeyCode::F(4), KeyModifiers::NONE)).unwrap();
    assert!(
        matches!(ui.modal, Some(Modal::Settings)),
        "F4 over help opens settings"
    );
    handle_key(&mut ui, &board, key(KeyCode::F(3), KeyModifiers::NONE)).unwrap();
    assert!(
        matches!(ui.modal, Some(Modal::Journal { .. })),
        "F3 over settings opens the journal"
    );
}

#[test]
fn the_surface_verbs_still_toggle_their_own_surface() {
    let mut ui = bare_ui();
    let board = journal_board();
    // F1 over help closes (the 891 rule rides the intercept now).
    handle_key(&mut ui, &board, key(KeyCode::F(1), KeyModifiers::NONE)).unwrap();
    handle_key(&mut ui, &board, key(KeyCode::F(1), KeyModifiers::NONE)).unwrap();
    assert!(ui.modal.is_none(), "F1 again closes the help");
    // F3 over the journal closes — the 890 guard, now through the
    // intercept; the editor must not eat it back.
    handle_key(&mut ui, &board, key(KeyCode::F(3), KeyModifiers::NONE)).unwrap();
    handle_key(&mut ui, &board, key(KeyCode::F(3), KeyModifiers::NONE)).unwrap();
    assert!(ui.modal.is_none(), "F3 again closes the journal");
    // F4 over settings closes.
    handle_key(&mut ui, &board, key(KeyCode::F(4), KeyModifiers::NONE)).unwrap();
    handle_key(&mut ui, &board, key(KeyCode::F(4), KeyModifiers::NONE)).unwrap();
    assert!(ui.modal.is_none(), "F4 again closes the settings");
}

#[test]
fn ctrl_k_over_the_journal_opens_the_palette() {
    let mut ui = bare_ui();
    ui.view = View::Workflows;
    let board = journal_board();
    handle_key(&mut ui, &board, key(KeyCode::F(3), KeyModifiers::NONE)).unwrap();
    assert!(matches!(ui.modal, Some(Modal::Journal { .. })));
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('k'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert!(
        matches!(ui.modal, Some(Modal::Palette { .. })),
        "ctrl+k over the journal opens the palette (the 759 family)"
    );
}

#[test]
fn f3_over_the_contract_detail_opens_the_journal() {
    let mut ui = bare_ui();
    ui.view = View::Workflows;
    ui.detail = Some(Detail::Workflow("1311aa00".into()));
    let board = journal_board();
    // Old form: detail_key had no F arm — the verb died against the
    // contract and the journal never came.
    handle_key(&mut ui, &board, key(KeyCode::F(3), KeyModifiers::NONE)).unwrap();
    assert!(
        matches!(ui.modal, Some(Modal::Journal { .. })),
        "F3 over the contract opens the journal"
    );
    assert!(
        ui.detail.is_some(),
        "the contract stays beneath the journal"
    );
    // Esc closes the journal back to the contract.
    handle_key(&mut ui, &board, esc()).unwrap();
    assert!(
        ui.modal.is_none() && ui.detail.is_some(),
        "esc returns to the contract"
    );
}

#[test]
fn a_form_keeps_its_typed_text_under_the_surface_verbs() {
    let mut ui = bare_ui();
    let board = journal_board();
    let mut form = ArmFormData {
        join_any: false,
        field: 0,
        name: TextEditor::new("", true),
        dst: TextEditor::new("", true),
        prompt: TextEditor::new("", true),
        verify: TextEditor::new("", true),
        verify_on: TextEditor::new("", true),
        max_iter: TextEditor::new("", true),
        wake_in: TextEditor::new("", true),
        gate: false,
        src: TextEditor::new("", true),
    };
    form.prompt = TextEditor::from("two days of typed work");
    ui.modal = Some(Modal::ArmForm(form));
    // F3 must NOT abandon the form — authored text is never destroyed
    // by a reading verb.
    handle_key(&mut ui, &board, key(KeyCode::F(3), KeyModifiers::NONE)).unwrap();
    match &ui.modal {
        Some(Modal::ArmForm(f)) => {
            assert_eq!(
                f.prompt.as_str(),
                "two days of typed work",
                "the typed prompt survives"
            );
        }
        other => panic!("the form keeps the keyboard, got {other:?}"),
    }
    // F1 over the form keeps it too.
    handle_key(&mut ui, &board, key(KeyCode::F(1), KeyModifiers::NONE)).unwrap();
    assert!(
        matches!(ui.modal, Some(Modal::ArmForm(_))),
        "F1 keeps the form"
    );
}

#[test]
fn a_confirm_answers_no_under_the_surface_verbs_the_steal_stays_off() {
    let mut ui = bare_ui();
    let board = journal_board();
    let held = Modal::Journal {
        entries: Vec::new(),
        query: crate::text_editor::TextEditor::default(),
        cursor: 0,
        can_stop: false,
        can_read: false,
        hx: 0,
    };
    ui.modal = Some(Modal::Confirm {
        question: "cancel w1311?".into(),
        then_do: Box::new(Action::CancelWorkflow {
            id: "x".into(),
            name: "w1311".into(),
        }),
        restore: Some(Box::new(held)),
    });
    // The confirm is NOT in the reading family: its own law — any key
    // but y answers no — predates the surface verbs, and the intercept
    // must not steal the press (the wave-800 restore survives; a verb
    // never silently dismisses a pending decision AND drops its restore).
    handle_key(&mut ui, &board, key(KeyCode::F(3), KeyModifiers::NONE)).unwrap();
    assert!(
        matches!(ui.modal, Some(Modal::Journal { .. })),
        "the confirm answered no by its own law and the held journal rode back"
    );
}
