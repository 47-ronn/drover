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

// === the chord-truth sweep (wave 1343) =====================================

/// The chords the console routes, each held against its routing arm — an
/// `include_str!` fragment that must exist (the 998 scan pattern), so the
/// registry cannot drift: a moved or renamed arm turns this red and asks
/// to be re-pointed. Every `ctrl+X` / `F<n>` token a console mouth (HELP,
/// footers, hints) names must be in here; a token with no entry is a lie
/// on that surface (the 648 fragment law: a key named whose action is not
/// there lies twice — the DIRECT footer sold `ctrl+p start · ctrl+k kill ·
/// PgUp/PgDn scroll · ⏎ send` while direct_key forwarded every one of
/// them to the agent).
const ROUTED_CHORDS: &[(&str, &[&str])] = &[
    // The global chords (ui.rs handle_key).
    ("ctrl+q", &["KeyCode::Char('q') if ctrl"]),
    // ctrl+c quits — in direct mode the byte goes to the pane (^C), the
    // fold the keys.rs law keeps.
    ("ctrl+c", &["KeyCode::Char('c') if ctrl"]),
    ("ctrl+k", &["KeyCode::Char('k') if ctrl"]), // palette [2]/[3] · kill [1]
    ("ctrl+p", &["KeyCode::Char('p') if ctrl"]), // start pane
    ("ctrl+t", &["KeyCode::Char('t') if ctrl"]), // direct toggle
    ("ctrl+g", &["KeyCode::Char('g') if ctrl"]), // fleet navigator
    ("ctrl+n", &["KeyCode::Char('n') if ctrl"]), // announce's last mile
    ("ctrl+o", &["KeyCode::Char('o') if ctrl"]), // jump back
    ("ctrl+v", &["KeyCode::Char('v') if ctrl"]), // paste the held yank
    ("ctrl+y", &["KeyCode::Char('y') if ctrl"]), // copy mode (the F2 twin)
    ("ctrl+j", &["KeyCode::Char('j') if ctrl"]), // forms: the multi-line prompt
    // The sent history's reverse search (the compose line, [1] screen):
    // the arm opens the search; the open search's older-match walk is the
    // same chord (screen_search_key).
    ("ctrl+r", &["KeyCode::Char('r') if ctrl"]),
    // The compose editor's grouped arm holds a/e/u/w/d (ui.rs): with text
    // in the line they edit; on the empty line u/d/e scroll and snap.
    ("ctrl+a", &["matches!(c, 'a' | 'e' | 'u' | 'w' | 'd')"]),
    (
        "ctrl+e",
        &[
            "KeyCode::Char('e') if ctrl",
            "matches!(c, 'a' | 'e' | 'u' | 'w' | 'd')",
        ],
    ),
    (
        "ctrl+u",
        &[
            "KeyCode::Char('u') if ctrl",
            "matches!(c, 'a' | 'e' | 'u' | 'w' | 'd')",
        ],
    ),
    ("ctrl+w", &["matches!(c, 'a' | 'e' | 'u' | 'w' | 'd')"]),
    (
        "ctrl+d",
        &[
            "KeyCode::Char('d') if ctrl",
            "matches!(c, 'a' | 'e' | 'u' | 'w' | 'd')",
        ],
    ),
    ("ctrl+b", &["matches!(c, 'b' | 'f')"]), // half page · editor word step
    ("ctrl+f", &["matches!(c, 'b' | 'f')"]),
    // Direct mode's fold: Enter ignores its modifier (the byte is 0x0d).
    ("ctrl+enter", &["KeyCode::Enter => Send::Key"]),
    ("f1", &["KeyCode::F(1)"]),
    ("f2", &["KeyCode::F(2)"]),
    ("f3", &["KeyCode::F(3)"]),
    ("f4", &["KeyCode::F(4)"]),
    // Direct mode forwards the F-keys (the byte-decides law, keys.rs).
    ("f5", &["KeyCode::F(n)"]),
];

