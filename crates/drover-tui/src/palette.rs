//! Command palette (P2 #5) — a discoverable, context-aware menu of the
//! management views' commands.
//!
//! The herdr `global_menu` lesson: a menu item maps to a keybind, and
//! "running" it just dispatches that binding. Here every palette item maps to
//! the SAME key the view handler already implements, so selecting an item is
//! re-routing that key through `handle_key` — the palette surfaces commands,
//! it never reimplements them.
//!
//! Scope decision (documented, wave 6): the palette opens with `ctrl+k` only
//! in the **Workflows** and **Hosts** views. In the **Screen** view `ctrl+k`
//! already means *kill pane* — and the screen view is the agent's own
//! terminal, not a place for a command menu (the "terminal is the product"
//! model). The palette serves the management views where the many-letters
//! problem exists. The opener toggles (wave 892, the 891 family rule):
//! `ctrl+k` again closes — the plain letters inside stay the editor's.
//! shortcuts (`a/s/x/t/y`, `d/m/K//S`) are easy to forget — and it must name
//! EVERY view verb (wave 853: the fleet search `S`, the inbox `M`, the board
//! filter `/` and the view jumps drifted out of the lists the handlers grew).

use crate::board::Board;
use crate::ui::{shorten, Modal, Ui, PAL};
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};

/// One discoverable action in the palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cmd {
    /// Human label — shown to the user and matched by the filter.
    pub label: &'static str,
    /// Short key hint rendered on the right edge.
    pub hint: &'static str,
    /// The key that runs this action once routed through the view handler.
    pub key: KeyEvent,
}

fn k(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

/// Commands offered on the workflows board (master/detail view).
pub fn workflow_cmds() -> Vec<Cmd> {
    vec![
        Cmd {
            label: "arm workflow",
            hint: "a",
            key: k(KeyCode::Char('a')),
        },
        Cmd {
            label: "re-arm ended workflow",
            hint: "R",
            key: k(KeyCode::Char('R')),
        },
        Cmd {
            label: "inbox — messages and replies",
            hint: "M",
            key: k(KeyCode::Char('M')),
        },
        // The label carries the FOOTER's word: the view says `s msg`, so
        // an operator typing "msg" must find it (the wave-76 live find —
        // "send message" had no substring relation to "msg").
        Cmd {
            label: "send msg (message to an agent)",
            hint: "s",
            key: k(KeyCode::Char('s')),
        },
        Cmd {
            label: "cancel workflow",
            hint: "x",
            key: k(KeyCode::Char('x')),
        },
        // The board's broom (compozy's archived-cleanup parity): the sweep
        // is a discovery-shaped verb — an operator who never read F1 asks
        // the palette "clear" and finds it. It rides the slot the help row
        // yielded (the 878 rule): the header names `F1 help` on EVERY
        // frame, the broom is named nowhere else but here and F1.
        Cmd {
            label: "clear ended workflows",
            hint: "c",
            key: k(KeyCode::Char('c')),
        },
        Cmd {
            label: "filter the board",
            hint: "/",
            key: k(KeyCode::Char('/')),
        },
        Cmd {
            label: "task transcript",
            hint: "t",
            key: k(KeyCode::Char('t')),
        },
        Cmd {
            label: "jump to next needs-you",
            hint: "n",
            key: k(KeyCode::Char('n')),
        },
        Cmd {
            label: "approve / continue",
            hint: "y",
            key: k(KeyCode::Char('y')),
        },
        // The board's own footer names `⏎ details` on every frame — the
        // palette spends its one-screen budget on the J door instead (the
        // 878 rule: a verb the footer carries every frame yields its slot).
        Cmd {
            label: "this workflow's journal",
            hint: "J",
            key: k(KeyCode::Char('J')),
        },
        // The row's bench door (wave 1030): the dst agent runs the
        // follow-up — `o` opens ITS screen (the product's main surface).
        // "screen" finds the view jump (digit 1 — the CURRENT selection);
        // this one is row-led, like `s msg`.
        Cmd {
            label: "open the row's agent screen",
            hint: "o",
            key: k(KeyCode::Char('o')),
        },
        // The jump family rides BOTH management views' palettes (the
        // tree's has kept `jump to screen` since 853; the board lost it
        // in 878's slot economy and the operator's ctrl+k "screen" was
        // answered `no commands match` — the live find of wave 985).
        // The footer's `esc screen` stays the KEYBOARD exit; the palette
        // is the discovery surface, and one more row still fits the
        // one-screen budget at the standard 150×44.
        Cmd {
            label: "jump to hosts",
            hint: "3",
            key: k(KeyCode::Char('3')),
        },
        Cmd {
            label: "jump to screen",
            hint: "1",
            key: k(KeyCode::Char('1')),
        },
        crate::palette::navigator_cmd(),
        // The engine nudge rides BOTH catalogs (the verb is global on the
        // management views) — an asymmetric catalog is the 985 hole class.
        crate::palette::force_tick_cmd(),
        // The board's `help` row YIELDED its slot to the broom (the 878
        // rule): the header names `F1 help` on every frame — the verb that
        // is always hinted does not spend the one-screen budget. The hosts
        // catalog keeps its help row (its budget has room).
    ]
}

/// Commands offered on the fleet tree (hosts view).
pub fn host_cmds() -> Vec<Cmd> {
    vec![
        Cmd {
            label: "rescan host",
            hint: "d",
            key: k(KeyCode::Char('d')),
        },
        Cmd {
            label: "host diagnostics",
            hint: "D",
            key: k(KeyCode::Char('D')),
        },
        Cmd {
            label: "edit model",
            hint: "m",
            key: k(KeyCode::Char('m')),
        },
        Cmd {
            label: "edit provider key",
            hint: "K",
            key: k(KeyCode::Char('K')),
        },
        Cmd {
            label: "search dialogs",
            hint: "/",
            key: k(KeyCode::Char('/')),
        },
        Cmd {
            label: "search the whole fleet",
            hint: "S",
            key: k(KeyCode::Char('S')),
        },
        Cmd {
            label: "inbox — messages and replies",
            hint: "M",
            key: k(KeyCode::Char('M')),
        },
        Cmd {
            label: "open dialogs",
            hint: "enter",
            key: k(KeyCode::Enter),
        },
        Cmd {
            label: "jump to workflows",
            hint: "2",
            key: k(KeyCode::Char('2')),
        },
        Cmd {
            label: "jump to screen",
            hint: "1",
            key: k(KeyCode::Char('1')),
        },
        crate::palette::navigator_cmd(),
        // The engine nudge rides BOTH catalogs (the verb is global on the
        // management views) — an asymmetric catalog is the 985 hole class.
        crate::palette::force_tick_cmd(),
        Cmd {
            label: "help",
            hint: "?",
            key: k(KeyCode::Char('?')),
        },
    ]
}

/// The engine nudge, both list views (`r` in handle_key — global on the
/// management views, gated while a filter is typing): the tick wakes and
/// re-judges now. Plumbing with a word — the README's quick-ref carried
/// it, the console surfaces (HELP, palette) said nothing (wave 997 find:
/// an operator who read the README had a verb nobody at the console
/// could discover).
pub(crate) fn force_tick_cmd() -> Cmd {
    Cmd {
        label: "force a tick",
        hint: "r",
        key: k(KeyCode::Char('r')),
    }
}

/// The fleet navigator's door, both list views (the jump family: ctrl+g
/// opens the type-to-filter jump over every agent and pane; the re-route
/// rides handle_key's global chord).
pub(crate) fn navigator_cmd() -> Cmd {
    Cmd {
        label: "fleet navigator (jump to pane)",
        hint: "ctrl+g",
        key: KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL),
    }
}

