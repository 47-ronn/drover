//! Wave-7 find: the host card said "scanning… / indexing…" forever for a
//! send-only peer (nothing ever scans it), so the hosts view looked broken
//! whenever the cursor sat on drover itself. And a failed scan was
//! indistinguishable from one still in flight.

use super::*;

pub(crate) fn agent(id: &str, name: &str, accepts: bool) -> drover_core::AgentInfo {
    drover_core::AgentInfo {
        id: id.into(),
        name: name.into(),
        mode: drover_core::remote_agents_shared::AgentMode::Bypass,
        os: "linux".into(),
        arch: "x86_64".into(),
        hostname: "h".into(),
        tags: Vec::new(),
        platform: Default::default(),
        version: "0.3.1".into(),
        autonomous: false,
        accepts_commands: accepts,
        connected_at: 0,
        connections: None,
        session_id: None,
        update_available: None,
    }
}

fn text(lines: &[Line<'static>]) -> String {
    lines
        .iter()
        .map(|l| {
            l.spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn send_only_host_says_so_instead_of_scanning_forever() {
    let b = Board::default();
    let a = agent("d1", "drover", false);
    let t = text(&crate::detail::agent_detail_lines(&a, &b));
    assert!(t.contains("send-only"), "must explain itself: {t}");
    assert!(
        !t.contains("scanning…") && !t.contains("indexing…"),
        "must not pretend a scan is coming: {t}"
    );
}

/// The card names the console's own row (wave 1457 — `Board.me`'s first
/// reader on the card): "this row is this console" sits above the
/// capability words, and a foreign record never claims it.
#[test]
fn the_self_card_says_this_row_is_this_console_and_a_foreign_card_does_not() {
    let a = agent("d1", "drover", false);
    let b = Board {
        me: "d1".into(),
        ..Default::default()
    };
    let t = text(&crate::detail::agent_detail_lines(&a, &b));
    assert!(
        t.contains("this row is this console"),
        "the self card says so: {t}"
    );
    let b = Board {
        me: "someone-else".into(),
        ..Default::default()
    };
    let t = text(&crate::detail::agent_detail_lines(&a, &b));
    assert!(
        !t.contains("this row is this console"),
        "a foreign card must not claim the console: {t}"
    );
}

#[test]
fn an_unscanned_host_still_says_scanning() {
    let b = Board::default();
    let a = agent("h1", "kkk", true);
    let t = text(&crate::detail::agent_detail_lines(&a, &b));
    assert!(t.contains("scanning…"), "a real host does scan: {t}");
}

/// The card explains the tree's `identity ×N` word (#85): the fact (red)
/// and the fix — the room answers one id with N connections, twins blind
/// each other, each console needs its own identity. Without the card's
/// sentence the marker is a glyph nobody can act on.
#[test]
fn a_shared_identity_card_says_the_fact_and_the_fix() {
    let b = Board::default();
    let mut a = agent("d1", "drover", false);
    a.connections = Some(2);
    let t = text(&crate::detail::agent_detail_lines(&a, &b));
    assert!(
        t.contains("identity shared by 2"),
        "the fact carries the count: {t}"
    );
    assert!(t.contains("--id/--name"), "the remedy names the flags: {t}");
}

/// A solo record (None / one connection) fabricates no alarm: the marker
/// rides the relay's own count, never a guess.
#[test]
fn a_solo_identity_card_stays_clean() {
    let b = Board::default();
    let mut one = agent("d1", "drover", false);
    one.connections = Some(1);
    let t = text(&crate::detail::agent_detail_lines(&one, &b));
    assert!(!t.contains("identity"), "one connection is not a twin: {t}");
    let none = agent("d1", "drover", false);
    let t = text(&crate::detail::agent_detail_lines(&none, &b));
    assert!(!t.contains("identity"), "no count is no marker: {t}");
}

#[test]
fn a_failed_scan_is_an_error_not_an_endless_loader() {
    let mut b = Board::default();
    b.scan_err.insert("h1".into(), "no reply within 60s".into());
    let a = agent("h1", "kkk", true);
    let t = text(&crate::detail::agent_detail_lines(&a, &b));
    assert!(t.contains("scan failed"), "the error is shown: {t}");
    assert!(t.contains("no reply within 60s"), "and names it: {t}");
    assert!(t.contains("d re-scans"), "and says what to do: {t}");
}

/// Wave 785: on a PANE row the card names the pane — what the cursor
/// sits on and what ⏎ opens (the CLI row's focus line, pane edition;
/// the reseat contract's "the card names what the cursor is on").
#[test]
fn the_card_names_the_pane_row_the_cursor_sits_on() {
    let b = Board {
        agents: vec![agent("a1", "kkk", true)],
        ..Default::default()
    };
    let mut ui = super::key_close_tests::bare_ui();
    *ui.board.blocking_write() = b.clone();
    ui.view = View::Hosts;
    ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
        target: "ra:bash.0".into(),
        pane_id: "%1".into(),
        session: "ra".into(),
        window: "bash".into(),
        command: "bash".into(),
        dead: false,
    }];
    ui.expanded.insert("host:a1".into());
    ui.expanded.insert("cli:a1:shell".into());
    let rows = crate::ui::hosts_tree(&b, &ui);
    ui.tree_idx = rows
        .iter()
        .position(|r| r.kind == crate::ui::TreeKind::Pane)
        .expect("the pane row is in the tree");
    let (w, h) = (110u16, 20u16);
    let backend = ratatui::backend::TestBackend::new(w, h);
    let mut term = ratatui::Terminal::new(backend).unwrap();
    term.draw(|f| {
        crate::hosts::render_hosts(f, &b, &mut ui, ratatui::layout::Rect::new(0, 0, w, h))
    })
    .unwrap();
    let buf = term.backend().buffer();
    let s: String = (0..h)
        .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<String>();
    assert!(
        s.contains("focus ra:bash.0"),
        "the card names the aimed pane: {s}"
    );
    assert!(
        s.contains("⏎ opens this pane"),
        "the card says what the door opens: {s}"
    );
}

/// Wave 1108 (live find): the tree's aim marker was the state ●'s twin —
/// born with the tree (a8f7d80), before P1.2 put state glyphs on pane rows
/// and before the 703 one-glyph-one-meaning law — so `✓ w08c:bash ●` read
/// as two contradicting state words (idle AND working?) and no surface
/// taught the mark (HELP/README define ● as working only). The marker is
/// now ◉ in the strip's aim color; this pin holds BOTH halves: the aimed
/// row carries ◉ (and its own state glyph), a working pane that is NOT
/// aimed carries ● and never ◉ — the words cannot collide again.
#[test]
fn the_tree_aim_marker_is_not_a_state_glyph() {
    let b = Board {
        agents: vec![agent("a1", "kkk", true)],
        ..Default::default()
    };
    let mut ui = super::key_close_tests::bare_ui();
    *ui.board.blocking_write() = b.clone();
    ui.view = View::Hosts;
    ui.panes = vec![
        drover_core::remote_agents_shared::PaneInfo {
            target: "ra:bash.0".into(),
            pane_id: "%1".into(),
            session: "ra".into(),
            window: "bash".into(),
            command: "bash".into(),
            dead: false,
        },
        drover_core::remote_agents_shared::PaneInfo {
            target: "ra:w08a.0".into(),
            pane_id: "%2".into(),
            session: "ra".into(),
            window: "w08a".into(),
            command: "bash".into(),
            dead: false,
        },
    ];
    // Both panes WORK (a spinner in the tail): the state ● belongs to both.
    ui.note_pane_text("a1", "ra:bash.0", "bash", "⠋ building", false);
    ui.note_pane_text("a1", "ra:w08a.0", "bash", "⠊ testing", false);
    ui.expanded.insert("host:a1".into());
    ui.expanded.insert("cli:a1:shell".into());
    // The screen watches the FIRST pane.
    ui.pane_idx = 0;
    let rows = crate::ui::hosts_tree(&b, &ui);
    let _ = rows;
    let (w, h) = (110u16, 20u16);
    let backend = ratatui::backend::TestBackend::new(w, h);
    let mut term = ratatui::Terminal::new(backend).unwrap();
    term.draw(|f| {
        crate::hosts::render_hosts(f, &b, &mut ui, ratatui::layout::Rect::new(0, 0, w, h))
    })
    .unwrap();
    let buf = term.backend().buffer();
    let frame: Vec<String> = (0..h)
        .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect();
    let row_of = |needle: &str| {
        frame
            .iter()
            .find(|l| l.contains(needle))
            .unwrap_or_else(|| panic!("the row {needle} renders: {frame:?}"))
            .clone()
    };
    // The AIMED pane: state ● and the aim ◉ — two words, two glyphs.
    let aimed = row_of("bash:bash");
    assert!(aimed.contains('●'), "the working state is spoken: {aimed}");
    assert!(
        aimed.contains('◉'),
        "the aim marker rides its own glyph: {aimed}"
    );
    // A working pane that is NOT aimed: ● only — the aim word is not there.
    let other = row_of("w08a:bash");
    assert!(other.contains('●'), "the state is spoken: {other}");
    assert!(
        !other.contains('◉'),
        "the aim marker marks ONE pane: {other}"
    );
    // And the frame carries exactly one aim word.
    let marks = frame.iter().filter(|l| l.contains('◉')).count();
    assert_eq!(marks, 1, "one screen, one aim mark: {frame:?}");
}

// --- the reading family, card edition (wave 867) ---------------------

use crossterm::event::{KeyCode, KeyModifiers};
use drover_core::models::{AgentKind, Detected};

fn press(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

/// A busy host: a fistful of CLIs and a dozen dialogs — the card is
/// 18 logical rows, taller than a low terminal's pane. The exact
/// fixture math: 5 info + CLIs header + 2 CLIs + dialogs header +
/// 8 shown dialogs + the more-line.
pub(crate) fn busy_board() -> Board {
    let mut b = Board::default();
    b.agents.push(agent("a1", "kkk", true));
    b.detected.insert(
        "a1".into(),
        vec![
            Detected {
                kind: AgentKind::Opencode,
                home: "/home/kkk".into(),
                config_root: String::new(),
                data_root: String::new(),
            },
            Detected {
                kind: AgentKind::Claude,
                home: "/home/kkk".into(),
                config_root: String::new(),
                data_root: String::new(),
            },
        ],
    );
    let list: Vec<drover_core::remote_agents_shared::SessionMeta> = (0..12)
        .map(|i| drover_core::remote_agents_shared::SessionMeta {
            // The provider cell rides the row's FIRST 9 chars — unique
            // per dialog, so a row is recognisable even CROPPED at a
            // narrow card (the 24-col share at 60 wide).
            provider: format!("oc{i}"),
            id: format!("ses_{i}"),
            title: format!("dialog number {i}"),
            updated: 1_000,
            cwd: None,
            resumable: true,
        })
        .collect();
    b.sessions.insert(
        "a1".into(),
        drover_core::board::HostSessions {
            list,
            active: Vec::new(),
        },
    );
    b.updated_at = 2_000;
    b
}

pub(crate) fn draw(ui: &mut Ui, b: &Board, w: u16, h: u16) -> String {
    let backend = ratatui::backend::TestBackend::new(w, h);
    let mut term = ratatui::Terminal::new(backend).unwrap();
    term.draw(|f| crate::hosts::render_hosts(f, b, ui, ratatui::layout::Rect::new(0, 0, w, h)))
        .unwrap();
    let buf = term.backend().buffer();
    (0..h)
        .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

/// THE pin: on a low terminal the card's tail — the dialogs, the very
/// thing the card exists to show — sat below the fold with NO window
/// and NO scroll: a wrapping paragraph ballooned display rows and the
/// tail was unreachable. G is the card's own tail verb (the render
/// clamps `usize::MAX` to the honest tail); the place rides the title
/// only where it acts.
#[test]
fn the_card_tail_is_in_frame_at_g_on_a_low_terminal() {
    let mut ui = super::key_close_tests::bare_ui();
    let b = busy_board();
    ui.view = View::Hosts;
    // At the head the tail is NOT in frame (110×16 → inner 14 < 18).
    let s = draw(&mut ui, &b, 110, 16);
    assert!(
        !s.contains("… +4 more"),
        "the tail starts below the fold: {s}"
    );
    handle_key(&mut ui, &b, press(KeyCode::Char('G'))).unwrap();
    let s = draw(&mut ui, &b, 110, 16);
    assert!(
        s.contains("… +4 more — ⏎ to pick one"),
        "G brings the dialogs tail IN FRAME: {s}"
    );
    assert!(
        s.contains("scroll 5/18"),
        "the overflow names its place: {s}"
    );
    assert!(
            !s.contains("↑↓ scroll"),
            "the card has no ↑↓ of its own — the tree's cursor owns them (the 948 word, the 866 sibling): {s}"
        );
    assert!(
        !s.contains("Bypass"),
        "the head rows scrolled out at the tail: {s}"
    );
    // `g` walks back to the head — the fresh card.
    handle_key(&mut ui, &b, press(KeyCode::Char('g'))).unwrap();
    let s = draw(&mut ui, &b, 110, 16);
    assert!(s.contains("Bypass"), "g is back at the head: {s}");
}

/// A fitting card keeps the quiet title: a scroll counter on a card
/// that fits is a lie about needing to scroll (the 773 rule).
#[test]
fn a_fitting_card_keeps_the_title_quiet() {
    let mut ui = super::key_close_tests::bare_ui();
    let mut b = Board::default();
    b.agents.push(agent("a1", "kkk", true));
    b.updated_at = 2_000;
    ui.view = View::Hosts;
    let s = draw(&mut ui, &b, 110, 16);
    assert!(s.contains("host card —"), "the card is there: {s}");
    assert!(
        !s.contains("↑↓ scroll"),
        "no scroll place on a fitting card: {s}"
    );
    assert!(!s.contains('+'), "no crop fact on a fitting card: {s}");
}

/// The horizontal cut names the FACT `x24+` (the 866 screen word —
/// the card has no ←/→ of its own, the tree's fold owns them): the
/// word says "this row is cropped, more to the right", not "press
/// something".
#[test]
fn a_cropped_row_names_the_fact_in_the_title() {
    let mut ui = super::key_close_tests::bare_ui();
    let mut b = Board::default();
    b.agents.push(agent("a1", "kkk", true));
    b.updated_at = 2_000;
    ui.view = View::Hosts;
    // 60 wide: the tree takes 34, the card's inner is 24 — the caps
    // row (36 chars) crops.
    let s = draw(&mut ui, &b, 60, 16);
    assert!(
        s.contains("x24+"),
        "the crop is named by the card's inner width: {s}"
    );
    assert!(
        !s.contains("↑↓ scroll"),
        "a fitting height keeps the vertical quiet: {s}"
    );
}

/// BACKLOG #64 (the wave-1171 live find): the old scroll-first order let
/// the frame eat the cut fact on the very width where the crop exists —
/// the place rode the title to the corner (` host card — scroll 1/17┐`)
/// and `x24+` died behind it, unnamed. The rank now puts the FACT first
/// (the 944 law: no key reaches the crop, the title is its only mouth)
/// and drops what doesn't fit WHOLE — the place yields in one piece
/// instead of lying in fragments.
#[test]
fn the_cut_fact_survives_the_narrow_frame_the_place_dies_whole() {
    let mut ui = super::key_close_tests::bare_ui();
    let b = busy_board();
    ui.view = View::Hosts;
    // 60×16: the tree takes 34, the card 26 — the title budget is 24 and
    // BOTH overflows race for it (18 rows, the caps row is 36 chars).
    let s = draw(&mut ui, &b, 60, 16);
    assert!(
        s.contains("x24+"),
        "the 944 fact survives the frame it names: {s}"
    );
    assert!(
        !s.contains("scroll"),
        "the place yields WHOLE — no fraction, no orphan word: {s}"
    );
    assert!(
        !s.contains("⏎ d") && !s.contains("/ se"),
        "no verb fragment reads as the verb it is not: {s}"
    );
}

/// The rank and the whole-fit discipline as a truth table (pure layer):
/// fact, place, verbs at EVERY width; a word rides only when it fits
/// entirely; the exact old bytes of a fitting place stay fitting.
#[test]
fn the_card_title_rank_is_fact_place_verbs_and_nothing_rides_half() {
    let cut = || Some("x24+".to_string());
    // Generous budget: everything rides, in the rank order.
    assert_eq!(
        crate::hosts::card_title(false, true, cut(), 0, 18, 200),
        " host card — x24+ · scroll 1/18 · ⏎ dialogs · / search · S fleet · m model · K key · d re-scan · D diag "
    );
    // The #64 frame (budget 24): the fact rides; the place and the verbs
    // stay silent WHOLE — the title ends clean before the corner.
    assert_eq!(
        crate::hosts::card_title(false, true, cut(), 0, 18, 24),
        " host card — x24+ "
    );
    // The place alone at budget 24 rides EXACTLY — the old live bytes of
    // the scroll-only frame are not a regression.
    assert_eq!(
        crate::hosts::card_title(false, true, None, 0, 18, 24),
        " host card — scroll 1/18 "
    );
    // One column less and the place drops WHOLE — never a lying fraction.
    assert_eq!(
        crate::hosts::card_title(false, true, None, 0, 18, 23),
        " host card — ⏎ dialogs "
    );
    // A fitting card keeps the quiet verb line (the 773 rule, unchanged).
    assert_eq!(
        crate::hosts::card_title(false, false, None, 0, 18, 200),
        " host card — ⏎ dialogs · / search · S fleet · m model · K key · d re-scan · D diag "
    );
    // A send-only verdict is the verb line's sibling: it trails too, and
    // yields to the fact whole — no `send-only: it r` fragment.
    assert_eq!(
        crate::hosts::card_title(true, true, cut(), 0, 18, 24),
        " host card — x24+ "
    );
    // The budget is in DISPLAY cells and the composer counts them so: the
    // verdict (26 cells) drops at 24 but rides at 40.
    assert_eq!(
        crate::hosts::card_title(true, false, None, 0, 18, 40),
        " host card — send-only: it runs nothing "
    );
}

/// THE no-wrap pin: over a wide row the LOGICAL rows keep their own
/// display rows — a wrapping paragraph ballooned them and pushed the
/// dialogs out of a narrow pane entirely.
#[test]
fn wide_rows_crop_and_logical_rows_keep_their_own_display_rows() {
    let mut ui = super::key_close_tests::bare_ui();
    let b = busy_board();
    ui.view = View::Hosts;
    // 60×16, inner 24: every row wider than 24 crops instead of
    // wrapping — the whole 14-row window reaches the 5TH dialog row
    // (the old Wrap stopped mid-first-dialog: 13 display rows were
    // spent by the dialogs header alone).
    let s = draw(&mut ui, &b, 60, 16);
    assert!(s.contains("caps"), "the head is in frame: {s}");
    assert!(
        s.contains("oc4"),
        "the 5th dialog keeps its own display row over the wide ones: {s}"
    );
    assert!(
        !s.contains("oc5"),
        "the window is exact — the 6th stays below the fold: {s}"
    );
}

/// The 862 fresh-open contract, card edition: the window belongs to
/// the HOST — a cursor move to another host starts its card at the
/// head, not at the previous host's tail.
#[test]
fn moving_to_another_host_starts_its_card_at_the_head() {
    let mut ui = super::key_close_tests::bare_ui();
    let mut b = busy_board();
    b.agents.push(agent("a2", "loc", true));
    ui.view = View::Hosts;
    handle_key(&mut ui, &b, press(KeyCode::Char('G'))).unwrap();
    draw(&mut ui, &b, 110, 16); // the tail of a1's card is on screen
    handle_key(&mut ui, &b, press(KeyCode::Char('j'))).unwrap(); // the cursor → loc
    let s = draw(&mut ui, &b, 110, 16); // the render re-keys the window
    assert_eq!(ui.card_agent.as_deref(), Some("a2"), "the window re-keys");
    assert!(
        !s.contains("↑↓ scroll"),
        "loc's card fits — no place words from kkk's tail: {s}"
    );
    assert_eq!(
        ui.card_scroll_of("a2"),
        0,
        "the fresh card starts at the head (no slot yet)"
    );
}

/// The wheel splits by what is under the pointer: over the card it
/// scrolls the CARD's window, over the tree it steps the cursor (the
/// mouse drives the visible).
#[test]
fn the_wheel_scrolls_the_card_over_the_card_and_steps_the_tree_elsewhere() {
    let mut ui = super::key_close_tests::bare_ui();
    let mut b = busy_board();
    b.agents.push(agent("a2", "loc", true));
    ui.view = View::Hosts;
    draw(&mut ui, &b, 110, 16); // the renderer records hit.card
    let ev = |col: u16, row: u16, down: bool| crossterm::event::MouseEvent {
        kind: if down {
            crossterm::event::MouseEventKind::ScrollDown
        } else {
            crossterm::event::MouseEventKind::ScrollUp
        },
        column: col,
        row,
        modifiers: crossterm::event::KeyModifiers::NONE,
    };
    // Over the card (col 40 ≥ card.x 34): the card scrolls, the tree
    // stands still. The wheel writes the SHOWN host's own slot.
    crate::mouse::handle_mouse(&mut ui, &b, ev(40, 8, true));
    assert_eq!(
        ui.card_scroll_of(&b.agents[0].id),
        3,
        "wheel down scrolls the shown host's card"
    );
    crate::mouse::handle_mouse(&mut ui, &b, ev(40, 8, false));
    assert_eq!(
        ui.card_scroll_of(&b.agents[0].id),
        0,
        "wheel up scrolls it back"
    );
    assert_eq!(ui.tree_idx, 0, "the tree cursor did not move");
    // Over the tree (col 5): the cursor steps, the card stands still.
    crate::mouse::handle_mouse(&mut ui, &b, ev(5, 8, true));
    assert_eq!(ui.tree_idx, 1, "the tree cursor stepped");
    assert_eq!(
        ui.card_scroll_of(&b.agents[1].id),
        0,
        "the card did not scroll"
    );
}

/// The 1111 live leg's fix, on the pure layer: the card's reading place
/// belongs to ITS host. A round trip (a1 → a2 → a1) comes back to the
/// same place — the old single slot zeroed it on every host change
/// while the 867 comment promised the keeping; the fresh host visited
/// in between starts at the head and its visit never bleeds into a1's.
/// Reversal is inherent: restoring the single-slot reset reds this pin
/// on the last assertion (the place comes back as 0).
#[test]
fn a_host_card_keeps_its_place_across_a_host_round_trip() {
    let mut ui = super::key_close_tests::bare_ui();
    let mut b = busy_board();
    b.agents.push(agent("a2", "loc", true));
    ui.view = View::Hosts;
    handle_key(&mut ui, &b, press(KeyCode::Char('G'))).unwrap(); // a1's slot = MAX
    draw(&mut ui, &b, 110, 16); // the render clamps a1's slot to its tail
    let a1_place = ui.card_scroll_of(&b.agents[0].id);
    assert!(a1_place > 0, "G landed on a1's own slot: {a1_place}");
    handle_key(&mut ui, &b, press(KeyCode::Char('j'))).unwrap(); // the cursor → a2
    draw(&mut ui, &b, 110, 16);
    assert_eq!(
        ui.card_scroll_of(&b.agents[1].id),
        0,
        "the fresh host starts at the head — a1's tail did not bleed"
    );
    handle_key(&mut ui, &b, press(KeyCode::Char('k'))).unwrap(); // ← back to a1
    draw(&mut ui, &b, 110, 16);
    assert_eq!(
        ui.card_scroll_of(&b.agents[0].id),
        a1_place,
        "the reading place survived the round trip"
    );
    // g is a1's own head — and leaves a2's slot alone.
    handle_key(&mut ui, &b, press(KeyCode::Char('g'))).unwrap();
    draw(&mut ui, &b, 110, 16);
    assert_eq!(ui.card_scroll_of(&b.agents[0].id), 0, "g heads a1's card");
    assert_eq!(ui.card_scroll_of(&b.agents[1].id), 0);
}

/// The lead column's painted styles: column 1 (the tree's first cell) of
/// every inner row of the fleet block.
fn lead_styles(ui: &mut Ui, b: &Board, w: u16, h: u16) -> Vec<ratatui::style::Style> {
    let backend = ratatui::backend::TestBackend::new(w, h);
    let mut term = ratatui::Terminal::new(backend).unwrap();
    term.draw(|f| crate::hosts::render_hosts(f, b, ui, ratatui::layout::Rect::new(0, 0, w, h)))
        .unwrap();
    let buf = term.backend().buffer();
    (1..h - 1).map(|y| buf[(1, y)].style()).collect()
}

/// Wave 1395 (the 1394 live lesson): the tree's caret sat exactly where
/// every other surface paints its pointer ([2]'s accent `▸ `, the
/// journal, the palette, the navigator) and never glowed — two drivers
/// read the fold mark as the cursor and went to the card for the truth.
/// The lead now obeys the house's one-glyph law: a glowing caret IS the
/// cursor (accent + bold, unique), a dim ▸/▾ is only the fold.
/// Reversal: painting every lead accent reds the uniqueness leg; the
/// old always-subtext lead reds the glow leg.
#[test]
fn the_tree_lead_glow_is_the_cursor_and_only_the_cursor() {
    use ratatui::style::Modifier;
    let mut b = Board {
        agents: vec![agent("a1", "kkk", true), agent("a2", "far", true)],
        ..Default::default()
    };
    let cli = |id: &str| drover_core::models::Detected {
        kind: drover_core::AgentKind::Opencode,
        home: format!("/home/{id}"),
        config_root: String::new(),
        data_root: String::new(),
    };
    b.detected.insert("a1".into(), vec![cli("kkk")]);
    b.detected.insert("a2".into(), vec![cli("far")]);
    let mut ui = super::key_close_tests::bare_ui();
    *ui.board.blocking_write() = b.clone();
    ui.view = View::Hosts;
    ui.expanded.insert("host:a1".into());
    ui.agent_idx = 0;
    // Rows: [0] `▾ kkk` (expanded, under the cursor) · [1] its CLI row ·
    // [2] `▸ far` (the collapsed neighbor).
    ui.tree_idx = 0;
    let (w, h) = (110u16, 20u16);
    let leads = lead_styles(&mut ui, &b, w, h);
    // The cursor row's caret glows — the same device as [2]'s `▸ `.
    assert_eq!(
        leads[0].fg,
        Some(PAL.accent),
        "the caret of the row the cursor holds glows"
    );
    assert!(
        leads[0].add_modifier.contains(Modifier::BOLD),
        "the glow rides the row's own weight"
    );
    // The collapsed neighbor's ▸ stays furniture — a dim caret is the
    // fold, never the cursor.
    assert_eq!(
        leads[2].fg,
        Some(PAL.subtext),
        "the neighbor's fold caret stays dim"
    );
    // The glow is unique: exactly one tree row carries the accent lead.
    assert_eq!(
        leads.iter().filter(|s| s.fg == Some(PAL.accent)).count(),
        1,
        "one glowing lead — the cursor is one place"
    );
    // Step onto the collapsed host: ITS ▸ glows now, the expanded one
    // dims — the caret you sit on is the caret that glows (the 1394
    // confusion case itself, now honest from both sides).
    ui.tree_idx = 2;
    let leads = lead_styles(&mut ui, &b, w, h);
    assert_eq!(
        leads[2].fg,
        Some(PAL.accent),
        "the folded row under the cursor glows its ▸"
    );
    assert_eq!(
        leads[0].fg,
        Some(PAL.subtext),
        "the neighbor dims when the cursor leaves"
    );
}

/// Wave 1397 (the 1395 law made total): the glow pin held HOST rows only,
/// but the tree renders more row shapes — a CLI row (rails + fold caret),
/// pane rows (rails + the ◉ aim), the `… N more` synthetic row — none
/// pinned. The lead (prefix + caret) glows on EVERY row kind the cursor
/// holds, and only there: one glowing lead per frame, every other lead
/// furniture-dim.
/// Reversal: a row-kind lead left always-subtext reds its glow leg; a
/// lead glowing on a non-cursor row reds the dim legs.
#[test]
fn the_glow_law_holds_on_every_tree_row_kind() {
    use ratatui::style::Modifier;
    let mut b = Board {
        agents: vec![agent("a1", "kkk", true), agent("a2", "far", true)],
        ..Default::default()
    };
    b.detected.insert(
        "a1".into(),
        vec![drover_core::models::Detected {
            kind: drover_core::AgentKind::Opencode,
            home: "/home/kkk".into(),
            config_root: String::new(),
            data_root: String::new(),
        }],
    );
    b.detected.insert("a2".into(), Vec::new());
    let pane = |i: usize| drover_core::remote_agents_shared::PaneInfo {
        target: format!("ra:bash.{i}"),
        pane_id: format!("%{i}"),
        session: "ra".into(),
        window: "bash".into(),
        command: "bash".into(),
        dead: false,
    };
    let mut ui = super::key_close_tests::bare_ui();
    *ui.board.blocking_write() = b.clone();
    ui.view = View::Hosts;
    ui.panes = vec![pane(0), pane(1), pane(2), pane(3)];
    // bash panes bucket into the auto `shell` CLI node (no CLI owns them):
    // the panes render only while THAT node is expanded (opencode above it
    // carries no panes and stays a blank-caret leaf).
    ui.expanded.insert("host:a1".into());
    ui.expanded.insert("cli:a1:shell".into());
    ui.agent_idx = 0;
    // Rows: [0] `▾ kkk` · [1] `  ├─   opencode 0 dialogs` · [2] `  └─ ▾
    // shell 4 panes` · [3..6] pane rows · [7] `  far` (4 ≤ cap 8 — no
    // more-row here; it has its own pin).
    let rows = crate::ui::hosts_tree(&b, &ui);
    assert_eq!(
        rows.len(),
        8,
        "host + opencode + shell + 4 panes + neighbor: {rows:?}"
    );
    let (w, h) = (110u16, 24u16);
    let leads_of = |ui: &mut Ui, b: &Board| {
        let backend = ratatui::backend::TestBackend::new(w, h);
        let mut term = ratatui::Terminal::new(backend).unwrap();
        term.draw(|f| crate::hosts::render_hosts(f, b, ui, ratatui::layout::Rect::new(0, 0, w, h)))
            .unwrap();
        let buf = term.backend().buffer();
        (1..h - 1).map(|y| buf[(1, y)].style()).collect::<Vec<_>>()
    };
    // The CLI row under the cursor: its rails + fold caret glow, the host
    // above and every pane row below stay furniture-dim.
    ui.tree_idx = 2;
    let leads = leads_of(&mut ui, &b);
    assert_eq!(leads[2].fg, Some(PAL.accent), "the CLI row's lead glows");
    assert!(leads[2].add_modifier.contains(Modifier::BOLD));
    assert_eq!(leads[0].fg, Some(PAL.subtext), "the host dims");
    assert_eq!(leads[1].fg, Some(PAL.subtext), "the leaf CLI dims");
    for lead in leads.iter().take(8).skip(3) {
        assert_eq!(
            lead.fg,
            Some(PAL.subtext),
            "pane rows dim while the CLI row holds the cursor"
        );
    }
    // A pane row under the cursor: its rails glow and the ◉ aim rides the
    // same row (two devices, one row — the 1108 aim law untouched).
    ui.tree_idx = 3;
    ui.pane_idx = 0;
    let leads = leads_of(&mut ui, &b);
    assert_eq!(leads[3].fg, Some(PAL.accent), "the pane row's rails glow");
    assert_eq!(leads[2].fg, Some(PAL.subtext), "the CLI row dims");
    let backend = ratatui::backend::TestBackend::new(w, h);
    let mut term = ratatui::Terminal::new(backend).unwrap();
    term.draw(|f| {
        crate::hosts::render_hosts(f, &b, &mut ui, ratatui::layout::Rect::new(0, 0, w, h))
    })
    .unwrap();
    let s: String = (0..h)
        .map(|y| {
            (0..40u16)
                .map(|x| term.backend().buffer()[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<String>();
    assert!(s.contains('◉'), "the aim rides the aimed pane row: {s}");
}

/// The `… N more` row is a real row the cursor can hold (P2 #8): its lead
/// glows like every other kind — and its ⏎ verb survives the glow (the
/// detail stays on the row).
#[test]
fn the_more_row_glow_is_the_cursor_too() {
    let mut b = Board {
        agents: vec![agent("a1", "kkk", true)],
        ..Default::default()
    };
    b.detected.insert(
        "a1".into(),
        vec![drover_core::models::Detected {
            kind: drover_core::AgentKind::Opencode,
            home: "/home/kkk".into(),
            config_root: String::new(),
            data_root: String::new(),
        }],
    );
    let pane = |i: usize| drover_core::remote_agents_shared::PaneInfo {
        target: format!("ra:bash.{i}"),
        pane_id: format!("%{i}"),
        session: "ra".into(),
        window: "bash".into(),
        command: "bash".into(),
        dead: false,
    };
    let mut ui = super::key_close_tests::bare_ui();
    *ui.board.blocking_write() = b.clone();
    ui.view = View::Hosts;
    ui.panes = (0..9).map(pane).collect();
    ui.expanded.insert("host:a1".into());
    ui.expanded.insert("cli:a1:shell".into());
    ui.agent_idx = 0;
    let rows = crate::ui::hosts_tree(&b, &ui);
    let more = rows
        .iter()
        .position(|r| r.kind == crate::ui::TreeKind::More)
        .expect("9 panes over the cap 8: the more-row is in the tree");
    ui.tree_idx = more;
    let (w, h) = (110u16, 24u16);
    let backend = ratatui::backend::TestBackend::new(w, h);
    let mut term = ratatui::Terminal::new(backend).unwrap();
    term.draw(|f| {
        crate::hosts::render_hosts(f, &b, &mut ui, ratatui::layout::Rect::new(0, 0, w, h))
    })
    .unwrap();
    let buf = term.backend().buffer();
    // The more-row's lead cell glows; the row keeps its ⏎ verb.
    assert_eq!(
        buf[(1, 1 + more as u16)].style().fg,
        Some(PAL.accent),
        "the more-row's lead glows under the cursor"
    );
    let s: String = (0..h)
        .map(|y| (0..34u16).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<String>();
    assert!(s.contains("… 1 more"), "the more-row keeps its word: {s}");
    assert!(s.contains("⏎ show all"), "the more-row keeps its verb: {s}");
}