/// Chords the routing answers that no mouth teaches, each with the reason
/// it stays silent (the deliberate-discoverability trade). Empty today:
/// every routed ctrl-chord is named by HELP, a footer, a hint or the
/// palette — the 997 class ("a verb nobody at the console could discover")
/// closed in both directions.
const DELIBERATE_SILENCE: &[(&str, &str)] = &[];

fn routed_source() -> String {
    let mut s = String::new();
    s.push_str(include_str!("../ui.rs"));
    s.push_str(include_str!("../forms.rs"));
    s.push_str(include_str!("../keys.rs"));
    s
}

/// The ctrl-letters the routing answers, read out of the match arms of the
/// routing source: `KeyCode::Char('x') if ctrl …` (with whatever extra
/// guards) and the grouped `matches!(c, 'a' | 'e' | …)` arms. Arm-shaped
/// sites only — a `code == KeyCode::Char('c')` comparison and the tests'
/// `KeyEvent::new(...)` fixtures are not arms. keys.rs's generic `F(n)`
/// forward is the direct mode's catch-all (every F-key is the agent's
/// there), not a chord to teach.
fn routed_ctrl_letters(src: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = src;
    while let Some(pos) = rest.find("KeyCode::Char('") {
        let after = &rest[pos + "KeyCode::Char('".len()..];
        let mut it = after.chars();
        if let (Some(c), Some('\'')) = (it.next(), it.next()) {
            if c.is_ascii_alphanumeric() && after[2..].starts_with(") if ctrl") {
                let key = format!("ctrl+{}", c.to_ascii_lowercase());
                if !out.contains(&key) {
                    out.push(key);
                }
            }
        }
        rest = &rest[pos + 1..];
    }
    // The grouped arms: `matches!(c, 'a' | 'e' | …)` — collect the quoted
    // letters inside the parens (the binding name `c` keeps unrelated
    // matches!() calls out).
    let mut rest = src;
    while let Some(pos) = rest.find("matches!(c,") {
        let after = &rest[pos + "matches!(c,".len()..];
        if let Some(end) = after.find(')') {
            let group = &after[..end];
            let mut it = group.chars().peekable();
            while let Some(c) = it.next() {
                if c == '\'' {
                    if let Some(l) = it.next() {
                        if l.is_ascii_alphanumeric() {
                            let key = format!("ctrl+{}", l.to_ascii_lowercase());
                            if !out.contains(&key) {
                                out.push(key);
                            }
                        }
                    }
                }
            }
        }
        rest = &rest[pos + 1..];
    }
    out.sort();
    out.dedup();
    out
}