/// Commands for a view (`View` lives in ui.rs; we match by a bool here to
/// keep this layer free of UI wiring and easy to test).
pub fn cmds_for(is_workflows: bool) -> Vec<Cmd> {
    if is_workflows {
        workflow_cmds()
    } else {
        host_cmds()
    }
}

/// Most rows the palette shows at once (BACKLOG limit: "не больше 12 на
/// экран" — the wave-6 volume). Wave 985 raised the BOARD catalog to 13
/// (the jump family rides both management views) and the cap with it: the
/// discovery purpose (853: every verb findable by its own word) outranks
/// the birth budget, 13 rows + chrome still fit the standard 150×44 with
/// room, and a smaller terminal already paints fewer rows through the
/// content clamp and the sliding window (942) — the cap never governed
/// those. Wave 1030 raised it to 15 the same way: the bench door (`o`,
/// the row's agent screen) is a view verb, so the 853 rule puts it in the
/// catalog — and the cap follows the honest content (997), the popup
/// (19 rows at the standard size) has the room, and the 644 sliding
/// window covers whatever does not fit.
pub const PAL_PAGE: usize = 16;

/// Filter commands by a case-insensitive substring of label or hint.
/// An empty query shows everything. The result is clamped to `PAL_PAGE`.
pub fn cmd_filter(cmds: &[Cmd], query: &str) -> Vec<Cmd> {
    let q = query.to_ascii_lowercase();
    if q.is_empty() {
        return cmds.iter().take(PAL_PAGE).cloned().collect();
    }
    cmds.iter()
        .filter(|c| {
            c.label.to_ascii_lowercase().contains(&q) || c.hint.to_ascii_lowercase().contains(&q)
        })
        .take(PAL_PAGE)
        .cloned()
        .collect()
}

/// Clamp a palette cursor to the filtered result length (guards the render
/// and the Enter-dispatch against an out-of-range index after filtering).
pub fn clamp_cursor(cursor: usize, n: usize) -> usize {
    if n == 0 {
        0
    } else {
        cursor.min(n - 1)
    }
}

/// The list window's top row: the fold FOLLOWS the cursor. Stateless (the
/// `viewport_slice` pattern, wave 931): the window is `[top, top + body_h)`
/// with the cursor inside, clamped to the list — inert (`top = 0`) whenever
/// the body paints every filtered row, which is the case at the standard
/// size and whenever a filter narrows the list.
///
/// The 141/869 family closed everywhere but here: the palette's fold was a
/// STATIC top-0 window, and at the dogfood narrow geometry (60×16 → body 14
/// → popup 14 → inner 12 → `body_h` 10) the board's 12 commands painted 10
/// while ↓ walked the cursor onto rows 10–11 that were NEVER painted — no
/// highlight anywhere, ⏎ ran an invisible command (the "blind Enter" the
/// 644 motivation names; `popup_height` only shrank the popup, it never
/// moved the window). The forms carry their window around the focus
/// (`form_window`), the pickers page by the painted rows, the journal and
/// the inbox use `window_start` — the palette keeps up now.
pub fn window_top(cursor: usize, body_h: usize, n: usize) -> usize {
    if n == 0 || body_h == 0 {
        return 0;
    }
    let body_h = body_h.min(n);
    if cursor < body_h {
        0
    } else {
        (cursor + 1 - body_h).min(n - body_h)
    }
}

/// The footer hint — the palette's longest fixed row and the content side
/// of the width floor (`popup_width`). The hands it sells are the hands
/// that act (the 884/890 rule — the journal's typed footer dropped its
/// j/k words in 884, and the palette's static hint was the family's last
/// member, live find, wave 1017: `j` typed `j▕ 2 of 11` under a hint that
/// promised `j/k pick`): plain letters TYPE into the filter (the palette's
/// point — every printable narrows the list), so the pick hands are the
/// ARROWS alone.
pub const HINT: &str = "type to filter · ↑↓ pick · ⏎ run · esc close";

/// The popup's width: the elastic 44% is only the FLOOR — never narrower
/// than its own longest fixed row. Wave 645 (live find at 100×26): the
/// percent width cut the hint mid-phrase (`…⏎ run · esc`, `close` gone) —
/// the wave-642 lesson on the width axis.
pub fn popup_width(area_w: u16) -> u16 {
    let elastic = (u32::from(area_w) * 44 / 100).max(6) as u16;
    let content = (HINT.chars().count() as u16).saturating_add(2); // + borders
    elastic.max(content).min(area_w)
}

/// The popup's own height from the content it will paint: query line + up to
/// [`PAL_PAGE`] items + the footer hint, plus the border. Wave 644 (the 642
/// lesson, last straggler): the palette sat in the percent bucket
/// (`centered(44, 50)`), which left ~8 dead rows under the hint at the
/// STANDARD 150×44 — and on a short terminal `j` could move the cursor onto
/// items the fold had clipped (blind Enter). Clamped to the area; an empty
/// filter still shows the query and the hint.
pub fn popup_height(n_filtered: usize, area_h: u16) -> u16 {
    (n_filtered.min(PAL_PAGE) as u16 + 4).min(area_h)
}

