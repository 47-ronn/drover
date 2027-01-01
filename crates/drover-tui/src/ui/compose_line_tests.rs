//! The compose line is a REAL editor (the herdr rule for a text field):
//! with text in the line the cursor/editing keys edit it; an empty line
//! browses/scrolls as documented. THE pin of the regime: ←/→ switch
//! panes only when there is nothing to edit — and the wave-637 End pin
//! (snap to live, never leaks) holds in BOTH regimes.

use super::direct_mode_tests::ui_with_engine;
use super::*;

/// Capture patience (the storm law, ui/freeze_tests wording): the wait
/// rides an in-process worker that answers in µs on an idle machine,
/// but a loaded machine schedules everyone late — the deadline exists
/// so a broken worker FAILS instead of hanging, and it must survive
/// that storm. 30 s still bounds the red.
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(30);

fn press(code: KeyCode) -> KeyEvent {
    let mut k = KeyEvent::new(code, KeyModifiers::NONE);
    k.kind = KeyEventKind::Press;
    k
}

fn ctrl(c: char) -> KeyEvent {
    let mut k = KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
    k.kind = KeyEventKind::Press;
    k
}

fn board_of(ui: &Ui) -> drover_core::Board {
    ui.board.blocking_read().clone()
}

/// The frame's compose row as one string (render through the REAL screen).
fn screen_frame(ui: &mut Ui) -> String {
    let board = ui.board.blocking_read().clone();
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 44)).unwrap();
    let area = ratatui::layout::Rect::new(0, 0, 150, 44);
    term.draw(|f| crate::screen::render_screen(f, &board, ui, area))
        .unwrap();
    let buf = term.backend().buffer();
    (0..44)
        .map(|y| (0..150).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The history word speaks only WHERE THE WALK ACTS (the 773 rule over the
/// 852 regime, found live in the 1174 strip pass): with a ring and an
/// EMPTY line the arrows are the fleet's — ↑ switches the agent — so the
/// hint kept advertising `↑↓ history` against the view footer's own
/// `↑↓ agent` on the same frame, and quietly dropped the honest `PgUp
/// scroll`. The word returns the moment a draft sits in the line.
#[test]
fn the_history_word_speaks_only_where_the_walk_acts() {
    let (mut ui, _cap) = ui_with_engine();
    {
        let mut b = ui.board.blocking_write();
        b.agents = vec![direct_mode_tests::agent("local")];
    }
    ui.panes = vec![pane("ra:one.0", "0"), pane("ra:two.0", "2")];
    ui.select_pane(1);
    // A pane with history, an EMPTY line: no history word, the scroll
    // verb keeps its word.
    ui.hist
        .extend(["echo one".to_string(), "echo two".to_string()]);
    let s = screen_frame(&mut ui);
    assert!(
        !s.contains("↑↓ history"),
        "the empty line's arrows are the fleet's — no walk word: {s}"
    );
    assert!(
        s.contains("PgUp scroll"),
        "the honest verb keeps its word on the empty line: {s}"
    );
    // A draft in the line: the walk acts (readline) — the word rides.
    let board = board_of(&ui);
    for ch in "dr".chars() {
        handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
    }
    let s = screen_frame(&mut ui);
    assert!(
        s.contains("↑↓ history"),
        "the walk acts on a draft — the word is honest: {s}"
    );
    // And the walk itself: ↑ recalls the newest sent line over the draft.
    handle_key(&mut ui, &board, press(KeyCode::Up)).unwrap();
    assert_eq!(
        ui.input.as_str(),
        "echo two",
        "the draft parked, the newest line recalled"
    );
    // ↓ past the newest hands the draft back (the 852 stash).
    handle_key(&mut ui, &board, press(KeyCode::Down)).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Down)).unwrap();
    assert_eq!(ui.input.as_str(), "dr", "the interrupted draft returns");
}

fn pane(target: &str, window: &str) -> drover_core::remote_agents_shared::PaneInfo {
    drover_core::remote_agents_shared::PaneInfo {
        target: target.into(),
        pane_id: format!("%{}", window),
        session: "ra".into(),
        window: window.into(),
        command: "bash".into(),
        dead: false,
    }
}

