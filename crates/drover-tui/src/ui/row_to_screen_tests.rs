//! The row's bench door (wave 1030): a workflow's `dst` IS the agent that
//! runs the follow-up — `o` on the board (and `o` in the full-screen
//! contract) lands [1] aimed at it. The address is the resolver's truth
//! (the wave-909 rule): a UNIQUE name lands, an ambiguous twin or a ghost
//! refuses in words and the surface STAYS — never a silent first-twin
//! landing, never a swallowed verb (the 841 rule).

use super::*;
use crate::ui::direct_mode_tests::{agent, ui_with_engine};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn key(code: KeyCode) -> KeyEvent {
    let mut k = KeyEvent::new(code, KeyModifiers::NONE);
    k.kind = KeyEventKind::Press;
    k
}

fn wf(id: &str, dst: &str) -> drover_core::workflow::Workflow {
    drover_core::workflow::Workflow {
        id: id.into(),
        name: format!("w1030-{id}"),
        sources: vec![],
        join: drover_core::workflow::Join::All,
        dst_agent: dst.into(),
        prompt: "p".into(),
        verify: None,
        max_iterations: 1,
        require_gate: false,
        state: "armed".into(),
        iterations: 0,
        fired_task: None,
        note: None,
        created_at: 0,
        state_changed_at: 0,
        wake_at: None,
        fired_task_status: None,
    }
}

fn board_with(dst: &str, agents: Vec<drover_core::AgentInfo>) -> Board {
    Board {
        agents,
        workflows: vec![wf("a", dst)],
        ..Default::default()
    }
}

/// THE pin: the operator aims at the row (dst `local`, selected agent
/// `kkk`), presses `o` — the screen view lands on `local`, the strip and
/// the verbs own ITS data. The landing is the authoritative switch: the
/// selection records the dst's id (the re-aim address), not the place
/// the cursor happened to be.
#[test]
fn o_on_a_row_lands_the_screen_on_the_rows_dst() {
    let (mut ui, _cap) = ui_with_engine();
    let roster = vec![agent("kkk"), agent("local")];
    let b = board_with("local", roster.clone());
    *ui.board.blocking_write() = b.clone();
    ui.view = View::Workflows;
    ui.select_agent(0); // aimed at kkk before the door
    assert_eq!(ui.sel_id, "id-kkk");

    handle_key(&mut ui, &b, key(KeyCode::Char('o'))).unwrap();
    assert_eq!(ui.view, View::Screen, "the screen opens");
    assert_eq!(
        ui.sel_id, "id-local",
        "the selection IS the row's dst agent"
    );
    assert_eq!(ui.agent_name(), "local", "the header names the dst");
}

/// A dst the roster does not hold: the door speaks (the 841 rule) and the
/// board STAYS — the selection and the view untouched. The roster is the
/// address truth; a ghost has no screen.
#[test]
fn o_speaks_when_the_roster_has_no_such_host() {
    let (mut ui, _cap) = ui_with_engine();
    let roster = vec![agent("kkk"), agent("local")];
    let b = board_with("ghost", roster);
    *ui.board.blocking_write() = b.clone();
    ui.view = View::Workflows;
    ui.select_agent(0);

    handle_key(&mut ui, &b, key(KeyCode::Char('o'))).unwrap();
    assert_eq!(ui.view, View::Workflows, "the board stays");
    assert_eq!(
        ui.sel_id, "id-kkk",
        "the selection never moves onto a ghost"
    );
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("ghost is not in the roster")),
        "the words name the missing address: {:?}",
        ui.toasts
    );
}

/// Two hosts answering one name (two consoles on one machine, two
/// companions named `local`): the name is not an address — the resolver's
/// words refuse the ride, never a silent first-twin landing (the 909
/// rule, the door edition).
#[test]
fn o_refuses_an_ambiguous_name_and_never_lands_on_a_twin() {
    let (mut ui, _cap) = ui_with_engine();
    let roster = vec![agent("local"), agent("local")];
    let b = board_with("local", roster);
    *ui.board.blocking_write() = b.clone();
    ui.view = View::Workflows;
    ui.select_agent(0);

    handle_key(&mut ui, &b, key(KeyCode::Char('o'))).unwrap();
    assert_eq!(ui.view, View::Workflows, "the board stays");
    assert!(
        ui.toasts.iter().any(|t| t
            .text
            .contains("'local' names 2 hosts — the name is ambiguous")),
        "the resolver's words refuse the ride: {:?}",
        ui.toasts
    );
}