/// The palette modal's keys — the interactive layer over the pure
/// filtering: type-to-filter (a typed char NARROWS the list, it is not
/// dispatched as a shortcut), backspace, ↑↓/j/k, and ⏎ running the
/// highlighted command by re-routing its key through the view handler
/// (that is what makes the palette discoverability-only). Esc closes.
///
/// Wave 795 (the 792/793/794 class): the query is a REAL editor. The old
/// catch-all arm CLOSED the palette on ←/→, Home/End, Delete and the
/// ctrl-chords — a typo could not be fixed, the arrow killed the menu
/// mid-word. Those keys edit the query now; Esc keeps its own arm and
/// closes ALWAYS (the invariant).
pub(crate) fn palette_key(
    ui: &mut Ui,
    board: &Board,
    items: Vec<Cmd>,
    mut query: crate::text_editor::TextEditor,
    mut cursor: usize,
    key: &KeyEvent,
) -> Result<()> {
    let filtered = cmd_filter(&items, query.as_str());
    let n = filtered.len();
    cursor = clamp_cursor(cursor, n);
    // Re-open (write the mutated state back) after filter/nav edits.
    let reopen = |ui: &mut Ui, items: Vec<Cmd>, query, cursor: usize| {
        ui.modal = Some(Modal::Palette {
            items,
            query,
            cursor,
        });
    };

    match key.code {
        // Esc FIRST and alone: the palette closes on esc ALWAYS (the
        // invariant) — the editor arm below must never swallow it.
        KeyCode::Esc => {
            ui.modal = None;
            Ok(())
        }
        // The opener toggles (the 891 family rule: F3 closes the journal,
        // F1/F4 close theirs on any key). ctrl+k again closes its own
        // palette — the `Up | 'k'` arm below was catching the CHORD
        // unmodified, so the repeat moved the cursor (or no-opped at the
        // top) while the operator meant "close" (the 890-F3 class, dead
        // opener). The close arm RETURNS. The plain letter keeps its
        // verb — only the CHORD toggles.
        KeyCode::Char('k') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            ui.modal = None;
            Ok(())
        }
        // Type-to-filter (the palette's point — the typed char filters
        // a list, it is NOT dispatched as a shortcut).
        KeyCode::Char(_) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            query.handle_key(key);
            reopen(ui, items, query, 0);
            Ok(())
        }
        KeyCode::Backspace => {
            query.handle_key(key);
            reopen(ui, items, query, cursor);
            Ok(())
        }
        KeyCode::Down => {
            // The ARROWS navigate; the letters j/k do not — the type arm
            // above owns every plain char (the palette's point, wave 6;
            // the dead letter-parts of these arms were cut in 892 after
            // the live run showed `k` typing).
            reopen(ui, items, query, (cursor + 1).min(n.saturating_sub(1)));
            Ok(())
        }
        KeyCode::Up => {
            reopen(ui, items, query, cursor.saturating_sub(1));
            Ok(())
        }
        KeyCode::Enter => {
            // Run the highlighted command: clear the palette and
            // re-route its key through the view handler. That (not a
            // private reimplementation) is what makes the palette
            // discoverability-only.
            ui.modal = None;
            if let Some(cmd) = filtered.get(cursor).cloned() {
                crate::ui::handle_key(ui, board, cmd.key)
            } else {
                Ok(())
            }
        }
        // The editor arm (wave 795): ←/→ move the caret, ctrl+←/→ step
        // words, Home/End jump, Delete deletes forward, ctrl-chords
        // (a/e/u/w/d/y — ctrl+k left this list in wave 892: the chord is
        // the palette's OPENER and toggles above). The old catch-all
        // CLOSED the
        // palette on every one of them.
        _ => {
            if query.handle_key(key) {
                let n = cmd_filter(&items, query.as_str()).len();
                reopen(ui, items, query, clamp_cursor(cursor, n));
            } else {
                // A genuinely foreign key: close, as the catch-always
                // always did (esc is handled above, on its own arm).
                ui.modal = None;
            }
            Ok(())
        }
    }
}

// === the modal's own renderer (the wave-147 mirror) =======================

/// Render the command palette (P2 #5): a query line, then the filtered
/// commands with the selected one highlighted and its key hint right-aligned.
pub(crate) fn render_palette(
    f: &mut ratatui::Frame,
    area: Rect,
    items: &[Cmd],
    query: &crate::text_editor::TextEditor,
    cursor: &mut usize,
) {
    let filtered = cmd_filter(items, query.as_str());
    let n = filtered.len();
    *cursor = clamp_cursor(*cursor, n);

    let inner_h = area.height.saturating_sub(2) as usize;
    // The row-width budget (BACKLOG #56, the 1110 sweep find): the hint
    // rides WHOLE or stays silent — never a cut `enter` → `ente` (the
    // 741/1172 law at row scale). " ▸ "/"   " + label + gap + hint must
    // hold the inner columns together.
    let inner_w = area.width.saturating_sub(2) as usize;
    // The popup is sized from the content (`popup_height` — wave 644), so
    // paint every filtered item it was sized for; a clamped SHORT terminal
    // keeps the query and the hint visible first and folds the tail of the
    // list — and the fold RIDES THE CURSOR (`window_top`, the 141/869
    // family): a static top-0 window left the ↓-walked cursor on rows that
    // were never painted (blind ⏎).
    let body_h = n.min(PAL_PAGE).min(inner_h.saturating_sub(2)).max(1);
    let top = window_top(*cursor, body_h, n);
    let mut rows: Vec<Line> = Vec::with_capacity(body_h + 3);
    // The query line (wave 795 — the family renderer, `filter_line`): the
    // caret rides ITS position (the palette is always typing — every
    // printable feeds it), the counter keeps its columns however long the
    // query grows (the old glue-the-glyph-to-the-end render is gone).
    rows.push(Line::from(crate::filter_line::filter_line_spans(
        " ",
        query,
        &format!("  {n} of {}", cmd_filter(items, "").len()),
        area.width.saturating_sub(2),
        true,
    )));
    for (i, cmd) in filtered.iter().enumerate().skip(top).take(body_h) {
        let hint = shorten(cmd.hint, 8);
        let fits = 3 + cmd.label.chars().count() + 2 + hint.chars().count() <= inner_w;
        if i == *cursor {
            let mut spans = vec![
                Span::styled(" ▸ ", Style::new().fg(PAL.accent)),
                Span::styled(cmd.label, Style::new().fg(PAL.accent).bold()),
            ];
            if fits {
                spans.push(Span::raw(" ".repeat(2)));
                spans.push(Span::styled(hint, Style::new().fg(PAL.subtext)));
            }
            rows.push(Line::from(spans));
        } else {
            let mut spans = vec![Span::styled(
                format!("   {}", cmd.label),
                Style::new().fg(PAL.text),
            )];
            // BACKLOG #56 (the 1110 sweep find): the hint rides EVERY row —
            // the palette is the discoverability layer, and a key the
            // operator must walk the cursor onto to learn wastes the walk
            // (README: "each item = the same key as the view's handler").
            // Same grammar as the cursor row (gap + `shorten` 8), dim: the
            // accent stays the selection's voice, the hint is furniture —
            // the ⏎-affordance stays readable at one glance.
            if fits {
                spans.push(Span::raw(" ".repeat(2)));
                spans.push(Span::styled(hint, Style::new().fg(PAL.subtext)));
            }
            rows.push(Line::from(spans));
        }
    }
    // The empty state SPEAKS (the family: the journal's "no events match",
    // the inbox's "no envelopes match the filter", the host picker's
    // "(no hosts match)" — wave 893, found live: a wide query left the
    // palette a silent empty box under a truthful "0 of 12" counter).
    if filtered.is_empty() {
        rows.push(Line::from(Span::styled(
            " no commands match",
            Style::new().fg(PAL.subtext),
        )));
    }
    rows.push(Line::from(Span::styled(HINT, Style::new().fg(PAL.subtext))));
    let p = Paragraph::new(rows).block(
        Block::new()
            .borders(Borders::ALL)
            .border_style(Style::new().fg(PAL.accent))
            .title(" command palette "),
    );
    f.render_widget(p, area);
}

