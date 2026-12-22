//! The footer/header chrome family, verbatim from key_close_tests.rs
//! (the 1285 slice): footers fit their budget and always carry the
//! exit, an open contract's footer speaks the contract, header hints
//! tier and never cut a fragment.

use super::key_close_tests::form_frame_at;
use super::render::{footer_keys, header_hints};
use super::*;

#[test]
fn bottom_footers_fit_their_budget_and_always_carry_the_exit() {
    for budget in [92, 100, 150] {
        for (view, direct) in [
            (View::Screen, false),
            (View::Screen, true),
            (View::Workflows, false),
            (View::Hosts, false),
        ] {
            let (keys, exit) = footer_keys(view, direct, budget, false, false);
            assert!(
                keys.chars().count() + 3 + exit.chars().count() <= budget,
                "{budget} cols, {view:?} direct={direct}: `{keys}   {exit}` clips"
            );
            assert!(!keys.is_empty(), "a tier never vanishes: {budget} {view:?}");
            // The same tiers hold with the contract open (wave 946): the
            // footer must FIT at every budget and never promise the
            // view's exit while the detail swallows esc.
            let (dkeys, dexit) = footer_keys(view, direct, budget, true, false);
            assert!(
                dkeys.chars().count() + 3 + dexit.chars().count() <= budget,
                "{budget} cols, {view:?} direct={direct} detail: `{dkeys}   {dexit}` clips"
            );
            if view == View::Workflows {
                assert_eq!(
                    dexit, "esc back",
                    "the open contract's exit is the footer's exit: {budget} cols"
                );
            }
        }
    }
    // The wide budget earns the full glossed list.
    let (keys, _) = footer_keys(View::Screen, false, 150, false, false);
    assert!(
        keys.contains("type + ⏎ → send into the pane"),
        "150 cols keeps the full screen footer: {keys}"
    );
    // The hosts full tier names EVERY verb (wave 853): the fleet search
    // rode only the selected row's card line — the footer skipped it.
    // Wave 858: the same class one sibling later — the tree got
    // PgUp/PgDn paging (wave 803), README and help say it, the footer
    // didn't.
    let (hosts, _) = footer_keys(View::Hosts, false, 150, false, false);
    assert!(
        hosts.contains("S fleet") && hosts.contains("/ search") && hosts.contains("PgUp/PgDn page"),
        "150 cols keeps the whole hosts verb set: {hosts}"
    );
    // The exits are the contracts.
    let (k1, e1) = footer_keys(View::Screen, false, 92, false, false);
    assert_eq!(e1, "ctrl+q quit");
    assert!(
        k1.contains("ctrl+k"),
        "the 92-col screen tier keeps kill: {k1}"
    );
    let (k2, e2) = footer_keys(View::Workflows, false, 92, false, false);
    assert_eq!(e2, "esc screen");
    assert!(
        k2.contains("y approve"),
        "the 92-col board tier keeps approve: {k2}"
    );
}

/// Wave 946 (live find at 60×16): while the full-screen contract holds
/// the keyboard, the footer painted the VIEW's exit (`esc screen`) —
/// the only exit word on the narrow frame, and a lie: esc returns to
/// the board. The contract's own `esc back` rode the title tail, which
/// the 741 priority lets clip — so the narrow frame carried NO true
/// exit at all. The footer speaks the moment's surface instead: the
/// contract's real verbs, exit `esc back` — and a verb it names is one
/// the detail answers (the 890 rule: a hint only where it acts).
#[test]
fn the_open_contracts_footer_speaks_the_contract_not_the_view() {
    // Every tier ends in the contract's exit, never the view's.
    for budget in [60, 92, 150] {
        let (keys, exit) = footer_keys(View::Workflows, false, budget, true, false);
        assert_eq!(exit, "esc back", "{budget} cols: {keys}   {exit}");
        assert!(
            !keys.contains("a arm") && !keys.contains("s msg"),
            "verbs the contract does not answer stay out: {budget} `{keys}`"
        );
        assert!(
            keys.contains("y approve") && keys.contains("x cancel"),
            "the gate verbs survive every tier: {budget} `{keys}`"
        );
    }
    // The wide budget earns the contract's full verb set — the same
    // words the title carries at a width that fits them.
    let (full, _) = footer_keys(View::Workflows, false, 150, true, false);
    for verb in [
        "j/k",
        "PgUp/PgDn",
        "g/G ends",
        "←/→ slice",
        "t transcript",
        "J journal",
        "R re-arm",
    ] {
        assert!(
            full.contains(verb),
            "150 cols keeps the contract's `{verb}`: {full}"
        );
    }
    // The 60-col tier drops whole verbs, keeps the gate pair + exit.
    let (min, exit) = footer_keys(View::Workflows, false, 60, true, false);
    assert_eq!(
        (min, exit),
        ("y approve · x cancel", "esc back"),
        "the narrow tier is the moment's truth: `{min}   {exit}`"
    );
    // Without the contract the footer stays the board's own.
    let (_, view_exit) = footer_keys(View::Workflows, false, 92, false, false);
    assert_eq!(view_exit, "esc screen");
}