/// ctrl+k with TEXT in the line belongs to the editor (kill to end — the
/// words README/F1/help speak) and NEVER asks for the pane: the live find
/// (wave 1442) had the kill confirm open over a half-typed line, where the
/// next keypress answered "no" and one `y` would have killed the pane.
#[test]
fn ctrl_k_with_text_kills_to_the_end_and_never_asks_for_the_pane() {
    let (mut ui, _cap) = ui_with_engine();
    let board = board_of(&ui);
    for ch in "echo alpha beta delta epsilon".chars() {
        handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
    }
    // Mid-line caret (the readline ctrl+k moment): step 2 words left —
    // the caret lands before "delta".
    for _ in 0..2 {
        handle_key(&mut ui, &board, ctrl('b')).unwrap();
    }
    handle_key(&mut ui, &board, ctrl('k')).unwrap();
    assert_eq!(
        ui.input.as_str(),
        "echo alpha beta ",
        "the tail died, the head stands"
    );
    assert!(
        ui.modal.is_none(),
        "an editing ctrl+k never opens the kill-pane question"
    );
    // The EMPTY line keeps the pane verb: the advertised `ctrl+k kill`.
    handle_key(&mut ui, &board, press(KeyCode::Esc)).unwrap();
    handle_key(&mut ui, &board, ctrl('k')).unwrap();
    let Some(Modal::Confirm { question, .. }) = &ui.modal else {
        panic!("empty line: ctrl+k is the pane verb, the question opens");
    };
    assert!(
        question.contains("kill pane"),
        "the pane verb speaks its own words: {question}"
    );
    handle_key(&mut ui, &board, press(KeyCode::Esc)).unwrap();
    assert!(ui.modal.is_none(), "esc closes the question, nothing died");
}

#[test]
fn the_line_edits_midline_and_sends_the_edited_text() {
    let (mut ui, cap) = ui_with_engine();
    let board = board_of(&ui);
    for ch in "echo worlg".chars() {
        handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
    }
    assert_eq!(ui.input.as_str(), "echo worlg");
    // ctrl+w kills the botched word back; the correction lands at the
    // cursor; ⏎ sends WHAT THE LINE SAYS, not a stale tail.
    handle_key(&mut ui, &board, ctrl('w')).unwrap();
    assert_eq!(ui.input.as_str(), "echo ", "the word died, the rest stands");
    for ch in "world".chars() {
        handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
    }
    assert_eq!(ui.input.as_str(), "echo world");
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    assert_eq!(
        cap.recv_timeout(PATIENCE).unwrap(),
        ("echo world".to_string(), true, None),
        "the edited line went to the pane"
    );
    assert!(
        ui.input.as_str().is_empty(),
        "the line emptied for the next one"
    );
}

#[test]
fn arrows_edit_a_line_with_text_and_browse_an_empty_one() {
    let (mut ui, _cap) = ui_with_engine();
    {
        let mut b = ui.board.blocking_write();
        b.agents = vec![direct_mode_tests::agent("local")];
    }
    ui.panes = vec![pane("ra:one.0", "0"), pane("ra:two.0", "2")];
    ui.select_pane(1);
    let board = board_of(&ui);
    // Empty line: ← browses panes (the documented verb).
    handle_key(&mut ui, &board, press(KeyCode::Left)).unwrap();
    assert_eq!(ui.pane_idx, 0, "empty line: ← switches the pane");
    // Type: now the line is being edited — ← moves the cursor, the
    // pane stays put.
    for ch in "ab".chars() {
        handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
    }
    handle_key(&mut ui, &board, press(KeyCode::Left)).unwrap();
    assert_eq!(ui.pane_idx, 0, "a line with text: ← does not switch");
    handle_key(&mut ui, &board, press(KeyCode::Char('X'))).unwrap();
    assert_eq!(ui.input.as_str(), "aXb", "the insert landed at the cursor");
    // esc clears; the browse verb returns.
    handle_key(&mut ui, &board, press(KeyCode::Esc)).unwrap();
    assert!(ui.input.as_str().is_empty(), "esc clears the line");
    handle_key(&mut ui, &board, press(KeyCode::Right)).unwrap();
    assert_eq!(ui.pane_idx, 1, "empty again: → browses panes");
}

