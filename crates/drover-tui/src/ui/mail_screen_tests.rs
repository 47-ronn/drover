//! The mail's bench door (wave 1034): the 1030/1033 dictionary ("open
//! what's under the cursor") reaches the inbox — `o` on a mail row lands
//! [1] aimed at the agent the row NAMES (`to_agent` is the letter's
//! working end: the agent the follow-up runs on). The address is the
//! resolver's truth (the 909 rule): a ghost — a peer that left the
//! roster — refuses in words and the mail STAYS with its cursor (the
//! 841 rule, the 800 rule). While typing, `o` is a filter letter, never
//! a door (the 794 family).

use super::*;
use crate::ui::direct_mode_tests::{agent, ui_with_engine};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drover_core::envelope::Envelope;

fn key(code: KeyCode) -> KeyEvent {
    let mut k = KeyEvent::new(code, KeyModifiers::NONE);
    k.kind = KeyEventKind::Press;
    k
}

fn letter(to: &str) -> Envelope {
    Envelope {
        id: format!("e1034-{to}"),
        to_agent: to.into(),
        topic: "t1034".into(),
        payload: "watch me".into(),
        from: "drover-kkk".into(),
        state: "failed".into(),
        task_id: None,
        reply: None,
        created_at: 0,
        delivered_at: None,
        delivery_note: Some("delivery refused".into()),
    }
}

fn board_with(agents: Vec<drover_core::AgentInfo>) -> Board {
    Board {
        agents,
        workflows: vec![],
        ..Default::default()
    }
}

fn inbox_modal(mail: Vec<Envelope>, cursor: usize, typing: bool) -> Modal {
    Modal::Inbox {
        mail,
        cursor,
        query: crate::text_editor::TextEditor::default(),
        typing,
    }
}

/// THE pin: the cursor sits on the letter TO kkk (the second row) — `o`
/// lands the screen on kkk, the row's recipient, not the place the
/// operator was aimed at before. The landing is the authoritative
/// switch (the 1030 semantics) and the mail is gone — [1] is where you
/// now are.
#[test]
fn o_on_a_mail_row_lands_the_screen_on_the_rows_recipient() {
    let (mut ui, _cap) = ui_with_engine();
    let roster = vec![agent("kkk"), agent("local")];
    let b = board_with(roster);
    *ui.board.blocking_write() = b.clone();
    ui.view = View::Hosts;
    ui.select_agent(0); // aimed at kkk before the door
    ui.modal = Some(inbox_modal(vec![letter("local"), letter("kkk")], 1, false));

    handle_key(&mut ui, &b, key(KeyCode::Char('o'))).unwrap();
    assert_eq!(ui.view, View::Screen, "the screen opens");
    assert_eq!(
        ui.sel_id, "id-kkk",
        "the selection IS the row's recipient (cursor row), not the first row's"
    );
    assert!(ui.modal.is_none(), "the jump closes the mail");
}

/// A letter whose recipient has left the roster: the door speaks the
/// resolver's words and the mail STANDS — view, modal and cursor
/// untouched (an advertised verb never swallows; a reading surface
/// never closes itself).
#[test]
fn o_speaks_and_the_mail_stays_when_the_recipient_is_a_ghost() {
    let (mut ui, _cap) = ui_with_engine();
    let roster = vec![agent("kkk"), agent("local")];
    let b = board_with(roster);
    *ui.board.blocking_write() = b.clone();
    ui.view = View::Hosts;
    ui.select_agent(0);
    ui.modal = Some(inbox_modal(vec![letter("kkk"), letter("ghost")], 1, false));

    handle_key(&mut ui, &b, key(KeyCode::Char('o'))).unwrap();
    assert_eq!(ui.view, View::Hosts, "the surface stays");
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("ghost is not in the roster")),
        "the words name the missing address: {:?}",
        ui.toasts
    );
    match &ui.modal {
        Some(Modal::Inbox { cursor, .. }) => {
            assert_eq!(*cursor, 1, "the cursor never moves onto a ghost");
        }
        other => panic!("the mail stays open, got {other:?}"),
    }
}