/// The live repro as a render pin (60×16): with the contract open the
/// frame's footer names `esc back` — and never the view's `esc screen`
/// underneath a surface that swallows it.
#[test]
fn the_frame_footer_names_the_contract_exit_while_the_detail_is_open() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    ui.view = View::Workflows;
    // No contract: the board's own exit.
    let frame = form_frame_at(&mut ui, 60, 16);
    assert!(
        frame.contains("esc screen"),
        "the bare board keeps its exit:\n{frame}"
    );
    // The contract open: the footer speaks the contract.
    ui.detail = Some(Detail::Workflow("w946".into()));
    let frame = form_frame_at(&mut ui, 60, 16);
    assert!(
        frame.contains("esc back"),
        "the open contract's exit is on the frame:\n{frame}"
    );
    assert!(
        !frame.contains("esc screen"),
        "the view's exit must not speak under the contract:\n{frame}"
    );
}

/// The typed filter's footer speaks the FREEZE (the 794 grammar, the
/// 946 precedent — the footer becomes the moment's owner's footer):
/// every board verb the idle footer promises is frozen under the
/// caret, and Esc's meaning changes from "leave the view" to "clear
/// the filter" — the exit word must say so.
#[test]
fn the_frame_footer_speaks_the_typed_filter_freeze_and_exit() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    ui.view = View::Workflows;
    let frame = form_frame_at(&mut ui, 92, 16);
    assert!(
        frame.contains("y approve"),
        "the idle footer promises the row verbs:\n{frame}"
    );
    assert!(frame.contains("esc screen"), "the idle exit:\n{frame}");
    ui.wf_filter.typing = true;
    let frame = form_frame_at(&mut ui, 92, 16);
    assert!(
        frame.contains("letters type · ↑↓ move · PgUp/PgDn page · ⏎ keep"),
        "the typing words:\n{frame}"
    );
    assert!(frame.contains("esc clear"), "the filter's exit:\n{frame}");
    for dead in ["y approve", "a arm", "⏎ details", "esc screen", "j/k ·"] {
        assert!(
            !frame.contains(dead),
            "frozen verb promised under the caret: {dead}:\n{frame}"
        );
    }
    // ⏎ releases the freeze: the idle footer and its exit return.
    ui.wf_filter.typing = false;
    let frame = form_frame_at(&mut ui, 92, 16);
    assert!(
        frame.contains("y approve") && frame.contains("esc screen"),
        "the idle footer returns after the keep:\n{frame}"
    );
}

/// The header's hints tier by the space the STATE left (wave 648):
/// a wide budget earns the full hint (with the palette on list views),
/// a narrow one drops hints whole — never a mid-hint fragment like the
/// old `…F1 help ·`.
#[test]
fn header_hints_tier_and_never_cut_a_fragment() {
    // Wide: everything fits — palette on list views, not on screen.
    assert_eq!(
        header_hints(View::Screen, 40, 150),
        "tab views · F1 help · F3 journal"
    );
    assert_eq!(
        header_hints(View::Workflows, 40, 150),
        "ctrl+k palette · tab views · F1 help · F3 journal"
    );
    // The stand's 92 cols with ~60 used: the full hint does not fit;
    // the middle tier does — whole, not clipped.
    assert_eq!(header_hints(View::Screen, 60, 92), "F1 help · F3 journal");
    // Starving: nothing paints (no fragment, no dangling `·`).
    assert_eq!(header_hints(View::Screen, 88, 92), "");
}

/// The live repro as a render pin: at 92×42 the header either carries
/// whole hints or none — the old code painted `…F1 help ·` and ate
/// `F3 journal` mid-word.
#[test]
fn the_header_paints_no_hint_fragments_at_the_stand_size() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    for view in [View::Screen, View::Workflows, View::Hosts] {
        ui.view = view;
        let frame = form_frame_at(&mut ui, 92, 42);
        let head = frame.lines().next().unwrap().trim_end();
        assert!(
            !head.ends_with('·') && !head.ends_with("help"),
            "no hint fragment at 92 cols ({view:?}): `{head}`"
        );
        assert!(
            head.contains("F1 help") || !head.contains("help"),
            "help is named whole or not at all ({view:?}): `{head}`"
        );
    }
}

/// The live repro as a render pin: at 92×42 (the stand's real size)
/// every view's footer carries its exit — the old constant lists
/// clipped them off the frame.
#[test]
fn the_bottom_footer_carries_the_exit_at_the_stand_size() {
    let (mut ui, _cap) = super::direct_mode_tests::ui_with_engine();
    ui.view = View::Screen;
    let frame = form_frame_at(&mut ui, 92, 42);
    assert!(
        frame.contains("ctrl+q quit"),
        "the screen footer carries its exit at 92 cols:\n{frame}"
    );
    ui.view = View::Workflows;
    let frame = form_frame_at(&mut ui, 92, 42);
    assert!(
        frame.contains("esc screen"),
        "the board footer carries its exit at 92 cols:\n{frame}"
    );
    ui.view = View::Hosts;
    let frame = form_frame_at(&mut ui, 92, 42);
    assert!(
        frame.contains("esc screen"),
        "the fleet footer carries its exit at 92 cols:\n{frame}"
    );
}