#[test]
fn up_down_switch_agents_only_on_an_empty_line() {
    let (mut ui, _cap) = ui_with_engine();
    {
        let mut b = ui.board.blocking_write();
        b.agents = vec![
            direct_mode_tests::agent("kkk"),
            direct_mode_tests::agent("drover"),
            direct_mode_tests::agent("local"),
        ];
    }
    let board = board_of(&ui);
    // Aimed at the middle agent: both directions have room.
    ui.select_agent(1);
    // Empty line: ↓ moves the agent (the documented verb).
    handle_key(&mut ui, &board, press(KeyCode::Down)).unwrap();
    assert_eq!(ui.agent_idx, 2, "empty line: ↓ picks the next agent");
    // Type: the line is being edited — ↑/↓ (shifted or not) belong to
    // it, not to the fleet. ONE arrow per assert: the old unguarded
    // code moved the agent on every single one of them.
    for ch in "draft852".chars() {
        handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
    }
    handle_key(&mut ui, &board, press(KeyCode::Down)).unwrap();
    assert_eq!(
        ui.agent_idx, 2,
        "a line with text: ↓ never switches the agent"
    );
    handle_key(&mut ui, &board, press(KeyCode::Up)).unwrap();
    assert_eq!(
        ui.agent_idx, 2,
        "a line with text: ↑ never switches the agent"
    );
    let mut shifted = KeyEvent::new(KeyCode::Down, KeyModifiers::SHIFT);
    shifted.kind = KeyEventKind::Press;
    handle_key(&mut ui, &board, shifted).unwrap();
    assert_eq!(
        ui.agent_idx, 2,
        "a shifted ↓ is the same no-op, not a fleet switch"
    );
    assert_eq!(
        ui.input.as_str(),
        "draft852",
        "the draft survives the vertical arrows"
    );
    // esc clears; the verbs return.
    handle_key(&mut ui, &board, press(KeyCode::Esc)).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Up)).unwrap();
    assert_eq!(ui.agent_idx, 1, "empty again: ↑ moves the agent");
}

/// The compose line walks its sent history (readline semantics): ↑
/// recalls older sent entries, ↓ returns, ↓ past the newest hands the
/// interrupted draft back — and the walk never moves the fleet (the
/// 852 contract's other half).
#[test]
fn a_line_with_text_walks_its_sent_history_and_the_draft_comes_back() {
    let (mut ui, _cap) = ui_with_engine();
    let board = board_of(&ui);
    ui.select_agent(1);
    // Two lines were actually sent (the ring rides the send's own path).
    ui.hist.push("echo FIRST");
    ui.hist.push("echo SECOND");
    for ch in "echo DRAFT".chars() {
        handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
    }
    // ↑ parks the draft and recalls the newest sent line.
    handle_key(&mut ui, &board, press(KeyCode::Up)).unwrap();
    assert_eq!(ui.input.as_str(), "echo SECOND", "↑ recalls the newest");
    assert_eq!(ui.agent_idx, 1, "the walk never switches the agent (852)");
    handle_key(&mut ui, &board, press(KeyCode::Up)).unwrap();
    assert_eq!(ui.input.as_str(), "echo FIRST", "↑ walks to the older one");
    handle_key(&mut ui, &board, press(KeyCode::Up)).unwrap();
    assert_eq!(ui.input.as_str(), "echo FIRST", "the oldest stops the walk");
    // ↓ walks back…
    handle_key(&mut ui, &board, press(KeyCode::Down)).unwrap();
    assert_eq!(ui.input.as_str(), "echo SECOND", "↓ returns to the newer");
    // …and past the newest the draft comes back, ending the walk.
    handle_key(&mut ui, &board, press(KeyCode::Down)).unwrap();
    assert_eq!(
        ui.input.as_str(),
        "echo DRAFT",
        "↓ past the newest restores the interrupted draft"
    );
    // esc clears and ends the walk; the empty line's verbs return.
    handle_key(&mut ui, &board, press(KeyCode::Esc)).unwrap();
    assert!(ui.input.as_str().is_empty(), "esc clears the line");
    handle_key(&mut ui, &board, press(KeyCode::Up)).unwrap();
    assert_eq!(ui.agent_idx, 0, "empty again: ↑ is the fleet verb");
}

