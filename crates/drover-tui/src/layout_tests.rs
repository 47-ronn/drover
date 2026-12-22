//! Wave 1150: the layout family — ctrl-chords answer on the Russian
//! ЙЦУКЕН layout, through the REAL handler where it matters.

#![cfg(test)]

use crate::keys::{self, Send};
use crate::layout::latinize_ctrl;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

/// Capture patience (the storm law, ui/freeze_tests wording): the wait
/// rides an in-process worker that answers in µs on an idle machine,
/// but a loaded machine schedules everyone late — the deadline exists
/// so a broken worker FAILS instead of hanging, and it must survive
/// that storm. 30 s still bounds the red.
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(30);

fn press(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
    let mut k = KeyEvent::new(code, mods);
    k.kind = KeyEventKind::Press;
    k
}

fn cyr(ch: char, mods: KeyModifiers) -> KeyEvent {
    press(KeyCode::Char(ch), mods)
}

/// The whole ЙЦУКЕН table maps to the physical key, not the sound: ctrl+к
/// is ctrl+R (к sits on the R key). One arm per QWERTY letter, uppercase
/// folds to the lowercase chord (real terminals cannot tell ctrl+C from
/// ctrl+shift+c — the 1014 law).
#[test]
fn the_ytsuken_table_maps_to_the_physical_key() {
    let table = [
        ('й', 'q'),
        ('ц', 'w'),
        ('у', 'e'),
        ('к', 'r'),
        ('е', 't'),
        ('н', 'y'),
        ('г', 'u'),
        ('ш', 'i'),
        ('щ', 'o'),
        ('з', 'p'),
        ('ф', 'a'),
        ('ы', 's'),
        ('в', 'd'),
        ('а', 'f'),
        ('п', 'g'),
        ('р', 'h'),
        ('о', 'j'),
        ('л', 'k'),
        ('д', 'l'),
        ('я', 'z'),
        ('ч', 'x'),
        ('с', 'c'),
        ('м', 'v'),
        ('и', 'b'),
        ('т', 'n'),
        ('ь', 'm'),
    ];
    for (c, latin) in table {
        let out = latinize_ctrl(cyr(c, KeyModifiers::CONTROL));
        assert_eq!(
            out.code,
            KeyCode::Char(latin),
            "ctrl+{c} is the physical {latin} key"
        );
        assert_eq!(out.modifiers, KeyModifiers::CONTROL);
    }
    // Uppercase keycaps fold to the lowercase chord (their control byte).
    assert_eq!(
        latinize_ctrl(cyr('С', KeyModifiers::CONTROL)).code,
        KeyCode::Char('c')
    );
    assert_eq!(
        latinize_ctrl(cyr('К', KeyModifiers::CONTROL)).code,
        KeyCode::Char('r')
    );
    // Ukrainian і occupies the same layout's S key.
    assert_eq!(
        latinize_ctrl(cyr('і', KeyModifiers::CONTROL)).code,
        KeyCode::Char('s')
    );
}

/// Keys without a control byte stay put: ё is the backtick key, ж/э/б/ю are
/// punctuation keys — herdr's gate rewrites only keys a control byte exists
/// for. A fold to an invented byte would be a lie.
#[test]
fn letters_without_a_control_byte_stay_untouched() {
    for ch in ['ё', 'ж', 'э', 'б', 'ю'] {
        let out = latinize_ctrl(cyr(ch, KeyModifiers::CONTROL));
        assert_eq!(out.code, KeyCode::Char(ch), "{ch} has no control byte");
        assert_eq!(out.modifiers, KeyModifiers::CONTROL);
    }
}

/// The gate is EXACTLY bare CONTROL: shift chords keep the layout character
/// (a terminal that reports them delivers them as text), ctrl+alt may be
/// AltGr typing, plain typing is Russian as always. Latin chords are already
/// themselves.
#[test]
fn the_gate_is_exactly_bare_control() {
    for mods in [
        KeyModifiers::NONE,
        KeyModifiers::SHIFT,
        KeyModifiers::ALT,
        KeyModifiers::CONTROL | KeyModifiers::SHIFT,
        KeyModifiers::CONTROL | KeyModifiers::ALT,
        KeyModifiers::SUPER,
    ] {
        let out = latinize_ctrl(cyr('с', mods));
        assert_eq!(
            out.code,
            KeyCode::Char('с'),
            "mods {mods:?} keep the layout char"
        );
        assert_eq!(out.modifiers, mods);
    }
    let latin = latinize_ctrl(cyr('k', KeyModifiers::CONTROL));
    assert_eq!(latin.code, KeyCode::Char('k'), "latin passes through");
}

/// The byte law on the Russian layout: after the rewrite `translate` sends
/// the SAME tmux name the Latin chord sends — ctrl+с SIGINTs the pane,
/// ctrl+к is bash's reverse-search (0x12), ctrl+ц kills a word.
#[test]
fn a_cyrillic_ctrl_chord_sends_the_same_control_byte() {
    for (ch, name) in [('с', "C-c"), ('к', "C-r"), ('ц', "C-w"), ('й', "C-q")] {
        let key = latinize_ctrl(cyr(ch, KeyModifiers::CONTROL));
        assert_eq!(
            keys::translate(&key),
            Send::Key(name.into()),
            "ctrl+{ch} speaks the byte of {name}"
        );
    }
}

/// The gate keeps ctrl+shift+Cyrillic dead at the byte layer too (no
/// rewrite, no invented fold): a Nothing is honest, a C-c that the
/// terminal delivered as text is not.
#[test]
fn ctrl_shift_cyrillic_stays_dead_at_the_byte_layer() {
    let key = cyr('с', KeyModifiers::CONTROL | KeyModifiers::SHIFT);
    assert_eq!(keys::translate(&key), Send::Nothing);
}