/// No row under the door: the row-missing words, one dictionary with the
/// other row verbs (the 841 rule — an advertised verb never swallows).
#[test]
fn o_with_no_row_speaks_the_board_words() {
    let (mut ui, _cap) = ui_with_engine();
    let roster = vec![agent("kkk"), agent("local")];
    let b = Board {
        agents: roster,
        workflows: vec![],
        ..Default::default()
    };
    *ui.board.blocking_write() = b.clone();
    ui.view = View::Workflows;
    ui.select_agent(0);

    handle_key(&mut ui, &b, key(KeyCode::Char('o'))).unwrap();
    assert_eq!(ui.view, View::Workflows);
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains(crate::workflows::BOARD_EMPTY_WORDS)),
        "the empty board teaches a: {:?}",
        ui.toasts
    );
}

/// The full-screen contract answers `o` from the reading place (the 882
/// rule — the contract answers the row's verbs): the jump CLOSES the
/// contract — the screen is the landing, nothing of the old read leaks
/// (scroll/hx reset with the modal).
#[test]
fn the_contract_answers_o_and_lands_the_screen() {
    let (mut ui, _cap) = ui_with_engine();
    let roster = vec![agent("kkk"), agent("local")];
    let b = board_with("local", roster);
    *ui.board.blocking_write() = b.clone();
    ui.view = View::Workflows;
    ui.select_agent(0);
    ui.detail = Some(Detail::Workflow("a".into()));
    ui.detail_scroll = 7;
    ui.detail_hx = 3;

    crate::detail::detail_key(&mut ui, KeyCode::Char('o')).unwrap();
    assert!(ui.detail.is_none(), "the jump closes the contract");
    assert_eq!(ui.detail_scroll, 0, "the read's scroll does not leak");
    assert_eq!(ui.detail_hx, 0, "the read's hscroll does not leak");
    assert_eq!(ui.view, View::Screen, "the screen opens");
    assert_eq!(ui.sel_id, "id-local", "the selection IS the dst agent");
}

/// The contract KEEPS reading when the door refuses (the 800 rule — a
/// reading surface never closes itself): the words speak, esc remains
/// the close.
#[test]
fn the_contract_keeps_reading_when_o_refuses() {
    let (mut ui, _cap) = ui_with_engine();
    let roster = vec![agent("kkk"), agent("local")];
    let b = board_with("ghost", roster);
    *ui.board.blocking_write() = b.clone();
    ui.view = View::Workflows;
    ui.select_agent(0);
    ui.detail = Some(Detail::Workflow("a".into()));

    crate::detail::detail_key(&mut ui, KeyCode::Char('o')).unwrap();
    assert!(
        ui.detail.is_some(),
        "a refused door never closes the reading surface"
    );
    assert_eq!(ui.view, View::Workflows);
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("ghost is not in the roster")),
        "the words name the missing address: {:?}",
        ui.toasts
    );
}

/// The 853 rule: the palette must name EVERY view verb — the bench door
/// is findable by its own word ("screen" matches the view jump AND the
/// row-led door; the hint is the key that runs it).
#[test]
fn the_palette_names_the_row_screen_verb() {
    let cmds = crate::palette::workflow_cmds();
    let door = cmds
        .iter()
        .find(|c| c.hint == "o")
        .expect("the bench door rides the catalog");
    assert!(
        door.label.contains("screen"),
        "the label is findable by its own word: {}",
        door.label
    );
    assert_eq!(door.key.code, KeyCode::Char('o'));
    // The catalog's cap follows the honest content (997/1030): every
    // command survives an empty query — none clipped by the page.
    assert!(
        cmds.len() <= crate::palette::PAL_PAGE,
        "the catalog fits the page: {} > {}",
        cmds.len(),
        crate::palette::PAL_PAGE
    );
}

// REVERSE (one-time, wave 1030): neutralize the board's `o` arm (make it
// fall through to `_ => {}`) — `o_on_a_row_lands_the_screen_on_the_rows_dst`
// and `o_speaks_when_the_roster_has_no_such_host` fall exactly there (the
// verb swallows silently); remove the contract's arm — the two contract
// pins fall; drop the resolver use — the ambiguous pin falls on the twin
// landing.