/// The ring rides the real send path (⏎), and an EMPTY ring leaves the
/// draft alone — the old 852 no-op is what the operator still gets
/// before the first send.
#[test]
fn the_send_feeds_the_history_and_an_empty_ring_leaves_the_draft_alone() {
    let (mut ui, cap) = ui_with_engine();
    let board = board_of(&ui);
    // The fixture's own agent (idx 0): a send needs a valid id.
    for ch in "echo DRAFT-ONLY".chars() {
        handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
    }
    // No history yet: ↑ keeps the draft (and never switches the agent).
    handle_key(&mut ui, &board, press(KeyCode::Up)).unwrap();
    assert_eq!(
        ui.input.as_str(),
        "echo DRAFT-ONLY",
        "an empty ring: the draft survives ↑ untouched"
    );
    assert_eq!(ui.agent_idx, 0, "an empty ring: no fleet switch either");
    // ⏎ sends — the line enters the ring.
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    assert_eq!(
        cap.recv_timeout(PATIENCE).unwrap(),
        ("echo DRAFT-ONLY".to_string(), true, None),
        "the send went to the pane"
    );
    assert!(
        ui.input.as_str().is_empty(),
        "the line emptied for the next"
    );
    assert!(
        !ui.hist.is_empty(),
        "the sent line is recallable from now on"
    );
    // And it comes back: type a new draft, ↑ recalls the sent line.
    for ch in "echo two".chars() {
        handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
    }
    handle_key(&mut ui, &board, press(KeyCode::Up)).unwrap();
    assert_eq!(ui.input.as_str(), "echo DRAFT-ONLY", "↑ recalls the send");
}

/// A browse verb that cannot move switches nothing (wave 917, live
/// find): ↑ at the top of the roster and ← at the first pane used to
/// run the whole select anyway — the pane snapped to the first one,
/// the screen cleared, the scroll reset, for an arrow that moved
/// nothing. The ↓/→ end guards were already honest; every arm now
/// matches them, and a REAL move still switches.
#[test]
fn a_browse_verb_that_cannot_move_switches_nothing() {
    let (mut ui, _cap) = ui_with_engine();
    let board = board_of(&ui);
    ui.panes = vec![pane("ra:one.0", "0"), pane("ra:two.0", "2")];
    ui.select_pane(0);
    ui.screen = "the last screen we had".into();
    ui.scroll = 7;
    // ↑ at the top agent (the fixture roster is one): the pane keeps
    // its aim, the screen and the scroll keep their place.
    handle_key(&mut ui, &board, press(KeyCode::Up)).unwrap();
    assert_eq!(ui.agent_idx, 0, "the top agent has no ↑ to take");
    assert_eq!(ui.pane_idx, 0, "the pane did NOT snap to the first");
    assert_eq!(
        ui.pane().as_ref().map(|p| p.target.as_str()),
        Some("ra:one.0"),
        "the aim stayed on the pane the operator read"
    );
    assert_eq!(ui.scroll, 7, "↑ that cannot move keeps the scroll");
    assert_eq!(
        ui.screen, "the last screen we had",
        "↑ that cannot move does not clear the screen"
    );
    // ← at the first pane: the same honesty.
    handle_key(&mut ui, &board, press(KeyCode::Left)).unwrap();
    assert_eq!(ui.pane_idx, 0, "← past the first pane stays put");
    assert_eq!(ui.scroll, 7, "← that cannot move keeps the scroll");
    assert_eq!(
        ui.screen, "the last screen we had",
        "← that cannot move does not clear the screen"
    );
    // A REAL → still switches: the screen clears (the switch's own
    // semantics — the fresh pane's text must not sit under this one).
    handle_key(&mut ui, &board, press(KeyCode::Right)).unwrap();
    assert_eq!(ui.pane_idx, 1, "a real → moves to the next pane");
    assert!(
        ui.screen.is_empty(),
        "a real switch clears for the new pane"
    );
    // → at the LAST pane: the honest no-op — and the scroll/screen it
    // regains stay untouched.
    ui.screen = "the last screen we had".into();
    ui.scroll = 7;
    handle_key(&mut ui, &board, press(KeyCode::Right)).unwrap();
    assert_eq!(ui.pane_idx, 1, "the last pane has no → to take");
    assert_eq!(ui.scroll, 7);
    assert_eq!(ui.screen, "the last screen we had");
    // ↓ at the last agent (the fixture roster is one): the same.
    handle_key(&mut ui, &board, press(KeyCode::Down)).unwrap();
    assert_eq!(ui.agent_idx, 0);
    assert_eq!(ui.screen, "the last screen we had");
    // And a real ↑ agent move still switches (two agents on the board).
    {
        let mut b = ui.board.blocking_write();
        b.agents = vec![
            direct_mode_tests::agent("local"),
            direct_mode_tests::agent("van"),
        ];
    }
    ui.select_agent(1);
    handle_key(&mut ui, &board, press(KeyCode::Up)).unwrap();
    assert_eq!(ui.agent_idx, 0, "a real ↑ still moves to the older agent");
}