// === through the REAL handler ============================================

use crate::ui::{self, key_close_tests::bare_ui, View};

fn key_press(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
    press(code, mods)
}

/// ctrl+с quits on the Russian layout exactly like ctrl+c — the physical
/// key IS the C key, and quit is reachable everywhere.
#[test]
fn ctrl_c_on_the_russian_layout_quits() {
    let mut ui = bare_ui();
    let board = ui.board.blocking_read().clone();
    let err = ui::handle_key(
        &mut ui,
        &board,
        key_press(KeyCode::Char('с'), KeyModifiers::CONTROL),
    )
    .expect_err("ctrl+с is the quit chord");
    assert!(err.to_string().contains("__drover_quit__"));
}

/// ctrl+й (the physical Q key) quits even from direct mode — the escape
/// hatch wins on every layout.
#[test]
fn ctrl_q_on_the_russian_layout_quits_from_direct_mode() {
    let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
    let board = ui.board.blocking_read().clone();
    ui::handle_key(
        &mut ui,
        &board,
        key_press(KeyCode::Char('t'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert!(ui.direct, "direct mode is on");
    let res = ui::handle_key(
        &mut ui,
        &board,
        key_press(KeyCode::Char('й'), KeyModifiers::CONTROL),
    );
    let err = res.expect_err("ctrl+й is the quit chord");
    assert!(err.to_string().contains("__drover_quit__"));
}

/// ctrl+л opens the palette on a list view — the physical K key, the same
/// chord ctrl+k has served since wave 6.
#[test]
fn the_palette_answers_the_physical_k_key() {
    let mut ui = bare_ui();
    ui.view = View::Workflows;
    let board = ui.board.blocking_read().clone();
    ui::handle_key(
        &mut ui,
        &board,
        key_press(KeyCode::Char('л'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert!(
        matches!(ui.modal, Some(crate::ui::Modal::Palette { .. })),
        "ctrl+л is ctrl+k"
    );
}

/// On the agent's screen ctrl+k is kill-pane — and ctrl+л (the Cyrillic
/// keycap of the same physical K key) opens the same confirmation. The
/// physical-key correspondence, not transliteration: к is the R key, and
/// ctrl+r is a different chord entirely.
#[test]
fn kill_pane_confirm_answers_the_physical_k_key() {
    let mut ui = bare_ui();
    ui.view = View::Screen;
    ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
        target: "ra:test.0".into(),
        pane_id: "%1".into(),
        session: "ra".into(),
        window: "test".into(),
        command: "bash".into(),
        dead: false,
    }];
    let board = ui.board.blocking_read().clone();
    ui::handle_key(
        &mut ui,
        &board,
        key_press(KeyCode::Char('л'), KeyModifiers::CONTROL),
    )
    .unwrap();
    match &ui.modal {
        Some(crate::ui::Modal::Confirm { question, .. }) => {
            assert!(
                question.contains("kill pane"),
                "the same confirm: {question}"
            );
        }
        other => panic!("ctrl+л opens the kill confirm, got {other:?}"),
    }
    ui.modal = None;
    // And the physical R key stays the physical R chord: ctrl+к is NOT a
    // kill-pane — the table never conflates sound with position.
    ui::handle_key(
        &mut ui,
        &board,
        key_press(KeyCode::Char('к'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert!(ui.modal.is_none(), "ctrl+к is ctrl+r, not kill-pane");
}

/// Direct mode speaks the pane's own bytes on the Russian layout: ctrl+с
/// SIGINTs the pane (and does NOT quit drover — ctrl+c's own exception),
/// ctrl+ц is the byte of C-w (bash kill-word).
#[test]
fn direct_mode_speaks_the_cyrillic_control_bytes() {
    let (mut ui, cap) = crate::ui::direct_mode_tests::ui_with_engine();
    let board = ui.board.blocking_read().clone();
    ui::handle_key(
        &mut ui,
        &board,
        key_press(KeyCode::Char('t'), KeyModifiers::CONTROL),
    )
    .unwrap();
    ui::handle_key(
        &mut ui,
        &board,
        key_press(KeyCode::Char('с'), KeyModifiers::CONTROL),
    )
    .unwrap();
    ui::handle_key(
        &mut ui,
        &board,
        key_press(KeyCode::Char('ц'), KeyModifiers::CONTROL),
    )
    .unwrap();
    let first = cap.recv_timeout(PATIENCE).unwrap();
    assert_eq!(
        first,
        (String::new(), false, Some("C-c".into())),
        "ctrl+с SIGINTs the pane"
    );
    let second = cap.recv_timeout(PATIENCE).unwrap();
    assert_eq!(
        second,
        (String::new(), false, Some("C-w".into())),
        "ctrl+ц is C-w"
    );
    assert!(ui.direct, "ctrl+с in direct mode is not a quit");
}

/// Plain typing is never touched: in direct mode a Cyrillic letter is the
/// text it always was — the layout types Russian into the pane.
#[test]
fn direct_typing_stays_cyrillic() {
    let (mut ui, cap) = crate::ui::direct_mode_tests::ui_with_engine();
    let board = ui.board.blocking_read().clone();
    ui::handle_key(
        &mut ui,
        &board,
        key_press(KeyCode::Char('t'), KeyModifiers::CONTROL),
    )
    .unwrap();
    for ch in ['п', 'р', 'и'] {
        ui::handle_key(
            &mut ui,
            &board,
            key_press(KeyCode::Char(ch), KeyModifiers::NONE),
        )
        .unwrap();
    }
    assert_eq!(ui.direct_buf, "при", "plain Cyrillic types Cyrillic");
    let _ = cap.recv_timeout(std::time::Duration::from_millis(50));
}