/// The registry's taught single-letter chords (the enter fold and the
/// F-keys ride other legs).
fn taught_ctrl_letters() -> Vec<String> {
    let mut out: Vec<String> = ROUTED_CHORDS
        .iter()
        .filter_map(|(c, _)| {
            c.strip_prefix("ctrl+")
                .filter(|rest| {
                    rest.len() == 1 && rest.chars().next().unwrap().is_ascii_alphabetic()
                })
                .map(|_| c.to_string())
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

/// The routed chords no mouth teaches (the 997 class): the routing's own
/// arms minus the registry, minus the deliberate silences.
fn untaught_chords(src: &str) -> Vec<String> {
    routed_ctrl_letters(src)
        .into_iter()
        .filter(|c| {
            !taught_ctrl_letters().contains(c) && !DELIBERATE_SILENCE.iter().any(|(s, _)| s == c)
        })
        .collect()
}

/// The chord tokens a surface names: `ctrl+<one ascii char>` (or the word
/// `ctrl+Enter`) and `F<digit>`, lowercased. Char-safe (the 738 law —
/// byte slices broke on multibyte). A boundary after the one char keeps
/// prose out: the layout law's phrase "ctrl+letter" is words, not a
/// chord; a second digit keeps "F12" from reading as f1.
fn chord_tokens(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        // ctrl+… — case as the surfaces write it (always lowercase here).
        if chars[i..].starts_with(&['c', 't', 'r', 'l', '+']) {
            let rest = &chars[i + 5..];
            if let Some((tok_len, tok)) = ctrl_token(rest) {
                out.push(tok);
                i += 5 + tok_len;
                continue;
            }
        }
        // F<digit> — the left char must be a boundary, the right one not a
        // digit (C-F5 reads as f5, "F1/F3" reads as f1 and f3).
        if (chars[i] == 'F' || chars[i] == 'f')
            && i + 1 < chars.len()
            && chars[i + 1].is_ascii_digit()
            && (i == 0 || !chars[i - 1].is_ascii_alphanumeric())
            && (i + 2 >= chars.len() || !chars[i + 2].is_ascii_digit())
        {
            out.push(format!("f{}", chars[i + 1]));
            i += 2;
            continue;
        }
        i += 1;
    }
    out
}

/// One token after `ctrl+`: the word `enter` (any case, boundary after) or
/// one ascii alphanumeric char with a non-alnum boundary behind it. A
/// Cyrillic char rides the PRODUCT's own latinizer (layout.rs) — the
/// README's law examples (`ctrl+с` quits, `ctrl+л` opens the palette,
/// `ctrl+п` navigates) must land on routed chords, and the guard and the
/// console agree by construction: the same table maps the key when the
/// operator types it.
fn ctrl_token(rest: &[char]) -> Option<(usize, String)> {
    if rest.is_empty() {
        return None;
    }
    let word: String = rest.iter().take(5).collect::<String>().to_lowercase();
    if word == "enter" && (rest.len() == 5 || !rest[5].is_alphanumeric()) {
        return Some((5, "ctrl+enter".to_string()));
    }
    let c = rest[0];
    let boundary = rest.len() == 1 || !rest[1].is_alphanumeric();
    if c.is_ascii_alphanumeric() && boundary {
        return Some((1, format!("ctrl+{}", c.to_ascii_lowercase())));
    }
    if boundary {
        let mapped =
            crate::layout::latinize_ctrl(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
        if let KeyCode::Char(base) = mapped.code {
            if base != c {
                return Some((1, format!("ctrl+{}", base.to_ascii_lowercase())));
            }
        }
    }
    None
}

/// The tokens of `text` that no routing arm answers: not in the registry,
/// or in it with a fragment the routing source no longer contains.
fn unrouted_chords(text: &str, src: &str) -> Vec<String> {
    chord_tokens(text)
        .into_iter()
        .filter(|tok| {
            !ROUTED_CHORDS
                .iter()
                .find(|(c, _)| c == tok)
                .map(|(_, frags)| frags.iter().any(|f| src.contains(f)))
                .unwrap_or(false)
        })
        .collect()
}

/// Every console mouth's words: HELP, every footer tier of every
/// view/mode/state (the union over budgets covers full, compact and min),
/// the header's elastic hints, the input row's compose and direct hints.
fn chord_surface_texts() -> Vec<String> {
    let mut out = vec![crate::help::HELP.to_string()];
    for budget in [40, 60, 92, 150] {
        for view in [View::Screen, View::Workflows, View::Hosts] {
            for direct in [false, true] {
                for detail in [false, true] {
                    for typing in [false, true] {
                        let (keys, exit) = footer_keys(view, direct, budget, detail, typing);
                        out.push(keys.to_string());
                        out.push(exit.to_string());
                    }
                }
            }
        }
    }
    for view in [View::Screen, View::Workflows, View::Hosts] {
        out.push(header_hints(view, 0, 150).to_string());
    }
    out.push(crate::screen::compose_hint(0, false, false, 200));
    out.push(crate::screen::compose_hint(0, true, true, 200));
    out.push(crate::screen::compose_hint(40, false, false, 200));
    out.push(crate::screen::direct_hint(200));
    // The palette's hints render on every row (1186) — they are mouths too.
    for cmds in [crate::palette::workflow_cmds(), crate::palette::host_cmds()] {
        for c in cmds {
            out.push(c.hint.to_string());
        }
    }
    out
}

/// Wave 1344: the README is the mouth the operator reads BEFORE the console
/// exists — its chord tokens (the key table, the direct-mode bytes, the
/// Russian-layout law's examples) answer to the same routing. The Cyrillic
/// chords ride the product's own latinizer, so a law example that named an
/// unrouted key would be flagged exactly as an operator would feel it.
#[test]
fn every_chord_the_readme_names_is_routed() {
    let src = routed_source();
    let readme = include_str!("../../../../README.md");
    let lies = unrouted_chords(readme, &src);
    assert!(
        lies.is_empty(),
        "the README names {lies:?} and no routing arm answers it"
    );
}

/// Wave 1343: every chord a console mouth names is a chord the routing
/// answers — HELP (F1), the bottom footers, the header hints, the input
/// row's hints. The registry's own arms are verified against the routing
/// source first, so the guard cannot go green on a drifted registry.
#[test]
fn every_chord_a_console_mouth_names_is_routed() {
    let src = routed_source();
    for (chord, frags) in ROUTED_CHORDS {
        assert!(
            frags.iter().any(|f| src.contains(f)),
            "the registry's `{chord}` arm is gone from the routing — re-point the guard"
        );
    }
    for text in chord_surface_texts() {
        let lies = unrouted_chords(&text, &src);
        assert!(
            lies.is_empty(),
            "the surface names {lies:?} and no routing arm answers it: {text:?}"
        );
    }
}

/// The sweep bites: a chord nobody routes is flagged with its own name,
/// while the layout law's prose ("ctrl+letter") and the tmux names inside
/// a forwarded chord ("C-F5") stay out. The Cyrillic law rides the same
/// table the console uses: the README's examples land on routed chords,
/// and a Cyrillic chord mapping to an unrouted key (`ctrl+ы` → ctrl+s)
/// is the lie the sweep flags.
#[test]
fn the_chord_sweep_bites_on_a_lie_and_spares_the_prose() {
    let src = routed_source();
    assert_eq!(
        unrouted_chords("the way out: ctrl+z undoes it", &src),
        vec!["ctrl+z".to_string()],
        "a chord no arm answers is the lie the sweep exists for"
    );
    assert!(
        unrouted_chords(
            "a Russian layout's ctrl+letter arrives as the Latin key",
            &src
        )
        .is_empty(),
        "the layout law's phrase is prose, not a chord"
    );
    assert!(
        unrouted_chords("C-F5 forwards — ctrl+Enter folds", &src).is_empty(),
        "forwarded and folded chords are routed"
    );
    assert!(
        unrouted_chords(
            "`ctrl+с` quits, `ctrl+л` opens the palette, `ctrl+п` navigates",
            &src
        )
        .is_empty(),
        "the law's examples land on routed chords through the latinizer"
    );
    assert_eq!(
        unrouted_chords("`ctrl+ы` does the thing", &src),
        vec!["ctrl+s".to_string()],
        "a Cyrillic chord whose physical key routes nowhere is a lie"
    );
    assert!(
        unrouted_chords("a Cyrillic word after ctrl+ клавиша stays prose", &src).is_empty(),
        "the boundary keeps Cyrillic WORDS out (only one-char chords tokenize)"
    );
}

/// Wave 1345 — the registry is sound in BOTH directions. The 1343 sweep
/// holds mouths ⊆ routing; this leg holds routing ⊆ mouths (or ⊆ the
/// deliberate silences): a chord the routing answers that no mouth names
/// is the 997 class — `r` forced ticks for weeks while the README carried
/// it and no console surface could discover it. A new routed chord turns
/// this red and asks for a mouth (HELP, a footer, a hint, the palette) or
/// a conscious entry in DELIBERATE_SILENCE.
#[test]
fn every_ctrl_chord_the_routing_answers_is_taught_or_deliberately_silent() {
    let src = routed_source();
    let untaught = untaught_chords(&src);
    assert!(
        untaught.is_empty(),
        "the routing answers {untaught:?} and no console mouth names it — teach a surface or allowlist it (the 997 class)"
    );
    // The extractor reads both arm shapes on a synthetic source.
    let synthetic = "match code {\n \
        KeyCode::Char('z') if ctrl && extra => run(),\n \
        KeyCode::Char('w') if ctrl => run(),\n \
        KeyCode::Char(c) if ctrl && matches!(c, 'i' | 'x') => run(),\n \
        let also = code == KeyCode::Char('c') && !direct; // not an arm\n \
        KeyEvent::new(KeyCode::Char('q'), CONTROL) // a fixture, not an arm\n \
    }";
    let read = routed_ctrl_letters(synthetic);
    assert!(read.contains(&"ctrl+z".to_string()), "{read:?}");
    assert!(read.contains(&"ctrl+w".to_string()), "{read:?}");
    assert!(read.contains(&"ctrl+i".to_string()), "{read:?}");
    assert!(read.contains(&"ctrl+x".to_string()), "{read:?}");
    assert!(
        !read.contains(&"ctrl+c".to_string()),
        "a `code ==` comparison is not a routing arm: {read:?}"
    );
    assert!(
        !read.contains(&"ctrl+q".to_string()),
        "a KeyEvent fixture is not a routing arm: {read:?}"
    );
    // The flagging leg bites: on a routing that answers ctrl+z/i/x (no
    // mouth teaches those, no silence allows them) the untaught list names
    // them — while ctrl+w stays out (the registry teaches it).
    assert_eq!(
        untaught_chords(synthetic),
        vec!["ctrl+i".to_string(), "ctrl+x".to_string(), "ctrl+z".to_string()],
        "routed-but-untaught chords are the 997 class — flagged with their names; taught chords stay out"
    );
}

/// The palette's hint names ONE command's key: two commands advertising
/// the same hint would make the row's word ambiguous — the 1344
/// consistency, per-catalog uniqueness.
#[test]
fn every_palettes_hint_is_its_commands_alone() {
    for cmds in [crate::palette::workflow_cmds(), crate::palette::host_cmds()] {
        let mut seen: Vec<&str> = Vec::new();
        for c in &cmds {
            assert!(
                !seen.contains(&c.hint),
                "two commands share the hint `{}` — the row's word is ambiguous: {c:?}",
                c.hint
            );
            seen.push(c.hint);
        }
    }
}

/// The DIRECT footer speaks direct mode's own verbs (the 946 law over the
/// direct tier): the way out rides every tier, and not one compose verb
/// (⏎ send · ctrl+p start · ctrl+k kill · PgUp/PgDn scroll) — keys that
/// go to the agent while the footer is on screen — survives the fix.
#[test]
fn the_direct_footer_sells_only_the_verbs_direct_mode_answers() {
    for budget in [40, 60, 92, 150] {
        let (keys, exit) = footer_keys(View::Screen, true, budget, false, false);
        assert!(
            keys.contains("ctrl+t"),
            "the way out survives every tier: {budget} `{keys}`"
        );
        assert_eq!(exit, "ctrl+q quit", "{budget} cols");
        for lie in ["ctrl+p", "ctrl+k", "⏎ send", "PgUp/PgDn", "type + ⏎"] {
            assert!(
                !keys.contains(lie),
                "a compose verb direct mode does not answer — the 946 law: {budget} `{keys}`"
            );
        }
    }
    let (full, _) = footer_keys(View::Screen, true, 150, false, false);
    assert!(
        full.contains("keys+mouse go to the agent"),
        "the wide tier keeps the direct gloss — one mouth with direct_hint: {full}"
    );
}