#[test]
fn ctrl_u_kills_to_start_and_the_empty_line_scrolls_again() {
    let (mut ui, _cap) = ui_with_engine();
    let board = board_of(&ui);
    for ch in "hello world".chars() {
        handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
    }
    // The cursor rides at the end: ctrl+u kills the WHOLE line.
    handle_key(&mut ui, &board, ctrl('u')).unwrap();
    assert!(
        ui.input.as_str().is_empty(),
        "ctrl+u with text kills to the start"
    );
    // Mid-line: type again, Home, one insert — the cursor sits after
    // it, ctrl+u kills from the start TO the cursor (not beyond).
    for ch in "world".chars() {
        handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
    }
    handle_key(&mut ui, &board, ctrl('a')).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Char('X'))).unwrap();
    assert_eq!(ui.input.as_str(), "Xworld", "ctrl+a went home");
    handle_key(&mut ui, &board, ctrl('u')).unwrap();
    assert_eq!(ui.input.as_str(), "world", "ctrl+u killed to the cursor");
    // The empty line returns ctrl+u to its documented half-page scroll.
    ui.input.clear();
    ui.screen = (1..=30)
        .map(|i| format!("line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    ui.screen_h = 10;
    let before = ui.scroll;
    assert_eq!(before, 0, "precondition: live");
    handle_key(&mut ui, &board, ctrl('u')).unwrap();
    assert!(
        ui.scroll > before,
        "empty line: ctrl+u scrolls again (the editing regime ends with the text)"
    );
}

/// THE honesty pin of the render: however long the line grows, the
/// `→ target` keeps its place (the old render clipped it away — a long
/// prompt hid WHERE the line goes), and the bar-cursor stays visible.
#[test]
fn a_long_line_keeps_the_target_and_the_cursor_visible() {
    let long = "x".repeat(200);
    let editor = crate::text_editor::TextEditor::new(&long, false);
    let hint = "   ⏎ send · esc clear · ctrl+t direct · PgUp scroll";
    // The cursor sits at the END of a 200-char line: the viewport
    // follows it (the tail is visible, not the head).
    let spans = crate::screen::compose_input_spans(&editor, "→ ra:one.0", hint, 120);
    let text: String = spans.iter().map(|s| s.content.clone()).collect();
    assert!(
        text.contains("→ ra:one.0"),
        "the target survives a long line: {text}"
    );
    assert!(text.contains(hint), "the hints survive: {text}");
    assert!(
        text.contains('…'),
        "the viewport says it is a window: {text}"
    );
    assert!(
        !text.contains(&long),
        "the whole 200 chars cannot render — the window is honest: {text}"
    );
    // The cursor rides AT the end (the bar between the visible tail
    // and the target — the target keeps its column).
    assert!(
        text.contains("▍ → ra:one.0   ⏎ send"),
        "the bar sits between the tail and the target: {text}"
    );
    // Home: the cursor at 0 — the window follows BACK (the head shows,
    // the bar right after the prefix).
    let mut home = editor.clone();
    home.handle_key(&KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
    let spans = crate::screen::compose_input_spans(&home, "→ ra:one.0", hint, 120);
    let text: String = spans.iter().map(|s| s.content.clone()).collect();
    assert!(
        text.starts_with("input ▏ ▍xxx"),
        "Home: the bar lands right after the prefix: {text}"
    );
}

/// The same budget honesty on a CYRILLIC line (wave 846, found live):
/// bytes paint double on cyrillic — the 813 class — and the only pin
/// of this compositer rode an ASCII line, so a half-cut tail or an
/// overflowing budget would have passed it. The painted spans must
/// hold the line's width in COLUMNS (prefix + window + caret + target
/// + hints), with the caret and the target visible.
#[test]
fn a_long_cyrillic_line_holds_the_budget_in_columns() {
    let long = "кириллический-промпт-".repeat(12); // 252 chars, 504 bytes
    let editor = crate::text_editor::TextEditor::new(&long, false);
    let hint = "   ⏎ send · esc clear · ctrl+t direct · PgUp scroll";
    let width: u16 = 150;
    let spans = crate::screen::compose_input_spans(&editor, "→ ra:one.0", hint, width);
    let used: usize = spans.iter().map(|s| s.width()).sum();
    assert!(
        usize::from(width) >= used,
        "the painted line holds the width budget: {used} > {width}"
    );
    let text: String = spans.iter().map(|s| s.content.clone()).collect();
    assert!(text.contains('…'), "the window says it is a window: {text}");
    assert!(text.contains("▍"), "the caret is painted: {text}");
    assert!(
        text.contains("→ ra:one.0"),
        "the target survives a long cyrillic line: {text}"
    );
    // The tail to the caret is the REAL text tail (the window follows
    // the caret): the last chars before the caret are the prompt's
    // last chars, not a byte-cut half-glyph.
    let caret = text.find('▍').expect("caret present");
    let tail = text[..caret].chars().rev().take(3).collect::<String>();
    assert_eq!(
        tail.chars().rev().collect::<String>(),
        "пт-",
        "the visible tail ends on the true text (char-boundary cut): …{tail}"
    );
}

// --- ctrl+r: the sent history's reverse search (readline's other verb) ----

/// An empty ring refuses in words (the 841 law: the verb acts nowhere, the
/// press still speaks) and arms nothing — the next ctrl+r, after a real
/// send, arms the search.
#[test]
fn ctrl_r_on_an_empty_ring_says_words_and_arms_nothing() {
    let (mut ui, _cap) = ui_with_engine();
    let board = board_of(&ui);
    handle_key(&mut ui, &board, ctrl('r')).unwrap();
    assert!(!ui.hist.searching(), "nothing to read — no search");
    let toast = ui.toasts.last().expect("the refusal spoke").clone();
    assert!(
        toast.text.contains("nothing sent yet"),
        "the refusal says why: {}",
        toast.text
    );
}

/// The armed search takes the letters — the LINE stands byte-for-byte (the
/// 852 draft law: the search never edits what is being written).
#[test]
fn ctrl_r_arms_the_search_and_the_needle_takes_the_letters() {
    let (mut ui, _cap) = ui_with_engine();
    let board = board_of(&ui);
    ui.hist.extend([
        "echo HISTORY-ALPHA".to_string(),
        "echo HISTORY-BETA".to_string(),
    ]);
    for ch in "echo dr".chars() {
        handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
    }
    handle_key(&mut ui, &board, ctrl('r')).unwrap();
    assert!(ui.hist.searching(), "the search armed");
    for ch in "alpha".chars() {
        handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
    }
    let view = ui.hist.search_state().expect("the search is open");
    assert_eq!(view.needle, "alpha", "the letters went to the needle");
    assert_eq!(
        view.candidate.as_deref(),
        Some("echo HISTORY-ALPHA"),
        "the needle narrowed live"
    );
    assert_eq!(view.counter, Some((1, 1)));
    assert_eq!(
        ui.input.as_str(),
        "echo dr",
        "the draft stands untouched under the search"
    );
    // Backspace lives on the needle too.
    handle_key(&mut ui, &board, press(KeyCode::Backspace)).unwrap();
    let view = ui.hist.search_state().expect("the search is open");
    assert_eq!(view.needle, "alph", "the needle lost its last letter");
    assert_eq!(
        view.candidate.as_deref(),
        Some("echo HISTORY-ALPHA"),
        "the match still holds"
    );
}

/// ⏎ over the search recalls the shown match INTO the line (the accept)
/// and the SECOND ⏎ sends it — the same key, two lives, in readline's
/// order. The walk re-anchors on the accepted line: ↑ continues older.
#[test]
fn enter_accepts_the_match_and_the_second_enter_sends_it() {
    let (mut ui, cap) = ui_with_engine();
    let board = board_of(&ui);
    {
        let mut b = ui.board.blocking_write();
        b.agents = vec![direct_mode_tests::agent("local")];
    }
    ui.panes = vec![pane("ra:one.0", "0")];
    ui.select_pane(0);
    ui.hist
        .extend(["echo OLD-ONE".to_string(), "echo NEW-TWO".to_string()]);
    handle_key(&mut ui, &board, ctrl('r')).unwrap();
    for ch in "old".chars() {
        handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
    }
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    assert_eq!(
        ui.input.as_str(),
        "echo OLD-ONE",
        "the accept landed the match in the line"
    );
    assert!(!ui.hist.searching(), "the accept closed the search");
    // The walk re-anchored: ↑ continues older from the accepted line.
    handle_key(&mut ui, &board, press(KeyCode::Up)).unwrap();
    assert_eq!(ui.input.as_str(), "echo OLD-ONE", "nothing older exists");
    // The second ⏎ SENDS (the search is closed — the key is the send's).
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    assert_eq!(
        cap.recv_timeout(PATIENCE).unwrap(),
        ("echo OLD-ONE".to_string(), true, None),
        "the recalled line went to the pane"
    );
    assert!(
        ui.input.as_str().is_empty(),
        "the line emptied for the next one"
    );
}

/// A failed accept (no match under the needle) says words and KEEPS the
/// search open — readline keeps searching; the line stands untouched.
#[test]
fn an_accept_over_no_match_says_words_and_keeps_the_search() {
    let (mut ui, _cap) = ui_with_engine();
    let board = board_of(&ui);
    ui.hist.extend(["echo ONE".to_string()]);
    handle_key(&mut ui, &board, ctrl('r')).unwrap();
    for ch in "zz".chars() {
        handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
    }
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    let toast = ui.toasts.last().expect("the refusal spoke").clone();
    assert!(
        toast.text.contains("no sent line matches 'zz'"),
        "the refusal names the needle: {}",
        toast.text
    );
    assert!(ui.hist.searching(), "the search stays open (readline)");
}

/// esc aborts with the draft byte-for-byte (readline restores the
/// original line) — and the normal esc arm (clear the line) did NOT run.
#[test]
fn esc_leaves_the_search_and_the_draft_byte_for_byte() {
    let (mut ui, _cap) = ui_with_engine();
    let board = board_of(&ui);
    ui.hist.extend(["echo ONE".to_string()]);
    for ch in "echo draft".chars() {
        handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
    }
    handle_key(&mut ui, &board, ctrl('r')).unwrap();
    for ch in "on".chars() {
        handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
    }
    handle_key(&mut ui, &board, press(KeyCode::Esc)).unwrap();
    assert!(!ui.hist.searching(), "the search is closed");
    assert_eq!(
        ui.input.as_str(),
        "echo draft",
        "the draft survived the search whole"
    );
}

/// A chord the search does not own ABORTS it and takes its normal arm in
/// the same press (readline re-executes the key): ↑ with a draft walks
/// the sent history — the search dies, the walk acts.
#[test]
fn an_up_arrow_leaves_the_search_and_walks_the_history() {
    let (mut ui, _cap) = ui_with_engine();
    let board = board_of(&ui);
    ui.hist.extend(["echo SENT-ONE".to_string()]);
    for ch in "echo draft".chars() {
        handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
    }
    handle_key(&mut ui, &board, ctrl('r')).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Up)).unwrap();
    assert!(!ui.hist.searching(), "the arrow left the search");
    assert_eq!(
        ui.input.as_str(),
        "echo SENT-ONE",
        "the walk recalled the newest sent line (the normal arm ran)"
    );
}