#[cfg(test)]
mod render_smoke_tests {
    use super::*;
    use crossterm::event::KeyModifiers;

    fn frame_string(w: u16, h: u16, draw: impl FnOnce(&mut ratatui::Frame, Rect)) -> String {
        let backend = ratatui::backend::TestBackend::new(w, h);
        let mut term = ratatui::Terminal::new(backend).unwrap();
        term.draw(|f| draw(f, Rect::new(0, 0, w, h))).unwrap();
        let buf = term.backend().buffer();
        (0..h)
            .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn items() -> Vec<Cmd> {
        vec![
            Cmd {
                label: "arm",
                hint: "a",
                key: KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE),
            },
            Cmd {
                label: "rescan host",
                hint: "d",
                key: KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE),
            },
        ]
    }

    #[test]
    fn render_palette_paints_its_title_query_and_rows() {
        let items = items();
        let mut cursor = 0usize;
        let s = frame_string(60, 12, |f, a| {
            render_palette(
                f,
                a,
                &items,
                &crate::text_editor::TextEditor::default(),
                &mut cursor,
            );
        });
        assert!(s.contains(" command palette "), "title: {s}");
        assert!(s.contains(" 2 of 2"), "the counter: {s}");
        assert!(s.contains("arm"), "the row renders: {s}");
        assert!(s.contains("type to filter"), "the hint: {s}");
    }

    /// BACKLOG #56 (the 1110 sweep find): the hint rides EVERY row — the
    /// palette is the discoverability layer, and a key the operator must
    /// walk the cursor onto to learn wastes the walk. The non-selected row
    /// speaks the same grammar as the cursor row (label + gap + hint), dim;
    /// the cursor row keeps its own (the ⏎-affordance) — accent marks the
    /// selection, the hint is furniture everywhere.
    #[test]
    fn every_row_carries_its_key_hint() {
        let items = items();
        let mut cursor = 1usize; // the SECOND row selected, the first speaks too
        let s = frame_string(60, 12, |f, a| {
            render_palette(
                f,
                a,
                &items,
                &crate::text_editor::TextEditor::default(),
                &mut cursor,
            );
        });
        assert!(
            s.contains("   arm  a"),
            "a non-selected row carries its hint:\n{s}"
        );
        assert!(
            s.contains("▸ rescan host  d"),
            "the cursor row keeps its hint:\n{s}"
        );
        // And the walk does not change the grammar: back at the head the
        // other row speaks its key the same way.
        let mut cursor = 0usize;
        let s = frame_string(60, 12, |f, a| {
            render_palette(
                f,
                a,
                &items,
                &crate::text_editor::TextEditor::default(),
                &mut cursor,
            );
        });
        assert!(
            s.contains("   rescan host  d"),
            "the walked-off row keeps its hint:\n{s}"
        );
    }

    /// The 741/1172 law at row scale: the hint rides WHOLE or stays
    /// silent — a row whose label eats the budget never shows a cut
    /// `ctrl+g` → `ct` painted at the edge (the widget would clip
    /// mid-word; the clamp keeps the row honest). Both branches: the
    /// cursor row and the furniture row (same lie class).
    #[test]
    fn a_row_that_cannot_hold_the_hint_yields_it_whole() {
        let key = items()[0].key;
        // 43 chars: indent 3 + label + gap 2 = 48 of a 50-column inner —
        // the 6-char "ctrl+g" would start at column 49 and paint a cut
        // "ct" at the edge.
        let long = Cmd {
            label: "long command label that ends before its key",
            hint: "ctrl+g",
            key,
        };
        assert_eq!(long.label.chars().count(), 43, "the geometry literal");
        let items = vec![long.clone()];
        let mut cursor = 0usize;
        let s = frame_string(52, 12, |f, a| {
            render_palette(
                f,
                a,
                &items,
                &crate::text_editor::TextEditor::default(),
                &mut cursor,
            );
        });
        assert!(
            !s.contains("key  ct"),
            "the cursor row never shows a cut hint at the edge:\n{s}"
        );
        assert!(
            s.contains("ends before its key"),
            "the label itself stays whole:\n{s}"
        );
        assert!(s.contains('▸'), "the selection still marks itself:\n{s}");
        // The furniture branch is bound by the same law.
        let filler = Cmd {
            label: "filler",
            hint: "f",
            key,
        };
        let items = vec![long, filler];
        let mut cursor = 1usize; // the long row is furniture now
        let s = frame_string(52, 12, |f, a| {
            render_palette(
                f,
                a,
                &items,
                &crate::text_editor::TextEditor::default(),
                &mut cursor,
            );
        });
        assert!(
            !s.contains("key  ct"),
            "the furniture row never shows a cut hint either:\n{s}"
        );
        assert!(
            s.contains("▸ filler  f"),
            "the row that FITS keeps its hint:\n{s}"
        );
    }

    #[test]
    fn an_empty_filtered_palette_says_so_in_words() {
        // Wave 893 (the family's last silent surface): the journal says
        // "no events match", the inbox "no envelopes match the filter",
        // the host picker "(no hosts match)" — the palette left a blank
        // body under a truthful counter. The words close the family.
        let items = items();
        let mut query = crate::text_editor::TextEditor::default();
        query.insert("zz");
        let mut cursor = 0usize;
        let s = frame_string(60, 12, |f, a| {
            render_palette(f, a, &items, &query, &mut cursor);
        });
        assert!(s.contains(" 0 of 2"), "the counter stays honest: {s}");
        assert!(
            s.contains("no commands match"),
            "the empty body speaks: {s}"
        );
        // A matching query keeps the rows (the words belong to the empty
        // state only — no line on a full list).
        let mut query = crate::text_editor::TextEditor::default();
        query.insert("arm");
        let mut cursor = 0usize;
        let s = frame_string(60, 12, |f, a| {
            render_palette(f, a, &items, &query, &mut cursor);
        });
        assert!(
            !s.contains("no commands match"),
            "a full list carries no empty words: {s}"
        );
    }

    #[test]
    fn the_palette_query_line_rides_the_caret_and_keeps_the_counter() {
        // Wave 795: the query line renders through the family renderer —
        // the caret rides ITS position (the palette is always typing),
        // the counter keeps its columns however long the query grows
        // (the old render glued the glyph to the END and let a long
        // query push the counter off the popup).
        let items = items();
        let mut q = crate::text_editor::TextEditor::default();
        q.insert("model");
        q.set_cursor("mo".len());
        let mut cursor = 0usize;
        let s = frame_string(60, 12, |f, a| {
            render_palette(f, a, &items, &q, &mut cursor);
        });
        assert!(s.contains(" mo▕del"), "the caret sits mid-line: {s}");
        assert!(
            s.contains("0 of 2"),
            "the live counter is honest (model matches nothing) and keeps its place: {s}"
        );
        // A long query windows; the counter keeps its columns.
        let long = crate::text_editor::TextEditor::new("фильтр-палитры-".repeat(8).as_str(), false);
        let s = frame_string(60, 12, |f, a| {
            render_palette(f, a, &items, &long, &mut cursor);
        });
        let line = s
            .lines()
            .find(|l| l.contains("of 2"))
            .expect("the counter survives a long query");
        assert!(line.contains("of 2"), "the counter keeps its place: {line}");
    }

    /// Wave 644 (the 642 lesson, last straggler): the popup hugs its
    /// content — the hint sits on the LAST inner row with the bottom border
    /// directly under it. Percent geometry carried ~8 dead rows under the
    /// hint at the standard 150×44.
    #[test]
    fn the_popup_hugs_its_content_no_dead_rows_under_the_hint() {
        let items = items();
        let mut cursor = 0usize;
        let h = popup_height(items.len(), 40);
        let s = frame_string(46, h, |f, a| {
            render_palette(
                f,
                a,
                &items,
                &crate::text_editor::TextEditor::default(),
                &mut cursor,
            );
        });
        let lines: Vec<&str> = s.lines().collect();
        let hint = lines
            .iter()
            .position(|l| l.contains("type to filter"))
            .expect("the hint renders");
        assert_eq!(
            hint,
            lines.len() - 2,
            "the hint is the last inner row (no dead rows):\n{s}"
        );
        let border = lines[lines.len() - 1];
        assert!(
            border.trim().starts_with('└') && border.trim().ends_with('┘'),
            "the bottom border hugs the hint:\n{s}"
        );
    }

    /// The page cap holds at the popup too: 20 commands paint PAL_PAGE rows
    /// and the hint still hugs (the popup never grows past its cap).
    #[test]
    fn twenty_commands_cap_at_the_page_and_the_hint_still_hugs() {
        let labels = [
            "cmd 00", "cmd 01", "cmd 02", "cmd 03", "cmd 04", "cmd 05", "cmd 06", "cmd 07",
            "cmd 08", "cmd 09", "cmd 10", "cmd 11", "cmd 12", "cmd 13", "cmd 14", "cmd 15",
            "cmd 16", "cmd 17", "cmd 18", "cmd 19",
        ];
        let many: Vec<Cmd> = labels
            .iter()
            .map(|l| Cmd {
                label: l,
                hint: "x",
                key: items()[0].key,
            })
            .collect();
        let mut cursor = 0usize;
        assert_eq!(popup_height(many.len(), 40), PAL_PAGE as u16 + 4);
        let s = frame_string(46, popup_height(many.len(), 40), |f, a| {
            render_palette(
                f,
                a,
                &many,
                &crate::text_editor::TextEditor::default(),
                &mut cursor,
            );
        });
        assert!(s.contains("cmd 15"), "the 16th item paints: {s}");
        assert!(!s.contains("cmd 16"), "the page cap holds: {s}");
        let lines: Vec<&str> = s.lines().collect();
        let hint = lines
            .iter()
            .position(|l| l.contains("type to filter"))
            .expect("the hint renders");
        assert_eq!(hint, lines.len() - 2, "the hint still hugs:\n{s}");
    }

    /// Wave 942 (the 141/869 family's last member): at the dogfood narrow
    /// geometry the popup is 50×14 (60×16 body minus header/footer, clamped
    /// by `popup_height`) → inner 12 → `body_h` 10 of the board's 15
    /// commands. The fold must RIDE THE CURSOR: the ↓-walked row is painted
    /// and highlighted where the old static top-0 window left it blind (no
    /// highlight anywhere, ⏎ ran an invisible command), the yielded head is
    /// honestly gone, and the 644 chrome (query counter + hint) survives.
    #[test]
    fn the_folded_palette_keeps_the_cursor_in_its_window() {
        let cmds = workflow_cmds();
        assert_eq!(
            cmds.len(),
            16,
            "the board palette: the jump family rides both views (985), r joins (997), the bench door o (1030), the navigator joins (w1140)"
        );
        let mut cursor = 15usize;
        let s = frame_string(50, 14, |f, a| {
            render_palette(
                f,
                a,
                &cmds,
                &crate::text_editor::TextEditor::default(),
                &mut cursor,
            );
        });
        assert!(
            s.contains("▸ force a tick"),
            "the folded row is painted and highlighted (the board's help row yielded its slot to the broom — the 878 rule):\n{s}"
        );
        assert!(
            !s.contains("arm workflow"),
            "the window slid past the yielded head:\n{s}"
        );
        assert!(s.contains("16 of 16"), "the counter survives the fold: {s}");
        assert!(
            s.contains("type to filter"),
            "the hint survives the fold: {s}"
        );
        // Back at the top the window anchors at the head: the first rows
        // paint again and the tail is the folded side.
        let mut cursor = 0usize;
        let s = frame_string(50, 14, |f, a| {
            render_palette(
                f,
                a,
                &cmds,
                &crate::text_editor::TextEditor::default(),
                &mut cursor,
            );
        });
        assert!(
            s.contains("arm workflow"),
            "the head anchors the window:\n{s}"
        );
        assert!(!s.contains("help"), "the tail is folded at the top:\n{s}");
    }

    /// Standard stability: the popup paints every filtered row (20 tall —
    /// `popup_height(16, 42)` at the 150×44 body), so the window is INERT
    /// with the cursor anywhere — the narrow fix must not move the
    /// standard frame a row.
    #[test]
    fn the_standard_palette_still_paints_every_row() {
        let cmds = workflow_cmds();
        // The frame holds the whole 16-row catalog (1030, w1140 navigator):
        // the standard palette is the whole list, and the walk keeps it
        // painted.
        for &cursor in &[0usize, 5, 15] {
            let mut cursor = cursor;
            let s = frame_string(50, 20, |f, a| {
                render_palette(
                    f,
                    a,
                    &cmds,
                    &crate::text_editor::TextEditor::default(),
                    &mut cursor,
                );
            });
            for label in [
                "arm workflow",
                "re-arm ended workflow",
                "clear ended workflows",
                "this workflow's journal",
                "force a tick",
                "jump to screen",
            ] {
                assert!(
                    s.contains(label),
                    "cursor {cursor}: every row still paints at the standard size:\n{s}"
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Wave 1344 (the 1343 sweep's law one mouth earlier): a hint is the
    /// palette's word about its own key — it parses to the very key the
    /// command reroutes. The hint renders on every row (1186), so a drifted
    /// hint lies on every row; the consistency is data-checked, and every
    /// command must carry one.
    fn hint_key(hint: &str) -> Option<KeyEvent> {
        if hint == "enter" {
            return Some(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        }
        if let Some(c) = hint.strip_prefix("ctrl+") {
            let mut cs = c.chars();
            let (ch, rest) = (cs.next()?, cs.next());
            if rest.is_none() && ch.is_ascii_alphanumeric() {
                return Some(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::CONTROL));
            }
            return None;
        }
        let mut cs = hint.chars();
        let (ch, rest) = (cs.next()?, cs.next());
        if rest.is_none() {
            return Some(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
        }
        None
    }

    #[test]
    fn every_palette_hint_names_its_own_key() {
        for cmds in [workflow_cmds(), host_cmds()] {
            assert!(!cmds.is_empty(), "a catalog never runs empty");
            for c in &cmds {
                assert!(!c.hint.is_empty(), "a command without a hint: {c:?}");
                assert_eq!(
                    hint_key(c.hint).as_ref(),
                    Some(&c.key),
                    "the hint lies about its key: {c:?}"
                );
            }
        }
    }

    /// The check bites: a hint that drifted from its key is red with the
    /// command's own label.
    #[test]
    fn the_hint_check_bites_on_a_drifted_hint() {
        assert_eq!(
            hint_key("ctrl+g").map(|k| k.code),
            Some(KeyCode::Char('g')),
            "the chord hint parses to its chord"
        );
        assert_eq!(hint_key("d").map(|k| k.code), Some(KeyCode::Char('d')));
        assert_eq!(hint_key("enter").map(|k| k.code), Some(KeyCode::Enter));
        assert_eq!(hint_key("ctrl+letter"), None, "prose parses to nothing");
        assert_eq!(hint_key(""), None, "an empty hint parses to nothing");
    }

    // --- the palette query is a REAL editor (wave 795, the 792/793/794
    // --- class): routing pins through the REAL handler --------------------

    /// Drive one key the way the dispatcher does.
    fn feed_key(ui: &mut Ui, board: &Board, key: &KeyEvent) {
        if let Some(Modal::Palette {
            items,
            query,
            cursor,
        }) = ui.modal.take()
        {
            palette_key(ui, board, items, query, cursor, key).unwrap();
        } else {
            panic!("the palette must stay open for the editor pins");
        }
    }

    #[test]
    fn ctrl_k_the_opener_toggles_the_palette_like_its_family() {
        // Wave 892, the 891 family rule: the opener key closes ITS OWN
        // modal (F3 closes the journal, F1/F4 close theirs on any key).
        // The palette's opener is ctrl+k — and the `Up | 'k'` arm was
        // catching the CHORD unmodified, so the repeat moved the cursor
        // (or no-opped at the top) while the operator meant "close". The
        // plain letter keeps its verb: only the CHORD toggles.
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let board = ui.board.blocking_read().clone();
        ui.modal = Some(Modal::Palette {
            items: host_cmds(),
            query: crate::text_editor::TextEditor::default(),
            cursor: 0,
        });
        feed_key(
            &mut ui,
            &board,
            &KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL),
        );
        assert!(ui.modal.is_none(), "ctrl+k again closes its own palette");
        // And the family is a toggle, not a one-way door: the opener
        // re-opens from the free keyboard (no invisible-modal residue).
        ui.modal = Some(Modal::Palette {
            items: host_cmds(),
            query: crate::text_editor::TextEditor::default(),
            cursor: 0,
        });
        assert!(
            matches!(ui.modal, Some(Modal::Palette { .. })),
            "the palette is back"
        );
        // The plain letter keeps its 795 verb: k (no ctrl) TYPES — the
        // type-to-filter arm owns every plain char (the palette's point,
        // wave 6); the chord is the only toggle.
        feed_key(&mut ui, &board, &k(KeyCode::Char('k')));
        match &ui.modal {
            Some(Modal::Palette { query, cursor, .. }) => {
                assert_eq!(query.as_str(), "k", "the plain letter types");
                assert_eq!(*cursor, 0, "the filter found new rows: top");
            }
            other => panic!("the plain letter keeps its verb, got {other:?}"),
        }
    }

    /// The hint sells only the hands that act (the 884 family; live find,
    /// wave 1017): plain letters TYPE into the filter — the live frame had
    /// `j` print `j▕ 2 of 11` under a hint that promised `↑↓/j/k pick` —
    /// so the pick hands are the ARROWS alone, and the static hint says
    /// so. The behavior leg binds the words to the hand: j keeps the
    /// palette open and grows the query (it never picks).
    #[test]
    fn the_hint_sells_only_hands_that_act() {
        assert!(
            !HINT.contains("j/k"),
            "j/k type — they are not pick hands: {HINT}"
        );
        assert!(HINT.contains("↑↓ pick"), "the arrows pick: {HINT}");
        assert!(HINT.contains("type to filter"), "{HINT}");
        assert!(HINT.contains("⏎ run"), "{HINT}");
        assert!(HINT.contains("esc close"), "{HINT}");
        // And the hand agrees with the words: `j` is the filter's letter.
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let board = ui.board.blocking_read().clone();
        ui.modal = Some(Modal::Palette {
            items: host_cmds(),
            query: crate::text_editor::TextEditor::default(),
            cursor: 0,
        });
        feed_key(&mut ui, &board, &k(KeyCode::Char('j')));
        match &ui.modal {
            Some(Modal::Palette { query, cursor, .. }) => {
                assert_eq!(query.as_str(), "j", "j typed — it does not pick");
                assert_eq!(*cursor, 0, "the pick hand is not the letter");
            }
            other => panic!("j keeps the palette open, got {other:?}"),
        }
    }

    #[test]
    fn the_arrow_that_used_to_close_the_palette_edits_now() {
        // Wave 795: the old catch-all arm CLOSED the palette on ←/→, Home,
        // End, Delete and the ctrl-chords — a typo could not be fixed, the
        // arrow killed the menu mid-word. They edit now; esc alone closes.
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let board = ui.board.blocking_read().clone();
        ui.modal = Some(Modal::Palette {
            items: host_cmds(),
            query: crate::text_editor::TextEditor::default(),
            cursor: 0,
        });
        for ch in ['m', 'o', 'd'] {
            feed_key(&mut ui, &board, &k(KeyCode::Char(ch)));
        }
        // "mod" — now the arrow: THE pin. It used to close the palette.
        feed_key(&mut ui, &board, &k(KeyCode::Left));
        assert!(
            matches!(ui.modal, Some(Modal::Palette { .. })),
            "← edits the query, it does not close the palette"
        );
        feed_key(&mut ui, &board, &k(KeyCode::Char('e')));
        match &ui.modal {
            Some(Modal::Palette { query, .. }) => {
                assert_eq!(query.as_str(), "moed", "the insert landed at the caret");
            }
            other => panic!("the palette stays, got {other:?}"),
        }
        // ctrl+u kills start→caret (the caret sits after 'e'); the tail
        // survives; Home jumps the caret to 0 — all without closing.
        feed_key(
            &mut ui,
            &board,
            &KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL),
        );
        match &ui.modal {
            Some(Modal::Palette { query, .. }) => assert_eq!(query.as_str(), "d"),
            other => panic!("the palette stays, got {other:?}"),
        }
        feed_key(&mut ui, &board, &k(KeyCode::Home));
        feed_key(&mut ui, &board, &k(KeyCode::Char('m')));
        match &ui.modal {
            Some(Modal::Palette { query, .. }) => assert_eq!(query.as_str(), "md"),
            other => panic!("the palette stays, got {other:?}"),
        }
        // Esc closes ALWAYS (its own arm, ahead of the editor arm).
        feed_key(&mut ui, &board, &k(KeyCode::Esc));
        assert!(ui.modal.is_none(), "esc closes the palette");
    }

    #[test]
    fn empty_query_returns_all_within_page() {
        let cmds = workflow_cmds();
        let all = cmd_filter(&cmds, "");
        assert_eq!(all, cmds);
        assert!(cmds.len() <= PAL_PAGE, "workflow list must fit one screen");
        assert!(
            host_cmds().len() <= PAL_PAGE,
            "host list must fit one screen"
        );
    }

    /// Wave 942: the window arithmetic at the exact 60×16 body (`body_h`
    /// 10 of 12) — follows one row at a time from row 10, clamps at the
    /// tail, and stays inert whenever the body paints everything (the
    /// standard size, a narrowed filter, the degenerate zeros).
    #[test]
    fn the_window_follows_the_cursor_and_clamps() {
        for c in 0..10 {
            assert_eq!(
                window_top(c, 10, 12),
                0,
                "cursor {c}: inside the head window"
            );
        }
        assert_eq!(window_top(10, 10, 12), 1, "one row past the fold");
        assert_eq!(
            window_top(11, 10, 12),
            2,
            "the last row: clamped at the tail"
        );
        // body_h ≥ n → inert everywhere (the standard size).
        for c in 0..12 {
            assert_eq!(window_top(c, 12, 12), 0, "cursor {c}: inert when all fit");
        }
        // A narrowed filter shrinks the body to the list → still inert.
        for c in 0..5 {
            assert_eq!(window_top(c, 12, 5), 0, "cursor {c}: inert on a short list");
        }
        // Degenerate zeros stay zeros.
        assert_eq!(window_top(0, 0, 12), 0);
        assert_eq!(window_top(0, 10, 0), 0);
    }

    /// The blind-Enter healing, driven through the REAL handler: at the
    /// narrow body the cursor walks onto the folded row and Enter still
    /// runs ITS verb. (The render pins above hold the window; this holds
    /// the dispatch — the old world ran the command invisibly.) The folded
    /// row is the board's own tail — since the broom rode the help row's
    /// slot (the 878 yield), the tail row is the engine nudge: its verb is
    /// NOT a modal — the palette CLOSES and the console reacts (the old
    /// world kept the palette open on a silent no-op).
    #[test]
    fn enter_on_a_folded_row_runs_its_verb() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let board = ui.board.blocking_read().clone();
        // The palette is a list-view verb: on [1] `?` belongs to the agent
        // (the compose line) — the walk happens where the palette opens.
        ui.view = crate::ui::View::Workflows;
        ui.modal = Some(Modal::Palette {
            items: workflow_cmds(),
            query: crate::text_editor::TextEditor::default(),
            cursor: 0,
        });
        for _ in 0..15 {
            feed_key(&mut ui, &board, &k(KeyCode::Down));
        }
        match &ui.modal {
            Some(Modal::Palette { cursor, .. }) => {
                assert_eq!(*cursor, 15, "↓ walks onto the folded row");
            }
            other => panic!("the palette stays open for the walk, got {other:?}"),
        }
        feed_key(&mut ui, &board, &k(KeyCode::Enter));
        assert!(
            ui.modal.is_none(),
            "the folded row's verb ran for real (the palette closed)"
        );
    }

    /// The palette routes the NEW verbs for real (wave 853), and the
    /// re-route lands even on an EMPTY tree: a drained roster (relay gone,
    /// every peer left) used to dead-end the hosts handler's early return —
    /// the fleet search the palette just advertised would have opened
    /// nothing. Driven through the REAL handle_key both times.
    #[test]
    fn the_new_view_verbs_route_from_the_palette_on_an_empty_tree() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        ui.view = crate::ui::View::Hosts;
        // A PERSONAL empty board (the 799 lesson: the shared fixture board
        // races with parallel tests) — the pin needs the drained roster.
        ui.board = std::sync::Arc::new(tokio::sync::RwLock::new(Board::default()));
        let board = ui.board.blocking_read().clone();
        assert!(
            crate::ui::hosts_tree(&board, &ui).is_empty(),
            "the pin rides an empty tree: the old early return ate these keys"
        );
        let ctrl_k = KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL);
        // "fleet" → ⏎ → the fleet search form opens (no row decides it).
        crate::ui::handle_key(&mut ui, &board, ctrl_k).unwrap();
        for ch in ['f', 'l', 'e', 'e', 't'] {
            crate::ui::handle_key(&mut ui, &board, k(KeyCode::Char(ch))).unwrap();
        }
        crate::ui::handle_key(&mut ui, &board, k(KeyCode::Enter)).unwrap();
        assert!(
            matches!(ui.modal, Some(Modal::FleetSearchForm { .. })),
            "⏎ on 'fleet' opens the fleet search — on an empty tree too, got {:?}",
            ui.modal
        );
        // Esc closes the form (the invariant), and the NEXT esc — the one
        // the early return used to eat — still reaches home from the empty
        // tree.
        crate::ui::handle_key(&mut ui, &board, k(KeyCode::Esc)).unwrap();
        assert!(ui.modal.is_none(), "esc closes the form");
        assert_eq!(ui.view, crate::ui::View::Hosts);
        crate::ui::handle_key(&mut ui, &board, k(KeyCode::Esc)).unwrap();
        assert_eq!(
            ui.view,
            crate::ui::View::Screen,
            "esc reaches home even on an empty tree"
        );
    }

    #[test]
    fn filter_matches_label_substring_case_insensitive() {
        let hit = cmd_filter(&host_cmds(), "MODEL");
        assert_eq!(hit.len(), 1);
        assert_eq!(hit[0].label, "edit model");
    }

    #[test]
    fn filter_matches_hint_too() {
        // "t" matches the "task transcript" label and its "t" hint.
        let hit = cmd_filter(&workflow_cmds(), "t");
        assert!(hit.iter().any(|c| c.label == "task transcript"));
    }

    #[test]
    fn no_match_is_empty() {
        assert!(cmd_filter(&host_cmds(), "zzzz").is_empty());
    }

    /// The palette speaks the OPERATOR's vocabulary: the words the
    /// footer uses must find the commands (the wave-76 live find — the
    /// footer says `s msg`, but a palette labeled "send message" filtered
    /// to 0 of 10 on "msg").
    #[test]
    fn the_footers_words_find_the_commands() {
        let wf = workflow_cmds();
        assert!(
            cmd_filter(&wf, "msg").iter().any(|c| c.hint == "s"),
            "\"msg\" finds the send command"
        );
        assert!(
            cmd_filter(&wf, "arm").iter().any(|c| c.hint == "a"),
            "\"arm\" finds the arm command"
        );
        assert!(
            cmd_filter(&wf, "replies").iter().any(|c| c.hint == "M"),
            "\"replies\" finds the inbox"
        );
        let hosts = host_cmds();
        assert!(
            cmd_filter(&hosts, "dial").len() >= 2,
            "\"dial\" finds both dialog commands"
        );
        // Wave 853 (the same class, four more holes): every view verb the
        // handlers grew is findable by its own word.
        assert!(
            cmd_filter(&hosts, "fleet").iter().any(|c| c.hint == "S"),
            "\"fleet\" finds the whole-fleet search"
        );
        assert!(
            cmd_filter(&hosts, "inbox").iter().any(|c| c.hint == "M"),
            "\"inbox\" finds the inbox on hosts too (it works there)"
        );
        assert!(
            cmd_filter(&wf, "filter").iter().any(|c| c.hint == "/"),
            "\"filter\" finds the board filter"
        );
        // Wave 985 (the live find): ctrl+k "screen" ON THE BOARD answered
        // `no commands match` while the tree's palette kept the same verb —
        // the jump family rides both management views' palettes.
        assert!(
            cmd_filter(&hosts, "screen").iter().any(|c| c.hint == "1"),
            "\"screen\" finds the screen jump on hosts"
        );
        let screen_on_board = cmd_filter(&wf, "screen");
        assert!(
            screen_on_board
                .iter()
                .any(|c| c.label == "jump to screen" && c.hint == "1"),
            "\"screen\" finds the screen jump on the board too: {screen_on_board:?}"
        );
        assert!(
            cmd_filter(&wf, "hosts").iter().any(|c| c.hint == "3"),
            "\"hosts\" keeps the board's hosts jump"
        );
        assert!(
            cmd_filter(&wf, "hosts").iter().any(|c| c.hint == "3"),
            "\"hosts\" finds the jump (the hosts list has its own jumps)"
        );
        // Wave 997 (the sweep find): `r` forced ticks since the wake landed,
        // but the only doc was the README's closing paragraph — an operator
        // at the console could not discover it. The verb rides BOTH
        // catalogs (it is global on the management views), findable by the
        // README's own words ("tick") and by the verb's word.
        for cmds in [&workflow_cmds(), &host_cmds()] {
            let found = cmd_filter(cmds, "tick");
            assert!(
                found
                    .iter()
                    .any(|c| c.label == "force a tick" && c.hint == "r"),
                "\"tick\" finds force a tick: {found:?}"
            );
        }
    }

    #[test]
    fn the_two_view_lists_are_distinct() {
        // A workflows command is not offered in hosts, and vice versa.
        assert!(cmd_filter(&workflow_cmds(), "rescan host").is_empty());
        assert!(cmd_filter(&host_cmds(), "arm workflow").is_empty());
        assert!(!cmd_filter(&host_cmds(), "rescan host").is_empty());
    }

    #[test]
    fn page_clamp_bounds_the_result() {
        let cmds = workflow_cmds();
        let big = vec![cmds[0].clone(); 30];
        assert_eq!(cmd_filter(&big, "").len(), PAL_PAGE);
    }

    #[test]
    fn clamp_guards_the_cursor() {
        assert_eq!(clamp_cursor(99, 3), 2);
        assert_eq!(clamp_cursor(1, 0), 0);
    }

    /// Wave 644: the popup's height IS its content — query + ≤PAL_PAGE
    /// items + hint + borders — clamped to the area; an empty filter still
    /// keeps the query and the hint visible.
    #[test]
    fn popup_height_is_content_clamped_to_the_area() {
        assert_eq!(popup_height(2, 40), 6, "2 items + query + hint + borders");
        assert_eq!(
            popup_height(0, 40),
            4,
            "empty filter: query + hint + borders"
        );
        assert_eq!(
            popup_height(30, 40),
            PAL_PAGE as u16 + 4,
            "the page cap is the popup cap"
        );
        assert_eq!(popup_height(10, 10), 10, "clamped to a short area");
    }

    /// Wave 645: the width fits the hint — the elastic percent is only the
    /// floor. At 100 cols the 44% floor (44) is narrower than the hint and
    /// the hint governs (before: `…⏎ run · esc` with `close` cut off); on
    /// a wide terminal the percent wins (nothing grows); on a tiny one the
    /// area clamps.
    #[test]
    fn popup_width_fits_the_hint_with_the_percent_as_floor() {
        let hint = HINT.chars().count() as u16 + 2;
        assert_eq!(popup_width(100), hint, "narrow: the hint governs");
        assert_eq!(popup_width(150), 66, "wide: the elastic percent wins");
        assert_eq!(
            popup_width(40),
            40,
            "tiny: clamped to the area (the fold takes the rest)"
        );
    }
}