/// While the caret holds the filter, `o` is a LETTER in the query — the
/// 794 family: verbs gated on `!typing` stay dead, the editor eats the
/// key, the door must not jump mid-word.
#[test]
fn o_while_typing_is_a_filter_letter_not_a_door() {
    let (mut ui, _cap) = ui_with_engine();
    let roster = vec![agent("kkk"), agent("local")];
    let b = board_with(roster);
    *ui.board.blocking_write() = b.clone();
    ui.view = View::Hosts;
    ui.select_agent(0);
    ui.modal = Some(inbox_modal(vec![letter("local")], 0, true));

    handle_key(&mut ui, &b, key(KeyCode::Char('o'))).unwrap();
    assert_eq!(ui.view, View::Hosts, "no jump while typing");
    assert_eq!(ui.sel_id, "id-kkk", "the selection never moves");
    match &ui.modal {
        Some(Modal::Inbox { query, typing, .. }) => {
            assert_eq!(query.as_str(), "o", "the filter ate the letter");
            assert!(*typing, "still typing");
        }
        other => panic!("the inbox stays open, got {other:?}"),
    }
}

/// An empty mailbox (or a filter hiding every row): the door answers
/// with the family's words and the modal stands — the same refusal the
/// row verbs speak (the 893 dictionary).
#[test]
fn o_on_a_missing_row_speaks_the_familys_words() {
    let (mut ui, _cap) = ui_with_engine();
    let b = board_with(vec![agent("kkk")]);
    *ui.board.blocking_write() = b.clone();
    ui.view = View::Hosts;
    ui.modal = Some(inbox_modal(vec![], 0, false));

    handle_key(&mut ui, &b, key(KeyCode::Char('o'))).unwrap();
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("no envelopes — s sends one")),
        "the empty words teach the compose verb: {:?}",
        ui.toasts
    );
    assert!(
        matches!(ui.modal, Some(Modal::Inbox { .. })),
        "the mail stays for the words' verb to act in"
    );
}

/// The advertisement (the 853 rule — every verb names itself where it
/// acts): the title sells the door (`o screen` second — the 1033
/// grammar), keeps the way out and the stop/compose verbs, and the
/// painted line FITS the 92-col popup (the 868 contract — a wider
/// survivor set clips `esc close` off the paint). R resend yields the
/// width here; the detail's title teaches it where the verb lives.
#[test]
fn the_inbox_title_sells_the_door_and_keeps_the_way_out() {
    let (w, h) = (92u16, 20u16);
    let backend = ratatui::backend::TestBackend::new(w, h);
    let mut term = ratatui::Terminal::new(backend).unwrap();
    let mail = vec![letter("local"), letter("kkk"), letter("kkk")];
    term.draw(|f| {
        crate::inbox::render_inbox(
            f,
            ratatui::layout::Rect::new(0, 0, w, h),
            &mail,
            0,
            &crate::text_editor::TextEditor::default(),
            false,
        );
    })
    .unwrap();
    let buf = term.backend().buffer();
    let s: String = (0..h)
        .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<String>();
    assert!(
        s.contains("o screen · s send"),
        "the door sells second: {s}"
    );
    assert!(s.contains("esc close"), "the way out never yields: {s}");
    assert!(s.contains("x withdraw"), "the stop hand stays: {s}");
    assert!(s.contains("y yank"), "the copy hand stays: {s}");
    assert!(
        !s.contains("R resend"),
        "the yield is the width's honesty — a wider paint clips the way out: {s}"
    );
}

/// THE pin, the detail edition (wave 1035): the reader sits INSIDE the
/// letter to `local` — `o` lands the screen on the letter's recipient
/// and BOTH windows are gone ([1] is where you now are; the
/// authoritative switch resets panes/screen — the 748 class).
#[test]
fn o_in_the_detail_lands_the_screen_on_the_letters_recipient() {
    let (mut ui, _cap) = ui_with_engine();
    let roster = vec![agent("kkk"), agent("local")];
    let b = board_with(roster);
    *ui.board.blocking_write() = b.clone();
    ui.view = View::Hosts;
    ui.select_agent(0); // aimed at kkk before the door
    ui.modal = Some(Modal::EnvelopeDetail {
        env: letter("local"),
        scroll: 3,
        hx: 1,
        row: 0,
        query: crate::text_editor::TextEditor::default(),
    });

    handle_key(&mut ui, &b, key(KeyCode::Char('o'))).unwrap();
    assert_eq!(ui.view, View::Screen, "the screen opens from the read");
    assert_eq!(
        ui.sel_id, "id-local",
        "the selection IS the letter's recipient, not the place the cursor was"
    );
    assert!(ui.modal.is_none(), "the jump closes BOTH windows");
}