/// A paste while the search is open lands in the NEEDLE (a paste is
/// typing) — the same one-line fold, the search re-runs, the line under
/// the search stands untouched.
#[test]
fn a_paste_while_the_search_is_open_lands_in_the_needle() {
    let (mut ui, _cap) = ui_with_engine();
    let board = board_of(&ui);
    ui.hist.extend(["echo alpha beta line".to_string()]);
    handle_key(&mut ui, &board, ctrl('r')).unwrap();
    crate::paste::paste_text(&mut ui, "alpha\nbeta").unwrap();
    let view = ui.hist.search_state().expect("the search is open");
    assert_eq!(
        view.needle, "alpha beta",
        "the chunk folded to one line and joined the needle"
    );
    assert_eq!(
        view.candidate.as_deref(),
        Some("echo alpha beta line"),
        "the search re-ran over the pasted needle"
    );
    assert!(ui.input.as_str().is_empty(), "the line stands untouched");
}

/// The search row paints its three words: the candidate in the editor
/// window (what ⏎ recalls), the `(reverse-i-search)` tag, the needle and
/// the counter (` · 1 of 2`); no match speaks its own word. The send-hint
/// yields while the search is open (`⏎ send` there would lie — the 773
/// rule).
#[test]
fn the_search_row_paints_the_candidate_the_tag_and_the_counter() {
    let (mut ui, _cap) = ui_with_engine();
    ui.hist.extend([
        "echo OLD-ALPHA".to_string(),
        "echo NEW-ALPHA".to_string(),
        "echo UNRELATED".to_string(),
    ]);
    let board = board_of(&ui);
    handle_key(&mut ui, &board, ctrl('r')).unwrap();
    for ch in "alpha".chars() {
        handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
    }
    let s = screen_frame(&mut ui);
    let row = s
        .lines()
        .find(|l| l.contains("reverse-i-search"))
        .expect("the search row is painted");
    assert!(
        row.contains("echo NEW-ALPHA"),
        "the candidate rides the window: {row}"
    );
    assert!(row.contains("alpha"), "the needle rides the tail: {row}");
    assert!(row.contains("1 of 2"), "the counter names the place: {row}");
    assert!(
        !row.contains("⏎ send"),
        "the send verb yields to the search: {row}"
    );
    // A second ctrl+r walks the older match; the counter follows.
    handle_key(&mut ui, &board, ctrl('r')).unwrap();
    let s = screen_frame(&mut ui);
    assert!(
        s.lines()
            .find(|l| l.contains("reverse-i-search"))
            .expect("the search row")
            .contains("2 of 2"),
        "the walked match names its place"
    );
    // A needle with no match says so — and the candidate window empties.
    for _ in 0..5 {
        handle_key(&mut ui, &board, press(KeyCode::Backspace)).unwrap();
    }
    for ch in "zzz".chars() {
        handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
    }
    let s = screen_frame(&mut ui);
    let row = s
        .lines()
        .find(|l| l.contains("reverse-i-search"))
        .expect("the search row");
    assert!(row.contains("no match"), "the honest word: {row}");
    assert!(!row.contains("echo OLD-ALPHA"), "no stale candidate: {row}");
}