/// A letter whose recipient has left the roster: the door speaks the
/// resolver's words and the detail STANDS with its scroll and slice
/// intact (an advertised verb never swallows; a reading surface never
/// closes itself on a refusal — the tail re-put carries the modal).
#[test]
fn o_in_the_detail_speaks_and_the_reading_place_stands_on_a_ghost() {
    let (mut ui, _cap) = ui_with_engine();
    let roster = vec![agent("kkk"), agent("local")];
    let b = board_with(roster);
    *ui.board.blocking_write() = b.clone();
    ui.view = View::Hosts;
    ui.select_agent(0);
    ui.modal = Some(Modal::EnvelopeDetail {
        env: letter("ghost"),
        scroll: 3,
        hx: 1,
        row: 0,
        query: crate::text_editor::TextEditor::default(),
    });

    handle_key(&mut ui, &b, key(KeyCode::Char('o'))).unwrap();
    assert_eq!(ui.view, View::Hosts, "the surface stays");
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("ghost is not in the roster")),
        "the words name the missing address: {:?}",
        ui.toasts
    );
    match &ui.modal {
        Some(Modal::EnvelopeDetail { scroll, hx, .. }) => {
            assert_eq!(*scroll, 3, "the reader keeps their place");
            assert_eq!(*hx, 1, "the slice keeps its window");
        }
        other => panic!("the detail stays open, got {other:?}"),
    }
}

/// The detail's title sells the door before the way out (the 853 rule —
/// the verb names itself where it acts), and the identity leads bare:
/// the 1035 swap traded the `envelope — ` prefix for the door's
/// advertisement (net-zero width — a wide identity clipped the tail
/// before, it clips no more of the words now).
#[test]
fn the_detail_title_sells_the_door_and_leads_with_the_identity() {
    let e = letter("local");
    let t = crate::inbox::envelope_title(&e, false, false, 0, 9, 0, 92);
    assert!(
        t.contains("drover-kkk → local · t1034"),
        "identity first: {t}"
    );
    assert!(
        t.contains("y yank · o screen · esc inbox"),
        "the door sells before the way out: {t}"
    );
    assert!(
        t.contains("s send · x withdraw · R resend"),
        "the verbs stay: {t}"
    );
    assert!(!t.contains("envelope —"), "the prefix is spent: {t}");
}

/// The 868 contract reaches the detail's title (wave 1036): a WIDE
/// topic does not clip the way out mid-word — the verbs yield WHOLE
/// segments from the tail (the door first — it also sells in the list's
/// title), the identity and the way out keep their columns, and the
/// painted line fits the budget it was given.
#[test]
fn a_wide_topic_yields_whole_verbs_and_keeps_the_way_out() {
    let mut e = letter("local");
    e.topic = "a-wide-topic-for-the-budget-pin".into();
    let t = crate::inbox::envelope_title(&e, false, false, 0, 9, 0, 90);
    assert!(
        t.contains("a-wide-topic-for-the-budget-pin"),
        "the identity never yields (the 741 priority): {t}"
    );
    assert!(
        t.contains("s send · x withdraw · esc inbox"),
        "the way out stays, whole: {t}"
    );
    assert!(
        !t.contains("o screen") && !t.contains("y yank") && !t.contains("R resend"),
        "the yield is whole segments, tail-first (the door first): {t}"
    );
    let painted = unicode_width::UnicodeWidthStr::width(t.as_str());
    assert!(
        painted <= 90,
        "the budget wraps the paint: {painted} ≤ 90: {t}"
    );
}

/// The grammar's documented limit (the 741 priority's own edge): an
/// identity wider than the whole row keeps its words in the STRING and
/// the way out keeps its words too — the paint decides what fits, the
/// function never half-words a segment away.
#[test]
fn an_identity_wider_than_the_row_keeps_its_words_in_the_string() {
    let mut e = letter("local");
    e.topic = "w".repeat(100);
    let t = crate::inbox::envelope_title(&e, false, false, 0, 9, 0, 90);
    assert!(t.contains(&"w".repeat(100)), "identity whole: {t}");
    assert!(t.contains("esc inbox"), "the way out's words stay: {t}");
}
