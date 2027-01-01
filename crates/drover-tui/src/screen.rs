//! The \[1\] screen view — the product's heart: the agent's live terminal
//! (the tree of hosts on the left, the selected pane's screen with
//! scrollback on the right), the panes strip and the input line.

use crate::agent_state::AgentState;
use crate::board::Board;
use crate::copy_mode;
use crate::ui::{simple_block, state_color, styled_copy_line, Ui, PAL};
use drover_core::workflow::Workflow;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, List, ListItem, ListState, Paragraph};
use ratatui::Frame;

/// Wave 703 (live find): the strip's mark said capability with the STATE
/// language's loudest glyph — HELP teaches `● working` (per pane, wave 2),
/// and the same `●` on an agents row read as "this agent is working" while
/// it had zero panes and an empty screen (it was the autonomous FLAG).
/// One glyph, one meaning: capability gets `↻` (acts on its own), which is
/// outside the ● ◐ ✓ ✝ state alphabet; capability itself stays visible in
/// the host card (`caps autonomous …`).
pub(crate) fn strip_dot(autonomous: bool) -> &'static str {
    if autonomous {
        "↻"
    } else {
        "·"
    }
}

/// The row's word for a host (wave 914) — the derivation moved to core in
/// wave 1130 so the holder can ride beside its legs in ONE place; the TUI
/// speaks the same words through this re-export.
pub(crate) use drover_core::workflow::row_name;

/// The sidebar's agent row (wave 1410): number, name, the panes' AGGREGATE
/// state glyph (when any pane has been seen — honest absence otherwise),
/// the capability dot LAST. Wave 703's law rides untouched: the dot keeps
/// its `↻`/`·` language and its trailing slot; the aggregate glyph is a
/// separate slot with the per-pane state alphabet (`● ◐ ✓ ✝`) — one glyph,
/// one meaning, two slots. `name_w` is the DISPLAY-column budget for the
/// name: the marks must survive a long host name (a clipped glyph would
/// make the feature invisible exactly where it matters), so the name
/// shortens first.
pub(crate) fn sidebar_agent_row(
    idx: usize,
    name: &str,
    autonomous: bool,
    agg: Option<AgentState>,
    selected: bool,
) -> Vec<Span<'static>> {
    let glyph_w = if agg.is_some() { 2 } else { 0 };
    // `NN ` + name + [` ◐`] + ` ↻` inside the 24-column box.
    let budget = 24usize.saturating_sub(3 + glyph_w + 2);
    let style = if selected {
        Style::new().fg(PAL.accent).bold()
    } else {
        Style::new().fg(PAL.subtext)
    };
    let mut spans = vec![
        Span::styled(format!("{idx:>2} "), Style::new().fg(PAL.subtext)),
        Span::styled(crate::ui::shorten(name, budget), style),
    ];
    if let Some(st) = agg {
        spans.push(Span::styled(
            format!(" {}", st.icon()),
            Style::new().fg(state_color(st)),
        ));
    }
    spans.push(Span::styled(
        format!(" {}", strip_dot(autonomous)),
        Style::new().fg(PAL.subtext),
    ));
    spans
}

/// The hovered row as spans: the link underlined, the rest raw — one
/// visual device, one meaning (the underline says "ctrl-click opens this").
/// Char indices, the span's own currency; the caller crops by display
/// width (`hslice_line`) like every plain row.
fn underlined_row(line: &str, start: usize, end: usize) -> Vec<Span<'static>> {
    let chars: Vec<char> = line.chars().collect();
    let s = start.min(chars.len());
    let e = end.min(chars.len()).max(s);
    vec![
        Span::raw(chars[..s].iter().collect::<String>()),
        Span::styled(
            chars[s..e].iter().collect::<String>(),
            Style::new().underlined(),
        ),
        Span::raw(chars[e..].iter().collect::<String>()),
    ]
}

pub(crate) fn render_screen(f: &mut Frame, board: &Board, ui: &mut Ui, area: Rect) {
    let [side, main] = Layout::horizontal([Constraint::Length(26), Constraint::Min(8)]).areas(area);

    // Sidebar: agents + NEEDS YOU.
    {
        let [agents_area, needs_area] =
            Layout::vertical([Constraint::Min(3), Constraint::Length(6)]).areas(side);
        ui.hit.agents = agents_area;
        ui.hit.needs = needs_area;
        let items: Vec<ListItem> = {
            // The aggregate word per agent (wave 1410): the aimed agent
            // speaks its live strip, the others their fleet-cache lists.
            let aimed_id = board
                .agents
                .get(ui.agent_idx)
                .map(|a| a.id.clone())
                .unwrap_or_default();
            board
                .agents
                .iter()
                .enumerate()
                .map(|(i, a)| {
                    let name = row_name(&a.name, &a.id, &board.agents);
                    let agg = ui.pane_aggregate(&a.id, &aimed_id);
                    ListItem::new(Line::from(sidebar_agent_row(
                        i + 1,
                        &name,
                        a.autonomous,
                        agg,
                        i == ui.agent_idx,
                    )))
                })
                .collect()
        };
        let list = List::new(items)
            .block(simple_block(" agents "))
            .highlight_style(Style::new().bg(PAL.subtext));
        let mut st = ListState::default();
        st.select(Some(ui.agent_idx));
        f.render_stateful_widget(list, agents_area, &mut st);

        // NEEDS YOU: the loud section.
        let needs: Vec<Workflow> = board
            .workflows
            .iter()
            .filter(|w| w.is_needs_human())
            .cloned()
            .collect();
        let items: Vec<ListItem> = if needs.is_empty() {
            vec![ListItem::new(Line::from(Span::styled(
                "—",
                Style::new().fg(PAL.subtext),
            )))]
        } else {
            // The hand rides the TITLE (see needs_you_row): the box is 26
            // columns and a per-row gloss was dead words at every real
            // width — the verdict's path speaks once, above the rows.
            // And the rows ride only as far as the box is TALL (wave 651):
            // five parked runs in a four-row box clipped the fifth silently
            // — the disclosure row says how many are hidden and points at
            // [2], the view that shows them all. The mouse shares
            // needs_you_visible, so a click never lands on a row the box
            // does not paint.
            let inner_h = usize::from(needs_area.height.saturating_sub(2));
            let (shown, more) = needs_you_visible(inner_h, needs.len());
            let mut items: Vec<ListItem> = needs
                .iter()
                .take(shown)
                .map(|w| ListItem::new(Line::from(needs_you_row(&w.name))))
                .collect();
            if more > 0 {
                items.push(ListItem::new(Line::from(Span::styled(
                    needs_you_more_label(more),
                    Style::new().fg(PAL.subtext),
                ))));
            }
            items
        };
        // The title carries the hand (the 862 vocabulary — the inbox's
        // `⏎ open · s send`): the verdict's path, verbatim keys, the same
        // place the toast names. The toast spells the FULL sentence
        // ("[2] then n·y" — one spelling per verdict, the 983 law); the
        // title contracts the connective (the 874 rule — a contraction
        // that does not lie: same place, same keys, same order), because
        // 24 columns cannot hold both the fixed phrase and "then".
        let list = List::new(items).block(simple_block(" needs you — [2] n·y "));
        f.render_widget(list, needs_area);
    }

    // Main: the agent screen + panes strip + input line.
    {
        let [panes_area, screen_area, input_area] = Layout::vertical([
            Constraint::Length(2),
            Constraint::Min(3),
            Constraint::Length(1),
        ])
        .areas(main);

        // Panes strip (of the selected agent). The capability fact is ONE
        // truth shared with the input line's target cell below (wave 841).
        let send_only = board
            .agents
            .get(ui.agent_idx)
            .is_some_and(|a| !a.accepts_commands);
        let pane_spans: Vec<Span> = if ui.panes.is_empty() {
            // Say why there is nothing: a send-only peer is not a broken one.
            vec![Span::styled(
                if send_only {
                    " send-only host — it dispatches work but runs nothing (pick another ↑↓)"
                } else {
                    // Wave 224's lesson: "no panes" read as "this host has
                    // no panes" — but the strip shows what the host's
                    // AGENT hosts (its own tmux), never the operator's
                    // own terminal panes. Say so.
                    " no panes hosted by this host's agent — ctrl+p to start one"
                },
                Style::new().fg(PAL.subtext),
            )]
        } else {
            // The state key is the host's ID (the wave-912 address truth):
            // two same-named hosts keep their pane states apart.
            let strip_agent = board
                .agents
                .get(ui.agent_idx)
                .map(|a| a.id.clone())
                .unwrap_or_default();
            ui.panes
                .iter()
                .enumerate()
                .flat_map(|(i, p)| {
                    let sel = i == ui.pane_idx;
                    let style = if sel {
                        Style::new().fg(PAL.accent).bold()
                    } else if p.dead {
                        Style::new().fg(PAL.peach)
                    } else {
                        Style::new().fg(PAL.subtext)
                    };
                    // P1.2: agent state icon (unknown = no marker).
                    let state = if p.dead {
                        Some(AgentState::Dead)
                    } else {
                        ui.pane_state(&strip_agent, &p.target)
                    };
                    let mut spans =
                        vec![Span::styled(format!(" {:>2}:{}", i + 1, p.window), style)];
                    if let Some(st) = state {
                        spans.push(Span::styled(
                            format!(" {}", st.icon()),
                            Style::new().fg(state_color(st)),
                        ));
                    }
                    spans
                })
                .collect()
        };
        f.render_widget(Line::from(pane_spans), panes_area);
        ui.hit.panes = panes_area;

        // The screen: the last pane_read, sliced to the viewport at the
        // current scroll offset (0 = live bottom, following the agent).
        // The title's word marks twins (wave 915, row_name): two same-named
        // hosts are tellable apart in the title too, a unique name stays
        // clean.
        let (agent_name, agent_id) = board
            .agents
            .get(ui.agent_idx)
            .map(|a| {
                (
                    crate::screen::row_name(&a.name, &a.id, &board.agents),
                    a.id.clone(),
                )
            })
            .unwrap_or_default();
        let pane_target = ui.pane().map(|p| p.target.clone()).unwrap_or_default();
        let inner_h = screen_area.height.saturating_sub(2) as usize; // borders
        let inner_w = screen_area.width.saturating_sub(2) as usize;
        ui.screen_h = inner_h as u16;
        ui.screen_w = inner_w as u16;
        let all: Vec<String> = ui.screen.lines().map(str::to_string).collect();
        let total = all.len();
        let max_scroll = total.saturating_sub(inner_h) as u16;
        if ui.scroll > max_scroll {
            ui.scroll = max_scroll;
        }
        let end = total.saturating_sub(ui.scroll as usize);
        let start = end.saturating_sub(inner_h);
        // The mouse-selection mapping rides the viewport slice (mouse_sel):
        // one source of truth for "which buffer row is at the box's top".
        ui.hit.screen_first_row = start;
        // Copy mode: paint selection + cursor over the captured text; the
        // last search query highlights EVERY match on screen (wave 30),
        // not just the one under the cursor.
        let copy_sel = ui
            .copy
            .as_ref()
            .and_then(|c| copy_mode::visual_range(c, &all))
            // The live mouse drag paints with the same solid style as a
            // copy-mode selection (they never coexist: copy mode clears
            // the gesture, the gesture never opens copy mode).
            .or_else(|| {
                ui.mouse_sel
                    .as_ref()
                    .and_then(|s| copy_mode::visual_range(&s.as_copy(), &all))
            });
        let copy_cursor = ui.copy.as_ref().map(|c| c.cursor);
        let in_copy = ui.copy.is_some();
        // The highlight needle follows the OPEN PROMPT's current text (the
        // operator sees what they are typing underline live — wave 796);
        // without a prompt the last committed query keeps its hits.
        let needle =
            crate::copy_mode::active_needle(ui.copy_search.as_deref(), ui.copy_last.as_deref());
        let (needle_chars, hits) = match needle {
            Some(q) => (q.chars().count(), copy_mode::all_matches(&all, q)),
            None => (0, Vec::new()),
        };
        // The styled path runs when a selection EXISTS, not only in copy
        // mode: the mouse gesture (mouse_sel) paints through the same
        // copy_sel — wave 775 live find: the branch keyed on in_copy, so
        // the drag selected (release copied the right 18 chars) but drew
        // nothing until release.
        let paint_sel = in_copy || ui.mouse_sel.is_some();
        // The hovered link (copy_mode::LinkHover): the underline paints on
        // the pointer's row only — a seam-joined URL shows the fragment
        // this row carries, the whole url still opens on the ctrl-click.
        let hover = ui.link_hover.as_ref().map(|h| (h.row, h.start, h.end));
        // The paint slices, never re-wraps (the reading family's no-re-wrap
        // rule, applied to the live mirror): a pane row wider than the
        // viewport is CROPPED at the inner width. The old render handed the
        // pre-windowed `all[start..end]` to a wrapping Paragraph — the wrap
        // turned one wide buffer row into several display rows, so the
        // visible bottom fell silent rows behind the truth: the agent's
        // PROMPT (the live bottom, the reason scroll=0 follows it) sat
        // under the fold while the title still said `[N/N]`, and every
        // 1:1 assumption around the paint (the scrollbar, the copy-mode
        // cursor, the mouse row map, `screen_first_row`) drifted. The math
        // here was always logical; now the paint is too. Crop is stated in
        // the title with the family's x-word — a fact, since the screen
        // carries no ←/→ keys to advertise. The check measures DISPLAY
        // columns (the wave-871 discipline): a wide-glyph row can exceed
        // the viewport with FEWER chars than the viewport is wide — the
        // char count called it a fit, the title stayed silent, and the
        // paint clipped a tail nobody was warned about.
        let crop = all[start..end]
            .iter()
            .any(|l| unicode_width::UnicodeWidthStr::width(l.as_str()) > inner_w);
        let lines: Vec<Line> = all[start..end]
            .iter()
            .enumerate()
            .map(|(i, l)| {
                if paint_sel {
                    let row = start + i;
                    let ranges = copy_mode::match_ranges_for_row(&hits, needle_chars, row);
                    crate::detail::hslice_line(
                        &styled_copy_line(l, row, copy_cursor, copy_sel, &ranges, inner_w),
                        0,
                        inner_w,
                    )
                } else if let Some((_, hs, he)) = hover.filter(|(hr, _, _)| *hr == start + i) {
                    let line = Line::from(underlined_row(l, hs, he));
                    crate::detail::hslice_line(&line, 0, inner_w)
                } else {
                    Line::from(Span::raw(crate::hscroll::window(l, 0, inner_w)))
                }
            })
            .collect();
        let tail = if total > inner_h {
            if ui.scroll == 0 {
                format!(" [{total}/{total}] ")
            } else {
                format!(" [-{} of {}] ", ui.scroll, max_scroll)
            }
        } else {
            String::new()
        };
        let copy_badge = if in_copy { " [COPY]" } else { "" };
        // Wave 5: the agent owns the keyboard right now.
        let direct_badge = if ui.direct { " [DIRECT]" } else { "" };
        // P1.2: agent state in the title (icon + label), when known.
        let state_badge = match ui.pane_state(&agent_id, &pane_target) {
            Some(st) => format!(" {} {}", st.icon(), st.label()),
            None => String::new(),
        };
        // The crop word rides with the scroll tail: the pane is wider than
        // the view — the right side is cut (the family's x-word; x0+ is
        // implied at the head, the cut width names the viewport).
        let crop_badge = if crop {
            format!(" x{inner_w}+")
        } else {
            String::new()
        };
        let title = format!(
            " {agent_name} {pane_target}{tail}{crop_badge}{copy_badge}{direct_badge}{state_badge}"
        );
        let screen = Paragraph::new(lines).block(simple_block(&title));
        f.render_widget(screen, screen_area);
        // Scrollbar: a 1-column thumb on the screen's right inner edge.
        if max_scroll > 0 {
            let track = Rect {
                x: screen_area.x + screen_area.width.saturating_sub(1),
                y: screen_area.y + 1,
                width: 1,
                height: inner_h as u16,
            };
            let track_h = track.height as usize;
            let (thumb_top, thumb_len) =
                scrollbar_thumb(ui.scroll, max_scroll, inner_h, track_h, total)
                    .expect("max_scroll > 0 means the track exists");
            let thumb = Rect {
                x: track.x,
                y: track.y + thumb_top as u16,
                width: 1,
                height: thumb_len as u16,
            };
            let bar_style = if ui.scroll > 0 {
                Style::new().fg(PAL.accent)
            } else {
                Style::new().fg(PAL.subtext)
            };
            f.render_widget(Block::new().style(bar_style), thumb);
        }
        // Record the screen rect for wheel/click handling.
        ui.hit.screen = screen_area;

        // The input line (what ⏎ will send). Says WHERE it goes. The cell
        // names a key only where the key acts (wave 841, the 839 rule in
        // the render layer): on a send-only host ctrl+p refuses — the pane
        // can never exist — so the cell speaks the situation (the strip's
        // own words) instead of advertising the dead key.
        let to = if pane_target.is_empty() {
            if send_only {
                "send-only — it runs nothing".to_string()
            } else {
                "no pane — ctrl+p".to_string()
            }
        } else {
            format!("→ {pane_target}")
        };
        // The hint yields whole segments against the room LEFT of it: the
        // prefix, the target, the caret and the window's floor keep their
        // columns first (the target is WHERE the line goes — it never
        // yields), the words drop from the tail (compose_hint, wave 939).
        // The history word rides only where the walk ACTS (the 852 regime
        // + the 838 ring): with an EMPTY line the arrows are the fleet's —
        // ↑ switches the agent, and a `↑↓ history` here would contradict
        // the view footer's `↑↓ agent` on the same frame (found live in
        // the 1174 strip pass; the 773 rule — a hint only where it acts).
        let hint = compose_hint(
            ui.scroll,
            !ui.hist.is_empty() && !ui.input.as_str().is_empty(),
            !ui.hist.is_empty(),
            compose_avail(input_area.width, &to),
        );
        if ui.direct {
            // Direct mode: no local line — the agent has the keyboard.
            f.render_widget(
                Line::from(vec![
                    Span::styled("direct ▏ ", Style::new().fg(PAL.peach).bold()),
                    Span::styled(format!("keys → {pane_target}"), Style::new().fg(PAL.text)),
                    Span::styled(
                        direct_hint(
                            (input_area.width as usize)
                                .saturating_sub("direct ▏ ".chars().count())
                                .saturating_sub(unicode_width::UnicodeWidthStr::width(
                                    format!("keys → {pane_target}").as_str(),
                                )),
                        ),
                        Style::new().fg(PAL.subtext),
                    ),
                ]),
                input_area,
            );
        } else if in_copy {
            // Copy mode hides the input line; the hint says the keys. While
            // the `/` prompt is open it IS the line — the family renderer
            // (wave 796): the caret rides ITS position, the live `⌕ n`
            // counts the current query's hits, the hint keeps its columns
            // however long the query grows (the old render glued the glyph
            // to the END of a caretless String).
            if let Some(q) = ui.copy_search.as_ref() {
                let n = if q.as_str().is_empty() {
                    0
                } else {
                    copy_mode::all_matches(&all, q.as_str()).len()
                };
                // The prompt says its aim: `/` walks down, `?` walks up —
                // a prompt painted `/` while Enter would jump up lies
                // about the hand (one meaning per glyph).
                let prefix = if ui.copy_search_back {
                    "copy ▏ ?"
                } else {
                    "copy ▏ /"
                };
                f.render_widget(
                    Line::from(crate::filter_line::filter_line_spans(
                        prefix,
                        q,
                        // The hint yields whole segments for the columns the
                        // prefix, the caret and the query's floor leave free:
                        // the `⌕ n` count and `esc cancel` keep theirs (state
                        // first, the way out always) — the static hint clipped
                        // to `esc ca` on the 34-column line of 60×16 (wave
                        // 950, the copy footer's own class one branch below).
                        &format!(
                            "  {}",
                            crate::copy_mode::search_hint(
                                (input_area.width as usize)
                                    .saturating_sub(prefix.chars().count())
                                    .saturating_sub(1) // the caret column
                                    .saturating_sub(2) // the pad above
                                    .saturating_sub(3), // the query's floor
                                n,
                                !q.as_str().is_empty(),
                                ui.copy_search_back
                            )
                        ),
                        input_area.width,
                        true,
                    )),
                    input_area,
                );
            } else {
                let hit = ui
                    .copy_hit
                    .map_or(String::new(), |(i, n)| format!("  ⌕ {}/{}", i + 1, n));
                // The hit indicator rides FIRST: the state must not clip
                // (wave-75 live find: the jump landed, the operator never
                // saw where). The KEY LIST then sizes to what the line
                // actually fits (wave-647 live find: the full list clipped
                // its tail at the STANDARD 150×44 and `esc exit` — the way
                // out — was invisible).
                let budget = (input_area.width as usize)
                    .saturating_sub(6) // the `copy ▏` prefix
                    .saturating_sub(hit.chars().count());
                f.render_widget(
                    Line::from(vec![
                        Span::styled("copy ▏", Style::new().fg(PAL.accent).bold()),
                        Span::styled(hit, Style::new().fg(PAL.accent)),
                        Span::styled(
                            // A tier that fits rides whole; a tier wider than
                            // the line yields WHOLE SEGMENTS with `esc exit`
                            // kept (wave 950, live at 60×16: the MIN tier is
                            // 36 columns on a 34-column line and the raw
                            // paint cut the exit invisible — `…y yank ·`).
                            crate::copy_mode::footer_line(budget),
                            Style::new().fg(PAL.subtext),
                        ),
                    ]),
                    input_area,
                );
            }
        } else if let Some(view) = ui.hist.search_state() {
            // The reverse search owns the row (readline's `reverse-i-search`):
            // the candidate rides the editor window — what ⏎ recalls — and
            // the needle and its counter ride the tail. The target and the
            // send-hint yield while it is open: `⏎ send` / `esc clear` would
            // lie about what the keys do here (the 773 rule).
            let counter = if view.candidate.is_some() {
                view.counter
                    .map(|(i, n)| format!(" · {i} of {n}"))
                    .unwrap_or_default()
            } else {
                " · no match".to_string()
            };
            let spans = compose_search_spans(
                view.candidate.as_deref(),
                &view.needle,
                &counter,
                input_area.width,
            );
            f.render_widget(Line::from(spans), input_area);
        } else {
            let spans = compose_input_spans(&ui.input, &to, &hint, input_area.width);
            f.render_widget(Line::from(spans), input_area);
        }
    }
}

/// The scrollback scrollbar's thumb geometry, pure: `(thumb_top, thumb_len)`
/// measured from the track's top, or None when there is no track — a buffer
/// that fits the viewport (max_scroll 0) promises nothing. `scroll` is the
/// distance from the live bottom (0 = following the agent), so a console
/// scrolled all the way up pins the thumb at the track's top and the live
/// end parks it at the track's bottom edge; the len is the viewport's share
/// of the whole buffer, never under one cell and never over the track.
/// Same arithmetic herdr's scrollbar rides.
pub(crate) fn scrollbar_thumb(
    scroll: u16,
    max_scroll: u16,
    viewport_h: usize,
    track_h: usize,
    total: usize,
) -> Option<(usize, usize)> {
    if max_scroll == 0 || track_h == 0 {
        return None;
    }
    let thumb_len = scrollbar_thumb_len(viewport_h, track_h, total);
    let scrolled = (max_scroll - scroll) as usize;
    let thumb_top = (scrolled * (track_h - thumb_len)) / max_scroll as usize;
    Some((thumb_top, thumb_len))
}

/// The thumb's length on the track: the viewport's share of the whole
/// buffer, never under one cell and never over the track (the paint's
/// own arithmetic — the drag reads it back through
/// [`scrollbar_scroll_for_thumb_top`]).
pub(crate) fn scrollbar_thumb_len(viewport_h: usize, track_h: usize, total: usize) -> usize {
    ((viewport_h * track_h) / total.max(1)).max(1).min(track_h)
}

/// The scrub's inverse map: the scroll distance (from the live bottom)
/// that parks the thumb's TOP at `thumb_top` on the track — the same
/// arithmetic [`scrollbar_thumb`] rides, run backwards. A thumb at the
/// track's top is the buffer's top (`max_scroll`), at its bottom the live
/// bottom (0); ends and middles clamp to the buffer, so a scrub can never
/// point past the frame's own depth. Lossy by one viewport-to-track step
/// when the buffer is short (integer division) — the thumb granularity,
/// not a lie.
pub(crate) fn scrollbar_scroll_for_thumb_top(
    thumb_top: usize,
    thumb_len: usize,
    track_h: usize,
    max_scroll: u16,
) -> u16 {
    if max_scroll == 0 || track_h <= thumb_len {
        return 0;
    }
    let top = thumb_top.min(track_h - thumb_len);
    let scrolled = (top * max_scroll as usize) / (track_h - thumb_len);
    (max_scroll as usize - scrolled.min(max_scroll as usize)) as u16
}

/// The scrolled read's place, kept against the fresh frame (herdr's
/// "stays pinned when you navigate into history"): a captured frame is the
/// pane's LAST lines — every fresh capture rotates the top forward — while
/// `scroll` is a distance FROM THE BOTTOM, so landing a frame with the raw
/// distance slides the window over the very rows the operator is reading.
/// The anchor is the old viewport's rows as TEXT: found in the fresh frame,
/// that content keeps its screen rows (the bottom distance grows by the
/// lines the agent printed underneath). Repeated rows (shell prompts) ride
/// the occurrence closest to the expected spot. The anchor dies honestly
/// when the reading spot left the wire's memory entirely: the oldest
/// surviving rows (the frame's top) are the closest place. Pure — pinned by
/// tests.
pub(crate) fn pinned_scroll(old: &str, new: &str, old_scroll: u16, viewport_h: u16) -> u16 {
    let vh = viewport_h.max(1) as usize;
    let old_lines: Vec<&str> = old.lines().collect();
    let new_lines: Vec<&str> = new.lines().collect();
    let old_total = old_lines.len();
    let new_total = new_lines.len();
    // The window the operator sees right now (the paint's own arithmetic:
    // end = total - scroll, the rows above it).
    let scroll = (old_scroll as usize).min(old_total.saturating_sub(vh));
    let end_old = old_total - scroll;
    let top_old = end_old.saturating_sub(vh);
    let window = &old_lines[top_old..end_old];
    let max_new = new_total.saturating_sub(vh);
    // The anchor must be a FULL viewport: a shorter old frame cannot be
    // scrolled at all — nothing to pin, follow live (zero).
    if window.len() != vh || vh == 0 {
        return 0;
    }
    // The fresh frame's expected spot of the same content: the frame grows
    // by the appended lines (short buffers) or rotates forward under the
    // capture cap — the closest occurrence wins either way.
    let expected = top_old + new_total.saturating_sub(old_total);
    let mut pinned = usize::MAX;
    let mut best_dist = usize::MAX;
    for j in 0..=max_new {
        if &new_lines[j..j + vh] == window {
            let dist = expected.abs_diff(j);
            if dist < best_dist {
                best_dist = dist;
                pinned = j;
            }
        }
    }
    if pinned == usize::MAX {
        return max_new as u16; // the anchor left the wire's memory
    }
    (new_total - pinned - vh) as u16
}

/// The compose input line's spans: the editor's VIEWPORT (the cursor stays
/// visible however long the line grows), the bar-cursor at its position,
/// then `→ target` and the hints — which keep their columns instead of
/// being pushed off the edge by a long line (the old render clipped them
/// silently: a long prompt hid WHERE the line goes). Pure — pinned by
/// tests.
pub(crate) fn compose_input_spans(
    input: &crate::text_editor::TextEditor,
    to: &str,
    hint: &str,
    width: u16,
) -> Vec<Span<'static>> {
    let prefix = "input ▏ ";
    let to_span = format!(" {to}");
    // The suffix budget speaks DISPLAY COLUMNS (wave 938): the target is
    // an operator-typed name — a CJK glyph is one char, two cells, and a
    // char-counted suffix gave the editor a too-wide window whose paint
    // clipped these very hints (`→ target` hid WHERE the line goes).
    let suffixes = unicode_width::UnicodeWidthStr::width(to_span.as_str())
        + unicode_width::UnicodeWidthStr::width(hint);
    let vis_width = width
        .saturating_sub(prefix.chars().count() as u16)
        .saturating_sub(suffixes.min(usize::from(width)) as u16)
        // The ▍ glyph is a column of the painted line — budget it (the
        // caret-glyph rule, wave 813).
        .saturating_sub(1)
        .max(3);
    let (vis, off) = input.viewport(vis_width);
    let off = off as usize;
    let left = vis[..off].to_string();
    let right = vis[off..].to_string();
    let mut spans = vec![
        Span::styled(prefix, Style::new().fg(PAL.accent)),
        Span::raw(left),
        Span::styled("▍", Style::new().fg(PAL.accent)),
        Span::raw(right),
        Span::styled(to_span, Style::new().fg(PAL.subtext)),
        Span::styled(hint.to_string(), Style::new().fg(PAL.subtext)),
    ];
    spans.retain(|s| !s.content.is_empty());
    spans
}

/// The compose row while the history search owns it (readline's
/// `reverse-i-search`): the candidate line rides the editor window (the
/// caret at its end, exactly where ⏎ lands it), then the tag, the needle
/// (a TAIL window — the caret is always at the needle's end, the newest
/// letters must stay visible) and the counter (` · 1 of 3`, or the honest
/// ` · no match`). Pure — pinned. The candidate's floor is the 939 rule:
/// the window never vanishes, and at degenerate widths the needle window
/// yields first (the candidate is what ⏎ recalls — it is the essential).
pub(crate) fn compose_search_spans(
    candidate: Option<&str>,
    needle: &str,
    counter: &str,
    width: u16,
) -> Vec<Span<'static>> {
    let prefix = "input ▏ ";
    let tag = " (reverse-i-search) ";
    let fixed = prefix.chars().count() + tag.chars().count();
    let counter_w = unicode_width::UnicodeWidthStr::width(counter);
    // The needle window: whole needle when it fits, else its tail (24
    // columns is a generous needle; longer ones drop their head — the
    // tail is what the caret touches).
    let needle_w = unicode_width::UnicodeWidthStr::width(needle).min(24);
    let cand_w = (width as usize)
        .saturating_sub(fixed + counter_w + needle_w + 1)
        .max(3);
    let (vis, off) = match candidate {
        Some(line) => crate::text_editor::TextEditor::from(line).viewport(cand_w as u16),
        None => (String::new(), 0),
    };
    let off = usize::from(off).min(vis.len());
    // The needle's tail: drop whole chars from the head while it overruns
    // its window (a byte-slice would cut a Cyrillic needle into garbage).
    let mut needle_vis = needle.to_string();
    while unicode_width::UnicodeWidthStr::width(needle_vis.as_str()) > needle_w {
        needle_vis.remove(0);
    }
    let mut spans = vec![
        Span::styled(prefix, Style::new().fg(PAL.accent)),
        Span::raw(vis[..off].to_string()),
        Span::styled("▍", Style::new().fg(PAL.accent)),
        Span::raw(vis[off..].to_string()),
        Span::styled(tag, Style::new().fg(PAL.accent)),
        Span::raw(needle_vis),
        Span::styled(counter.to_string(), Style::new().fg(PAL.subtext)),
    ];
    spans.retain(|s| !s.content.is_empty());
    spans
}

/// The columns the compose hint's WORDS may paint (its 3-column gap rides
/// outside): the row minus the prefix, the target, the caret's column, the
/// editor window's floor (3) and the gap — without the floor+gap reserve
/// the row overran its frame at narrow geometry and the frame clipped the
/// hint's tail (`⏎ s` at 60×16 with the long no-pane target; wave 939's
/// live pass). Pure — pinned.
pub(crate) fn compose_avail(area_w: u16, to: &str) -> usize {
    (area_w as usize)
        .saturating_sub("input ▏ ".chars().count())
        .saturating_sub(unicode_width::UnicodeWidthStr::width(
            format!(" {to}").as_str(),
        ))
        // the caret's column + the editor window's 3-column floor
        .saturating_sub(4)
        // the hint's own leading gap (it rides outside the verb measure)
        .saturating_sub(3)
}

/// The compose line's hint: ` · `-joined segments that YIELD WHOLE from the
/// tail (`ui::verbs_line`, the 741 rule — a clipped hint is a lie about the
/// keys; found live at 60×16: `⏎ send ·` on the row with `esc clear` cut
/// off mid-segment, wave 939). `avail` is the columns the hint may paint
/// (the row minus the prefix, the target and the caret); the standard
/// frame rides the full list byte-for-byte, a narrow frame drops the least
/// important words first — never a half. The leading three spaces are the
/// hint's own gap and ride every level. `has_hist` is the walk ACTING on
/// the shown line — the ring holds lines AND the line carries text: on an
/// empty line the arrows are the fleet's (the 852 regime), so a history
/// word there lies against the view footer's own `↑↓ agent` (the 773
/// rule; found live in the 1174 strip pass). `has_ring` is the reverse
/// search existing at all — ctrl+r reads the ring on an EMPTY line too,
/// so its word rides wherever the ring holds lines and never where the
/// ring is empty (the 838 rule: a verb that swallows is not advertised).
pub(crate) fn compose_hint(scroll: u16, has_hist: bool, has_ring: bool, avail: usize) -> String {
    let segments: Vec<String> = if scroll > 0 {
        let mut v = vec![
            format!("scrolled -{scroll}"),
            "end/ctrl+e live".to_string(),
            "type to send".to_string(),
        ];
        if has_ring {
            v.push("ctrl+r search".to_string());
        }
        v
    } else if has_hist {
        let v = vec![
            "⏎ send".to_string(),
            "esc clear".to_string(),
            "↑↓ history".to_string(),
            // has_hist implies the ring holds lines — the search word
            // always rides next to the walk's own.
            "ctrl+r search".to_string(),
            "ctrl+t direct".to_string(),
            "ctrl+v paste".to_string(),
        ];
        v
    } else {
        let mut v = vec!["⏎ send".to_string(), "esc clear".to_string()];
        if has_ring {
            v.push("ctrl+r search".to_string());
        }
        v.extend([
            "ctrl+t direct".to_string(),
            "PgUp scroll".to_string(),
            "ctrl+v paste".to_string(),
        ]);
        v
    };
    format!("   {}", crate::ui::verbs_line(avail, &segments, 0))
}

/// The direct-mode hint yields by the same rule (its first segment — how
/// the keys route — is the essential and is monolithic on purpose: a half
/// sentence routes nowhere).
pub(crate) fn direct_hint(avail: usize) -> String {
    let segments = [
        "keys+mouse go to the agent".to_string(),
        "ctrl+t compose".to_string(),
        "ctrl+q quit".to_string(),
    ];
    format!("   {}", crate::ui::verbs_line(avail, &segments, 0))
}

/// One row of the screen view's needs-you box: `!! <name>` — the red
/// essential. The hand does NOT ride the row: the gloss "(2: workflows, y)"
/// was verdict-level words living per-row, and the arithmetic never let
/// them speak — the box is FIXED at 26 columns (budget 24), so the
/// 19-column gloss fit only names of ≤ 2 columns: dead words at every
/// real width, and the render test's "no fragment" check passed vacuously.
/// The hand moved to the box's TITLE (the 862 vocabulary — verbs in the
/// title of the surface where they act, the inbox's `⏎ open · s send`):
/// one mouth, always visible, any name length. The 648 rule stays honest
/// from the other side — nothing per-row to clip.
pub(crate) fn needs_you_row(name: &str) -> Vec<Span<'static>> {
    vec![
        Span::styled("!! ", Style::new().fg(PAL.red).bold()),
        Span::styled(name.to_string(), Style::new().fg(PAL.red).bold()),
    ]
}

/// How many parked names the needs-you box shows and how many it hides. The
/// box is `inner_h` rows tall; when more runs are parked than fit, the last
/// inner row becomes the disclosure `… +N more — [2]` (the wave-8 pattern):
/// a silently clipped fifth name is a lie by omission — the operator sees
/// four rows for five alarms. The mouse mapping (mouse.rs) shares this
/// function, so a click can only ever land on a row the box actually
/// paints.
pub(crate) fn needs_you_visible(inner_h: usize, total: usize) -> (usize, usize) {
    if total <= inner_h {
        (total, 0)
    } else {
        (inner_h.saturating_sub(1), total - inner_h + 1)
    }
}

/// The disclosure row's text: how many are hidden and the view that shows
/// them. One source with the render and the mouse.
pub(crate) fn needs_you_more_label(more: usize) -> String {
    format!("… +{more} more — [2]")
}

// --- workflows view ------------------------------------------------------

#[cfg(test)]
mod render_tests {
    use super::*;
    use crate::copy_mode::CopyState;
    use crate::ui::direct_mode_tests::{agent, ui_with_engine};
    use ratatui::style::Modifier;

    /// The hover underline splits the row at the span's char boundaries
    /// and underlines nothing but the link (one visual device, one
    /// meaning). Out-of-range ends clamp — the render must never panic on
    /// a span that outlived its row's text.
    #[test]
    fn the_underline_splits_the_row_at_the_span_boundaries() {
        let spans = underlined_row("see https://a.b/c here", 4, 17);
        assert_eq!(spans.len(), 3, "before / link / after");
        assert_eq!(spans[0].content.as_ref(), "see ");
        assert_eq!(spans[1].content.as_ref(), "https://a.b/c");
        assert!(
            spans[1].style.add_modifier.contains(Modifier::UNDERLINED),
            "the link speaks underline"
        );
        assert!(
            !spans[0].style.add_modifier.contains(Modifier::UNDERLINED)
                && !spans[2].style.add_modifier.contains(Modifier::UNDERLINED),
            "the prose stays raw"
        );
        assert_eq!(spans[2].content.as_ref(), " here");
        // Clamps: a stale span against a shorter row stays inside.
        let clamped = underlined_row("short", 2, 99);
        assert_eq!(clamped[1].content.as_ref(), "ort");
        // Wide glyphs: the span counts chars, the paint rides the same
        // currency (the 933 law) — 2 wide glyphs + " https://a.b" → the
        // link is chars 3..14.
        let wide = underlined_row(&format!("{} https://a.b", "日".repeat(2)), 3, 14);
        assert_eq!(wide[1].content.as_ref(), "https://a.b");
    }

    /// The hint leaves the window its floor (wave 939's live pass): at the
    /// no-pane 60×16 geometry the old avail let the hint paint into the
    /// editor window's 3-column minimum and the FRAME clipped the row's
    /// tail (`⏎ s`). With the floor reserved the words that do not fit
    /// yield to nothing — the row fits its frame by construction.
    #[test]
    fn the_hint_leaves_the_window_its_floor() {
        // 60×16: area 35 wide, the long no-pane target 17 columns — only
        // 3 word-columns remain, `⏎ send` (6) yields to nothing.
        assert_eq!(compose_avail(35, "no pane — ctrl+p"), 3);
        assert_eq!(
            compose_hint(0, false, false, 3),
            "   ",
            "the verb does not fit — nothing paints, no half"
        );
        // 60×16 with a pane target: the verb fits whole, gap and all.
        assert_eq!(compose_avail(35, "→ ra:bash.0"), 8);
        assert_eq!(compose_hint(0, false, false, 8), "   ⏎ send");
        // The standard 150×44 frame: the full list (unchanged display).
        assert_eq!(
            compose_avail(125, "→ ra:bash.0"),
            98,
            "the full hint (51) rides whole"
        );
    }

    /// The compose hint rides WHOLE at the standard frame (wave 939): the
    /// yielding must not move a word on the habitual 150-wide row.
    #[test]
    fn the_compose_hint_rides_whole_at_the_standard_frame() {
        assert_eq!(
            compose_hint(0, false, false, 200),
            "   ⏎ send · esc clear · ctrl+t direct · PgUp scroll · ctrl+v paste"
        );
        assert_eq!(
            compose_hint(0, true, true, 200),
            "   ⏎ send · esc clear · ↑↓ history · ctrl+r search · ctrl+t direct · ctrl+v paste"
        );
    }

    /// The reverse-search word speaks WHERE THE RING EXISTS — ctrl+r reads
    /// the sent ring on an EMPTY line too (the 852 regime gates the walk's
    /// `↑↓ history`, not the search), and an empty ring never advertises a
    /// verb that swallows (the 838 rule).
    #[test]
    fn the_search_word_speaks_where_the_ring_exists() {
        // Ring empty: no word on either line state.
        assert_eq!(
            compose_hint(0, false, false, 200),
            "   ⏎ send · esc clear · ctrl+t direct · PgUp scroll · ctrl+v paste"
        );
        // Ring holds lines, line empty: the search word rides (the walk's
        // does not — the arrows are the fleet's).
        assert_eq!(
            compose_hint(0, false, true, 200),
            "   ⏎ send · esc clear · ctrl+r search · ctrl+t direct · PgUp scroll · ctrl+v paste"
        );
        // Ring holds lines, text in the line: both words ride.
        assert_eq!(
            compose_hint(0, true, true, 200),
            "   ⏎ send · esc clear · ↑↓ history · ctrl+r search · ctrl+t direct · ctrl+v paste"
        );
    }

    /// The hint yields whole segments when narrow (the 741 rule on the
    /// compose row, wave 939): every visible piece is one of the hint's
    /// own segments — `⏎ send ·` with the rest cut off mid-word was the
    /// live find. The floor is the primary verb; nothing fits, nothing
    /// paints (honest empty).
    #[test]
    fn the_compose_hint_yields_whole_segments_when_narrow() {
        let full = ["⏎ send", "esc clear", "ctrl+t direct", "PgUp scroll"];
        let mid = compose_hint(0, false, false, 20);
        assert_eq!(mid, "   ⏎ send · esc clear", "the tail yields first: {mid}");
        for piece in mid.trim().split(" · ") {
            assert!(
                full.contains(&piece),
                "no half segments on the row: `{piece}`"
            );
        }
        assert_eq!(
            compose_hint(0, false, false, 8),
            "   ⏎ send",
            "the floor: the verb"
        );
        assert_eq!(
            compose_hint(0, false, false, 2),
            "   ",
            "nothing fits — nothing paints (honest empty)"
        );
    }

    /// The scrolled hint's first segment carries the NUMBER: `scrolled -40`
    /// rides whole with the live verb, the least important words yield.
    #[test]
    fn the_scrolled_hint_carries_its_number_whole() {
        let hint = compose_hint(40, false, false, 30);
        assert_eq!(hint, "   scrolled -40 · end/ctrl+e live", "{hint}");
        // The search word rides the scrolled row too when the ring exists.
        assert_eq!(
            compose_hint(40, false, true, 200),
            "   scrolled -40 · end/ctrl+e live · type to send · ctrl+r search"
        );
    }

    /// The direct-mode hint yields by the same rule (wave 939): the full
    /// list byte-for-byte at the standard frame; narrow keeps the routing
    /// sentence or nothing — never a half of it.
    #[test]
    fn the_direct_hint_yields_whole_too() {
        assert_eq!(
            direct_hint(200),
            "   keys+mouse go to the agent · ctrl+t compose · ctrl+q quit"
        );
        assert_eq!(
            direct_hint(40),
            "   keys+mouse go to the agent",
            "the routing sentence stays whole"
        );
        assert_eq!(direct_hint(20), "   ", "a half sentence routes nowhere");
    }

    /// The compose row holds its width ON a wide line (wave 938): a CJK
    /// target name counts two cells per glyph — the old char-counted
    /// suffix gave the editor a too-wide window and the painted row
    /// clipped its own hints (`→ target` hid WHERE the line goes). The
    /// whole span run fits the width by construction, hint last.
    #[test]
    fn the_compose_row_holds_its_width_on_a_wide_target() {
        let input = crate::text_editor::TextEditor::new(&"日".repeat(40), false); // 80 cells
        let spans = compose_input_spans(&input, &"日".repeat(4), " · ⏎ send", 60);
        let painted: usize = spans
            .iter()
            .map(|s| unicode_width::UnicodeWidthStr::width(s.content.as_ref()))
            .sum();
        assert!(painted <= 60, "the compose row holds its width: {painted}");
        assert_eq!(
            spans.last().map(|s| s.content.as_ref()),
            Some(" · ⏎ send"),
            "the hint keeps its columns"
        );
    }

    /// Wave 703 (live find): the strip mark must stay OUTSIDE the wave-2
    /// state alphabet — `●` means working on every pane row, so the agents
    /// strip (capability: autonomous) wears `↻` instead. Pin the glyph and
    /// the cross-language guard.
    #[test]
    fn the_agents_strip_dot_is_not_the_state_language() {
        assert_eq!(
            strip_dot(true),
            "↻",
            "autonomous is a capability, not a state"
        );
        assert_eq!(strip_dot(false), "·", "a plain peer carries no mark");
        for state_glyph in ["●", "◐", "✓", "✝"] {
            assert_ne!(
                strip_dot(true),
                state_glyph,
                "one glyph, one meaning: {state_glyph} is a per-pane STATE — the strip must not borrow it"
            );
        }
    }

    /// Wave 1410: the sidebar's agent row carries the panes' aggregate
    /// word — the glance that answers "who asks me" without flipping away.
    /// The glyph rides its own slot BEFORE the capability dot (the 703
    /// language untouched) and speaks in the state's color.
    #[test]
    fn the_sidebar_agent_row_carries_the_panes_aggregate_word() {
        let spans = sidebar_agent_row(1, "ra2", true, Some(AgentState::Waiting), false);
        let line: String = spans.iter().map(|s| s.content.clone()).collect();
        assert!(
            line.contains(" ◐"),
            "the aggregate glyph rides the row: {line}"
        );
        assert!(
            line.ends_with(" ↻"),
            "the capability dot keeps its trailing slot: {line}"
        );
        assert_eq!(
            line, " 1 ra2 ◐ ↻",
            "number, name, aggregate, capability — in that order: {line}"
        );
        // The glyph speaks in the state's own color (the strip's grammar).
        let glyph = spans
            .iter()
            .find(|s| s.content.contains("◐"))
            .expect("the glyph span exists");
        assert_eq!(
            glyph.style.fg,
            Some(crate::ui::state_color(AgentState::Waiting))
        );
    }

    /// Honest absence (the 153/154 law): an agent with no seen pane says
    /// NOTHING — no glyph, never a fake `✓`; the capability dot still
    /// paints (the row keeps its 703 signature).
    #[test]
    fn the_sidebar_agent_row_stays_honest_without_a_seen_pane() {
        let spans = sidebar_agent_row(2, "local", false, None, false);
        let line: String = spans.iter().map(|s| s.content.clone()).collect();
        assert_eq!(
            line, " 2 local ·",
            "no seen pane — no state glyph, the dot alone: {line}"
        );
        for state_glyph in ["●", "◐", "✓", "✝"] {
            assert!(
                !line.contains(state_glyph),
                "honest absence never borrows {state_glyph}: {line}"
            );
        }
    }

    /// The marks survive a long host name: the name shortens to its
    /// budget so the aggregate glyph and the dot always paint (a clipped
    /// glyph would hide the question exactly on the hosts that matter).
    #[test]
    fn the_sidebar_row_keeps_its_marks_on_a_long_name() {
        let long = "a-very-long-host-name-beyond-the-box";
        let spans = sidebar_agent_row(3, long, true, Some(AgentState::Dead), false);
        let line: String = spans.iter().map(|s| s.content.clone()).collect();
        assert!(line.contains(" ✝"), "the death glyph survives: {line}");
        assert!(line.ends_with(" ↻"), "the capability dot survives: {line}");
        let painted: usize = spans
            .iter()
            .map(|s| unicode_width::UnicodeWidthStr::width(s.content.as_ref()))
            .sum();
        assert!(painted <= 24, "the row holds the 24-column box: {painted}");
    }

    /// Wave 914: twins are tellable apart ON the rows — the row's word
    /// carries the id8 when the name is ambiguous in the roster; a unique
    /// name stays clean (there the id is noise, the name IS the address).
    /// The id8 is chars-sliced: a multibyte id must not panic on the render
    /// path (the 738 byte-slice class). Neutralize row_name to the plain
    /// name and the twin legs fail.
    #[test]
    fn row_name_marks_twins_and_keeps_unique_names_clean() {
        let mut twin_b = agent("local");
        twin_b.id = "твин-b".into(); // multibyte: a byte-slice would panic
        let roster = vec![agent("kkk"), agent("local"), twin_b];
        assert_eq!(
            row_name("kkk", "id-kkk", &roster),
            "kkk",
            "a unique name stays clean — no id noise"
        );
        assert_eq!(
            row_name("local", "443a8ec9-7126", &roster),
            "local (443a8ec9)",
            "twins carry the id8 on the row"
        );
        assert_eq!(
            row_name("local", "твин-b", &roster),
            "local (твин-b)",
            "a multibyte id rides the chars-slice — no panic, whole word"
        );
        // Wave 1292, the §5 law total: the twin's id8 is a DISPLAY word —
        // a non-drover peer's id passes no border of ours, so the display
        // mouth cleans it itself (ANSI goes whole, clean before the cut —
        // the honest chars survive the slice).
        assert_eq!(
            row_name("local", "\u{1b}[31mred-12", &roster),
            "local (red-12)",
            "no escape rides the twin's id8: bytes to a span all the same"
        );
    }

    /// Wave 650 (live find, NEEDS YOU under load) finished by wave 984:
    /// the per-row gloss "(2: workflows, y)" was DEAD WORDS — the box is
    /// fixed at 26 columns (budget 24) and the 19-column gloss fit only
    /// names of ≤ 2 columns, so no real name ever carried the hand (the
    /// "full gloss fits" line of the old test used budget 40 — a geometry
    /// that does not exist). The hand moved to the box TITLE, the rows are
    /// the red essential at any width.
    #[test]
    fn needs_you_rows_carry_the_name_and_the_title_carries_the_hand() {
        // The stand's box budget: 26 - 2 borders = 24. The row is the name,
        // whole, at any width — no gloss to clip, no budget arithmetic.
        let s: String = needs_you_row("w650m")
            .iter()
            .map(|s| s.content.as_ref())
            .collect();
        assert_eq!(s, "!! w650m", "the essential rides whole: {s}");
        assert!(!s.contains("(2:"), "the dead gloss never returns: {s}");
        // Starving: the alarm name alone never drops, never panics.
        let s: String = needs_you_row("w")
            .iter()
            .map(|s| s.content.as_ref())
            .collect();
        assert_eq!(s, "!! w", "the name survives any box: {s}");
    }

    /// The hand's words (983's law, box side): the title speaks the same
    /// place and keys the toast does ("[2] then n·y"), contracted by the
    /// 874 rule — the connective is the only thing that gave.
    #[test]
    fn the_needs_you_title_speaks_the_hand() {
        let (mut ui, _cap) = ui_with_engine();
        let now = drover_core::now_ms();
        let wf = drover_core::workflow::Workflow {
            id: "box".into(),
            name: "w985box".into(),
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
        let board = ui.board.blocking_read().clone();
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 44)).unwrap();
        let area = ratatui::layout::Rect::new(0, 0, 150, 44);
        term.draw(|f| render_screen(f, &board, &mut ui, area))
            .unwrap();
        let buf = term.backend().buffer();
        let s: String = (0..44)
            .map(|y| (0..150).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            s.contains(" needs you — [2] n·y "),
            "the box title speaks the hand at the stand's own geometry: {s}"
        );
        assert!(s.contains("!! w985box"), "the red row rides: {s}");
        assert!(
            !s.contains("(2: workflows,"),
            "the dead per-row gloss never returns: {s}"
        );
    }

    /// Wave 651 (live find, deeper load): the box is four rows tall — a
    /// FIFTH parked run clipped silently (four rows for five alarms is a lie
    /// by omission). Past the cap the last inner row is the disclosure
    /// `… +N more — [2]`; the pure cap and the painted result pin both.
    #[test]
    fn needs_you_visible_caps_and_discloses() {
        assert_eq!(needs_you_visible(4, 4), (4, 0), "four fit exactly");
        assert_eq!(
            needs_you_visible(4, 5),
            (3, 2),
            "the disclosure row eats one inner row"
        );
        assert_eq!(needs_you_visible(4, 1), (1, 0));
        assert_eq!(needs_you_visible(4, 0), (0, 0));
        assert_eq!(needs_you_more_label(2), "… +2 more — [2]");
    }

    #[test]
    fn needs_you_box_discloses_what_it_cannot_show() {
        let (mut ui, _cap) = ui_with_engine();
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
                mk("a", "w651a"),
                mk("b", "w651b"),
                mk("c", "w651c"),
                mk("d", "w651d"),
                mk("e", "w651e"),
            ];
        }
        let board = ui.board.blocking_read().clone();
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 44)).unwrap();
        let area = ratatui::layout::Rect::new(0, 0, 150, 44);
        term.draw(|f| render_screen(f, &board, &mut ui, area))
            .unwrap();
        let buf = term.backend().buffer();
        let s: String = (0..44)
            .map(|y| (0..150).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        for name in ["w651a", "w651b", "w651c"] {
            assert!(s.contains(&format!("!! {name}")), "{name} renders: {s}");
        }
        assert!(
            !s.contains("w651d") && !s.contains("w651e"),
            "the hidden runs are not painted as if shown: {s}"
        );
        assert!(
            s.contains("+2 more — [2]"),
            "the disclosure names the count and the view: {s}"
        );
    }

    /// The load pin: four parked runs at once (the wave-650 stand) — the box
    /// carries every red name and NOT ONE clipped gloss fragment.
    /// Wave 796: the `/` prompt line renders through the family renderer —
    /// the caret rides ITS position (the old render glued the glyph to the
    /// END of a caretless String), the `⌕ n` counter counts the CURRENT
    /// query's hits live, and the hint keeps its columns on a long query.
    #[test]
    fn the_copy_prompt_line_rides_the_caret_and_counts_live() {
        let (mut ui, _cap) = ui_with_engine();
        ui.screen = (0..30)
            .map(|i| format!("row {i} padding"))
            .collect::<Vec<_>>()
            .join("\n");
        ui.screen_h = 5;
        ui.copy = Some(CopyState::default());
        let mut q = crate::text_editor::TextEditor::default();
        q.insert("row 2");
        q.set_cursor("row".len());
        ui.copy_search = Some(q);
        let board = ui.board.blocking_read().clone();
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 44)).unwrap();
        let area = ratatui::layout::Rect::new(0, 0, 150, 44);
        term.draw(|f| render_screen(f, &board, &mut ui, area))
            .unwrap();
        let buf = term.backend().buffer();
        let s: String = (0..44)
            .map(|y| (0..150).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(s.contains("row▕ 2"), "the caret sits mid-line: {s}");
        // "row 2" matches rows 2 and 20..29 = 11 hits, counted LIVE while
        // the query is still being typed.
        assert!(s.contains("⌕ 11 ·"), "the live counter: {s}");
        assert!(s.contains("⏎ jump · esc cancel"), "the hint: {s}");
        // A long query windows; the hint keeps its columns.
        let long = crate::text_editor::TextEditor::new("фильтр-экрана-".repeat(10).as_str(), false);
        ui.copy_search = Some(long);
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 44)).unwrap();
        term.draw(|f| render_screen(f, &board, &mut ui, area))
            .unwrap();
        let buf = term.backend().buffer();
        let s: String = (0..44)
            .map(|y| (0..150).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            s.contains("⌕ 0 · ⏎ jump · esc cancel"),
            "the counter is honest and the hint keeps its place: {s}"
        );
    }

    /// The backward prompt (`?`) paints its aim: the prefix says `copy ▏ ?`
    /// and the hint sells `⌕? n · ⏎ jump up` — a prompt painted `/` while
    /// Enter would walk up lies about the hand (one meaning per glyph).
    #[test]
    fn the_backward_prompt_paints_its_upward_aim() {
        let (mut ui, _cap) = ui_with_engine();
        ui.screen = (0..30)
            .map(|i| format!("row {i} padding"))
            .collect::<Vec<_>>()
            .join("\n");
        ui.screen_h = 5;
        ui.copy = Some(CopyState::default());
        ui.copy_search_back = true;
        let mut q = crate::text_editor::TextEditor::default();
        q.insert("row 2");
        ui.copy_search = Some(q);
        let board = ui.board.blocking_read().clone();
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 44)).unwrap();
        let area = ratatui::layout::Rect::new(0, 0, 150, 44);
        term.draw(|f| render_screen(f, &board, &mut ui, area))
            .unwrap();
        let buf = term.backend().buffer();
        let s: String = (0..44)
            .map(|y| (0..150).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(s.contains("copy ▏ ?"), "the prefix names the aim: {s}");
        assert!(
            !s.contains("copy ▏ /"),
            "the forward glyph must not lie: {s}"
        );
        assert!(
            s.contains("⌕? 11 · ⏎ jump up"),
            "the count carries the glyph and the verb says up: {s}"
        );
    }

    /// The screen is a live mirror over a FIXED-SIZE pane (the peer's tmux
    /// picks the geometry, the console cannot resize it). A pane row wider
    /// than the viewport must CROP, not re-wrap: the old render handed the
    /// pre-windowed buffer to a wrapping Paragraph — one wide row became
    /// several display rows, the visible bottom fell rows behind the truth
    /// and the agent's PROMPT (the live bottom, scroll=0's whole point)
    /// sat under the fold while the title kept saying bottom. The math
    /// here was always logical (scroll, scrollbar, copy cursor, the mouse
    /// row map); now the paint is too, and the crop states itself with
    /// the family's x-word. Found live (150×44 console, peer pane resized
    /// to 140 columns — the prompt vanished from the console while the
    /// pane's own tmux showed it).
    #[test]
    fn the_wide_pane_row_crops_and_the_live_bottom_stays_in_frame() {
        let (mut ui, _cap) = ui_with_engine();
        // 45 short rows + one 143-char row + the prompt row — the last
        // window (39 rows at 150×44) carries the wide row and the prompt.
        let mut rows: Vec<String> = (0..45).map(|i| format!("row {i}")).collect();
        rows.push(format!("HEAD{}TAIL-ICON", "m".repeat(130))); // 143 chars
        rows.push("agent@host:~$".into()); // the live bottom
        ui.screen = rows.join("\n");
        let board = ui.board.blocking_read().clone();
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 44)).unwrap();
        let area = ratatui::layout::Rect::new(0, 0, 150, 44);
        term.draw(|f| render_screen(f, &board, &mut ui, area))
            .unwrap();
        let buf = term.backend().buffer();
        let s: String = (0..44)
            .map(|y| (0..150).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            s.contains("agent@host:~$"),
            "THE pin: the live bottom is in frame over a wide pane row: {s}"
        );
        assert!(s.contains("HEAD"), "the wide row paints (cropped): {s}");
        assert!(
            !s.contains("TAIL-ICON"),
            "the wide row is cropped at the viewport, not wrapped into rows: {s}"
        );
        assert!(
            s.contains("x122+"),
            "the crop states itself (the family's x-word, the viewport width): {s}"
        );
    }

    /// The crop check measures DISPLAY columns (the wave-871 discipline):
    /// a wide-glyph row can exceed the viewport with FEWER chars than the
    /// viewport is wide — the char-counted check called it a fit, the title
    /// stayed silent, and the paint clipped a tail nobody was warned about
    /// (the same silence the live letter of w871 showed in the envelope
    /// detail: 100 chars = 188 columns, no x-word, `TAIL-marker` invisible,
    /// three → presses dead).
    #[test]
    fn a_wide_glyph_row_names_the_crop_even_when_its_chars_fit_the_viewport() {
        let (mut ui, _cap) = ui_with_engine();
        // 122 chars (≤ the 122-cell viewport) painting 240 columns: only
        // the column measure may call it wide.
        let mut rows: Vec<String> = (0..40).map(|i| format!("row {i}")).collect();
        rows.push(format!("{}TAIL", "中".repeat(118)));
        rows.push("agent@host:~$".into()); // the live bottom
        ui.screen = rows.join("\n");
        let board = ui.board.blocking_read().clone();
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 44)).unwrap();
        let area = ratatui::layout::Rect::new(0, 0, 150, 44);
        term.draw(|f| render_screen(f, &board, &mut ui, area))
            .unwrap();
        let buf = term.backend().buffer();
        let s: String = (0..44)
            .map(|y| (0..150).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            s.contains("agent@host:~$"),
            "the live bottom is in frame over the wide-glyph row: {s}"
        );
        assert!(
            s.contains("x122+"),
            "the crop names itself even though the char count fit: {s}"
        );
        assert!(
            !s.contains("TAIL"),
            "the wide-glyph row is cropped at the viewport, not wrapped: {s}"
        );
    }

    #[test]
    fn a_fitting_screen_keeps_the_title_quiet() {
        let (mut ui, _cap) = ui_with_engine();
        ui.screen = (0..10)
            .map(|i| format!("row {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let board = ui.board.blocking_read().clone();
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 44)).unwrap();
        let area = ratatui::layout::Rect::new(0, 0, 150, 44);
        term.draw(|f| render_screen(f, &board, &mut ui, area))
            .unwrap();
        let buf = term.backend().buffer();
        let s: String = (0..44)
            .map(|y| (0..150).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !s.contains("x122+"),
            "nothing is cropped: the title stays quiet: {s}"
        );
    }

    #[test]
    fn needs_you_box_rows_stay_whole_under_load() {
        let (mut ui, _cap) = ui_with_engine();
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
        let area = ratatui::layout::Rect::new(0, 0, 150, 44);
        term.draw(|f| render_screen(f, &board, &mut ui, area))
            .unwrap();
        let buf = term.backend().buffer();
        let s: String = (0..44)
            .map(|y| (0..150).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        for name in ["w650a", "w650b", "w650c", "w650m"] {
            assert!(s.contains(&format!("!! {name}")), "{name} renders: {s}");
        }
        assert!(
            !s.contains("(2: workflows,"),
            "no clipped gloss fragment anywhere: {s}"
        );
        assert!(s.contains("needs you"), "the box title renders: {s}");
    }

    /// The main view's renderer gets its pin (the coverage map's last
    /// zero): the sidebar, the honest no-pane placeholder and the input
    /// line all paint inside the area.
    #[test]
    fn render_screen_paints_sidebar_placeholder_and_input() {
        let backend = ratatui::backend::TestBackend::new(92, 42);
        let mut term = ratatui::Terminal::new(backend).unwrap();
        let (mut ui, _cap) = ui_with_engine();
        let board = ui.board.blocking_read().clone();
        let area = ratatui::layout::Rect::new(0, 0, 92, 42);
        term.draw(|f| render_screen(f, &board, &mut ui, area))
            .unwrap();
        let buf = term.backend().buffer();
        let s: String = (0..42)
            .map(|y| (0..92).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(s.contains("agents"), "the sidebar renders: {s}");
        assert!(s.contains("needs you"), "the needs-you box renders: {s}");
        // The harness's fake engine answers PaneList with `ra:test.0` —
        // the pane-present branch renders its box (the no-pane branch is
        // the live-only state).
        assert!(s.contains("ra:test.0"), "the pane box renders: {s}");
        assert!(s.contains("input ▏"), "the input line renders: {s}");
    }

    /// The [1] title marks twins (wave 915, row_name): two same-named hosts
    /// are tellable apart in the title — `local (twin-b) ra:test.0` — while
    /// a unique name stays clean. Neutralize the title's word back to the
    /// plain name and the twin leg fails.
    #[test]
    fn the_screen_title_marks_twins_and_keeps_unique_names_clean() {
        // The fixture's roster is one `local` (id id-local): unique — clean.
        let (mut ui, _cap) = ui_with_engine();
        let board = ui.board.blocking_read().clone();
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(92, 42)).unwrap();
        term.draw(|f| render_screen(f, &board, &mut ui, ratatui::layout::Rect::new(0, 0, 92, 42)))
            .unwrap();
        let buf = term.backend().buffer();
        let s: String = (0..42)
            .map(|y| (0..92).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            s.contains(" local ra:test.0"),
            "a unique name carries no id8: {s}"
        );
        // Twins: the title speaks the id8.
        let (mut ui, _cap) = ui_with_engine();
        let mut twin_b = agent("local");
        twin_b.id = "twin-b".into();
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![agent("local"), twin_b];
        }
        ui.agent_idx = 1;
        let board = ui.board.blocking_read().clone();
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(92, 42)).unwrap();
        term.draw(|f| render_screen(f, &board, &mut ui, ratatui::layout::Rect::new(0, 0, 92, 42)))
            .unwrap();
        let buf = term.backend().buffer();
        let s: String = (0..42)
            .map(|y| (0..92).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            s.contains(" local (twin-b) "),
            "the title names the aimed twin: {s}"
        );
    }

    /// Wave 647 (live find): the copy-mode footer's full key list clipped
    /// its tail AT THE STANDARD 150×44 — `…y yank · e`, the `esc exit`
    /// contract invisible. The key list now sizes to the line (the tier
    /// picker in copy_mode.rs): at the standard size the whole list with
    /// the exit rides one line. This is the live repro's pin.
    #[test]
    fn the_copy_footer_shows_its_exit_at_the_standard_size() {
        let backend = ratatui::backend::TestBackend::new(150, 44);
        let mut term = ratatui::Terminal::new(backend).unwrap();
        let (mut ui, _cap) = ui_with_engine();
        ui.copy = Some(CopyState::default()); // the footer renders on copy
        let board = ui.board.blocking_read().clone();
        let area = ratatui::layout::Rect::new(0, 0, 150, 44);
        term.draw(|f| render_screen(f, &board, &mut ui, area))
            .unwrap();
        let buf = term.backend().buffer();
        let s: String = (0..44)
            .map(|y| (0..150).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            s.contains("copy ▏") && s.contains("o open · esc exit"),
            "the copy footer carries its opener and exit at 150 cols:\n{s}"
        );
    }

    /// Same at the narrow stand size: the exit contract survives (the tier
    /// picker drops glosses, never the way out).
    #[test]
    fn the_copy_footer_shows_its_exit_when_narrow() {
        let backend = ratatui::backend::TestBackend::new(100, 26);
        let mut term = ratatui::Terminal::new(backend).unwrap();
        let (mut ui, _cap) = ui_with_engine();
        ui.copy = Some(CopyState::default());
        let board = ui.board.blocking_read().clone();
        let area = ratatui::layout::Rect::new(0, 0, 100, 26);
        term.draw(|f| render_screen(f, &board, &mut ui, area))
            .unwrap();
        let buf = term.backend().buffer();
        let s: String = (0..26)
            .map(|y| (0..100).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            s.contains("y yank · esc exit"),
            "the copy footer carries its exit at 100 cols:\n{s}"
        );
    }

    /// Wave 950 (live find at 60×16): the input line there is 34 columns,
    /// the MIN key tier itself is 36 — the raw paint clipped `esc exit`
    /// invisible (`…y yank ·`), and with a hit indicator even `y yank`
    /// clipped to `y`. The keys now yield WHOLE SEGMENTS with the way out
    /// kept: the hit rides first, the exit is visible, no half words.
    #[test]
    fn the_copy_footer_yields_segments_not_half_words_on_the_narrow_stand() {
        let backend = ratatui::backend::TestBackend::new(60, 16);
        let mut term = ratatui::Terminal::new(backend).unwrap();
        let (mut ui, _cap) = ui_with_engine();
        ui.copy = Some(CopyState::default());
        ui.copy_hit = Some((1, 6)); // the live jump's indicator: `  ⌕ 2/6`
        let board = ui.board.blocking_read().clone();
        let area = ratatui::layout::Rect::new(0, 0, 60, 16);
        term.draw(|f| render_screen(f, &board, &mut ui, area))
            .unwrap();
        let buf = term.backend().buffer();
        let s: String = (0..16)
            .map(|y| (0..60).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        let row = s
            .lines()
            .find(|l| l.contains("copy ▏"))
            .unwrap_or("NO FOOTER ROW");
        assert!(
            row.contains("⌕ 2/6"),
            "the hit indicator rides first: {row}"
        );
        assert!(row.contains("esc exit"), "the way out is visible: {row}");
        assert!(!row.contains("y yank"), "the verb yielded whole: {row}");
    }

    /// The same class on the `/`-prompt branch (wave 950): the static hint
    /// clipped its tail to `esc ca` on the 34-column line. The hint now
    /// yields the middle verb whole; the count and the cancel stay.
    #[test]
    fn the_search_prompt_names_its_cancel_on_the_narrow_stand() {
        let backend = ratatui::backend::TestBackend::new(60, 16);
        let mut term = ratatui::Terminal::new(backend).unwrap();
        let (mut ui, _cap) = ui_with_engine();
        ui.copy = Some(CopyState::default());
        ui.copy_search = Some(crate::text_editor::TextEditor::new(
            "0123456789 0123456789 0123456789 0123456789 0123456789",
            false,
        ));
        let board = ui.board.blocking_read().clone();
        let area = ratatui::layout::Rect::new(0, 0, 60, 16);
        term.draw(|f| render_screen(f, &board, &mut ui, area))
            .unwrap();
        let buf = term.backend().buffer();
        let s: String = (0..16)
            .map(|y| (0..60).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        let row = s
            .lines()
            .find(|l| l.contains("copy ▏ /"))
            .unwrap_or("NO PROMPT ROW");
        assert!(row.contains("esc cancel"), "the way out is whole: {row}");
        assert!(!row.contains("⏎ jump"), "the middle verb yielded: {row}");
    }

    /// Wave 841 (the 839 rule in the render layer): the input line's
    /// target cell names `ctrl+p` only where the key acts. On a send-only
    /// host the pane can never exist — the cell speaks the situation (the
    /// strip's own words) instead of advertising the dead key; a capable
    /// host keeps the `no pane — ctrl+p` advice.
    #[test]
    fn the_input_line_names_ctrl_p_only_where_it_acts() {
        let (mut ui, _cap) = ui_with_engine();
        let mut so = crate::ui::direct_mode_tests::agent("drover");
        so.autonomous = false;
        so.accepts_commands = false;
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![so];
        }
        ui.panes.clear();
        ui.agent_idx = 0;
        let board = ui.board.blocking_read().clone();
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(92, 42)).unwrap();
        let area = ratatui::layout::Rect::new(0, 0, 92, 42);
        term.draw(|f| render_screen(f, &board, &mut ui, area))
            .unwrap();
        let buf = term.backend().buffer();
        let s: String = (0..42)
            .map(|y| (0..92).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            s.contains("send-only — it runs nothing"),
            "the cell speaks the situation: {s}"
        );
        assert!(
            !s.contains("no pane — ctrl+p"),
            "the dead advice is gone on send-only: {s}"
        );

        // A command-capable host keeps the advice: ctrl+p acts there.
        {
            let mut b = ui.board.blocking_write();
            if let Some(a) = b.agents.get_mut(0) {
                a.accepts_commands = true;
            }
        }
        let board = ui.board.blocking_read().clone();
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(92, 42)).unwrap();
        term.draw(|f| render_screen(f, &board, &mut ui, area))
            .unwrap();
        let buf = term.backend().buffer();
        let s: String = (0..42)
            .map(|y| (0..92).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            s.contains("no pane — ctrl+p"),
            "the advice names a key that acts on a capable host: {s}"
        );
    }

    /// The no-pane placeholder states WHERE panes come from: the host's
    /// agent hosts them (wave 224's cross-tool confusion — an operator's
    /// own tmux panes never appear in this strip, and "no panes" used to
    /// read as "this host has none").
    #[test]
    fn the_no_panes_placeholder_names_the_hosting_agent() {
        let backend = ratatui::backend::TestBackend::new(92, 42);
        let mut term = ratatui::Terminal::new(backend).unwrap();
        let (mut ui, _cap) = ui_with_engine();
        ui.panes.clear(); // the empty-strip branch
        let mut board = ui.board.blocking_read().clone();
        // The honest wording needs a command-capable agent (a send-only
        // one has its own, different placeholder).
        if let Some(a) = board.agents.get_mut(ui.agent_idx) {
            a.accepts_commands = true;
        }
        let area = ratatui::layout::Rect::new(0, 0, 92, 42);
        term.draw(|f| render_screen(f, &board, &mut ui, area))
            .unwrap();
        let buf = term.backend().buffer();
        let s: String = (0..42)
            .map(|y| (0..92).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            s.contains("hosted by this host's agent"),
            "the placeholder names the hosting agent: {s}"
        );
        assert!(
            !s.contains("no panes — ctrl+p"),
            "the vague old wording is gone: {s}"
        );
    }

    /// The scrollbar thumb is the buffer's map: the viewport's share of the
    /// rows, riding from the track's top (scrolled all the way up) to its
    /// bottom edge (the live end), and NO track at all when the buffer fits
    /// the viewport — nothing promised, nothing drawn.
    #[test]
    fn the_scrollbar_thumb_maps_the_viewport_window_into_the_track() {
        // 60 rows in a 20-row viewport: max_scroll 40, the thumb is the
        // viewport's share of the buffer (20*20/60 = 6 rows).
        let up = scrollbar_thumb(40, 40, 20, 20, 60).expect("a track exists when it overflows");
        assert_eq!(
            up,
            (0, 6),
            "scrolled all the way up: the thumb pins the track's top"
        );
        let live = scrollbar_thumb(0, 40, 20, 20, 60).expect("a track exists when it overflows");
        assert_eq!(
            live,
            (14, 6),
            "the live end parks the thumb at the track's bottom edge"
        );
        let mid = scrollbar_thumb(20, 40, 20, 20, 60).expect("a track exists when it overflows");
        assert_eq!(
            mid.0, 7,
            "half-scrolled rides proportionally between the ends"
        );
        // A buffer the viewport swallows: max_scroll 0 — no track at all.
        assert_eq!(
            scrollbar_thumb(0, 0, 20, 20, 15),
            None,
            "a fitting buffer promises nothing"
        );
    }

    /// The scrub's inverse map reads the place back through the thumb's own
    /// arithmetic: the track's top is the buffer's top, its bottom the live
    /// bottom, and every thumb top between them is monotone (further down
    /// the track = closer to live). Lossy by at most one viewport-to-track
    /// step (integer division — the thumb's granularity, not a lie).
    #[test]
    fn the_scrub_inverse_reads_the_track_back_into_the_buffer() {
        // The thumb map's own fixture (60 rows, 20 viewport, 20 track):
        // max_scroll 40, thumb_len 6, span 14.
        assert_eq!(
            scrollbar_scroll_for_thumb_top(0, 6, 20, 40),
            40,
            "the track's top is the buffer's top"
        );
        assert_eq!(
            scrollbar_scroll_for_thumb_top(14, 6, 20, 40),
            0,
            "the track's bottom edge is the live bottom"
        );
        assert_eq!(
            scrollbar_scroll_for_thumb_top(7, 6, 20, 40),
            20,
            "the thumb map's half-scrolled top reads back half-scrolled"
        );
        let mut last = u16::MAX;
        for top in 0..=14usize {
            let s = scrollbar_scroll_for_thumb_top(top, 6, 20, 40);
            assert!(
                s <= last,
                "monotone: a lower thumb top reads further from live ({top} → {s})"
            );
            last = s;
        }
        // A thumb top the track has no room for clamps to the buffer's edge
        // — a scrub can never point past the frame's own depth.
        assert_eq!(
            scrollbar_scroll_for_thumb_top(900, 6, 20, 40),
            0,
            "past the bottom edge = live"
        );
        // The grab-in-place law: pressing the thumb's CURRENT top row (the
        // grab offset 0 lands the desired top back on the paint's own map)
        // keeps the reading place — a grab is not a teleport.
        for scroll in [0u16, 7, 20, 33, 40] {
            let (top, len) = scrollbar_thumb(scroll, 40, 20, 20, 60).expect("track exists");
            let back = scrollbar_scroll_for_thumb_top(top, len, 20, 40);
            assert!(
                (i32::from(back) - i32::from(scroll)).abs() <= 3,
                "pressing the thumb where it stands stays within a thumb-step: {scroll} → {back}"
            );
        }
        // The length is the paint's own share (the factor law: the drag
        // reads the same thumb the render drew).
        assert_eq!(scrollbar_thumb_len(20, 20, 60), 6, "20*20/60 = 6");
        assert_eq!(scrollbar_thumb_len(20, 20, 15), 20, "capped by the track");
        assert_eq!(scrollbar_thumb_len(20, 20, 0), 20, "an empty buffer caps");
    }

    // --- the scrolled read's pin (herdr: "stays pinned when you navigate
    // into history") ------------------------------------------------------

    /// A helper speaking the contract itself: the rows the operator sees.
    fn visible(text: &str, scroll: u16, vh: usize) -> Vec<String> {
        let all: Vec<&str> = text.lines().collect();
        let end = all.len() - scroll as usize;
        all[end - vh..end].iter().map(|l| l.to_string()).collect()
    }

    /// Output appended below a scrolled window moves the distance, not the
    /// rows: the fresh frame holds the same lines PLUS the new ones, so the
    /// pin grows `scroll` by exactly what the agent printed and the
    /// operator keeps reading what they were reading.
    #[test]
    fn the_pin_holds_the_rows_when_output_appends_below() {
        let vh = 10;
        let old = (0..50)
            .map(|i| format!("row {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let was = visible(&old, 20, vh);
        let new = (0..55)
            .map(|i| format!("row {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let pinned = pinned_scroll(&old, &new, 20, vh as u16);
        assert_eq!(
            pinned, 25,
            "the bottom distance grows by the 5 printed lines"
        );
        assert_eq!(
            visible(&new, pinned, vh),
            was,
            "the rows on screen are the rows that were on screen"
        );
    }

    /// The capture cap rotates the frame: the same content now sits HIGHER
    /// in the frame (its index dropped by the rotated lines) — the pin
    /// follows it and the rows stay put.
    #[test]
    fn the_pin_follows_the_anchor_through_a_rotated_frame() {
        let vh = 10;
        let old = (100..144)
            .map(|i| format!("l{i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let was = visible(&old, 12, vh);
        // 3 lines printed below; the cap keeps the frame at 44 lines, so
        // the top 3 ("l100".."l102") rotated out.
        let new = (103..147)
            .map(|i| format!("l{i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let pinned = pinned_scroll(&old, &new, 12, vh as u16);
        assert_eq!(pinned, 15, "the distance grows by the 3 rotated lines");
        assert_eq!(visible(&new, pinned, vh), was, "the reading place held");
    }

    /// Repeated rows (a quiet stretch of shell prompts) anchor on the
    /// occurrence closest to the expected spot — not the first, not a
    /// random one.
    #[test]
    fn the_pin_takes_the_occurrence_closest_to_the_expected_spot() {
        let vh = 4;
        let lines = |from: usize, to: usize| {
            (from..to)
                .map(|i| {
                    if i % 3 == 0 {
                        "bash-5.2$ ".to_string()
                    } else {
                        format!("unique-{i}")
                    }
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        let old = lines(0, 40);
        // Rotate by 6: the true anchor sits 6 rows higher than expected.
        let new = lines(6, 46);
        let pinned = pinned_scroll(&old, &new, 8, vh as u16);
        assert_eq!(visible(&new, pinned, vh), visible(&old, 8, vh));
    }

    /// A repainted live screen (the bottom of the frame) does not move the
    /// pin: the anchor is the SCROLLED rows, the tail may change freely.
    #[test]
    fn a_repainted_bottom_does_not_move_the_pin() {
        let vh = 10;
        let old: Vec<String> = (0..44).map(|i| format!("l{i}")).collect();
        let mut new = old.clone();
        // The bottom 5 rows repaint (a fresh prompt + new output).
        for l in new.iter_mut().skip(39) {
            *l = format!("fresh {l}");
        }
        let (old_s, new_s) = (old.join("\n"), new.join("\n"));
        let pinned = pinned_scroll(&old_s, &new_s, 10, vh as u16);
        assert_eq!(visible(&new_s, pinned, vh), visible(&old_s, 10, vh));
    }

    /// The honest death: the anchor left the wire's memory entirely (more
    /// lines printed than the frame remembers above the reading spot) —
    /// the pin lands on the oldest surviving rows, the frame's top.
    #[test]
    fn the_anchor_gone_pins_the_oldest_surviving_rows() {
        let vh = 10;
        let old = (0..44)
            .map(|i| format!("l{i}"))
            .collect::<Vec<_>>()
            .join("\n");
        // Rotate by 35: the old window ("l22".."l31") is gone — only
        // "l35".."l43" of its world survives.
        let new = (35..79)
            .map(|i| format!("l{i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let pinned = pinned_scroll(&old, &new, 12, vh as u16);
        let max = (44 - vh) as u16;
        assert_eq!(
            pinned, max,
            "the frame's top is the closest surviving place"
        );
        assert_eq!(
            visible(&new, pinned, vh),
            (35..45).map(|i| format!("l{i}")).collect::<Vec<_>>(),
            "the oldest rows show"
        );
    }

    /// Totality guards: live (scroll 0) never pins — it follows the tail;
    /// a frame shorter than the viewport cannot be scrolled at all.
    #[test]
    fn live_and_unscrollable_frames_never_pin() {
        let vh = 10;
        let old = "a\nb\nc";
        let new = "a\nb\nc\nd";
        assert_eq!(pinned_scroll(old, new, 0, vh as u16), 0, "live follows");
        assert_eq!(
            pinned_scroll("x", "x\ny", 5, vh as u16),
            0,
            "nothing scrollable — nothing pinned"
        );
    }

    /// The thumb paints on the screen box's right border column: the same
    /// glyphs RECOLOR — ACCENT while scrolled, dim at the live end — two
    /// states the eye reads without the footer's words. Pinned on the full
    /// frame, anchored on the border column itself (the sidebar's words
    /// never carry this pin — the 915 lesson).
    #[test]
    fn the_scrollbar_recolors_the_right_column_accent_while_scrolled_and_dims_at_live() {
        let (mut ui, _cap) = ui_with_engine();
        let mut rows: Vec<String> = (0..60).map(|i| format!("row {i}")).collect();
        rows.push("agent@host:~$".into()); // the live bottom
        ui.screen = rows.join("\n");
        let board = ui.board.blocking_read().clone();
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 44)).unwrap();
        let area = ratatui::layout::Rect::new(0, 0, 150, 44);

        // Scrolled up (scroll > 0): the border column carries ACCENT cells —
        // the thumb marks how far from the live bottom the window sits.
        ui.scroll = 19;
        term.draw(|f| render_screen(f, &board, &mut ui, area))
            .unwrap();
        let buf = term.backend().buffer();
        // The screen box's right border column: the rightmost `│` mid-box.
        let col = (0..150)
            .rfind(|&x| buf[(x, 10)].symbol() == "│")
            .expect("the screen box has a right border");
        let accent_rows = (2..42)
            .filter(|&y| buf[(col, y)].clone().style().fg == Some(PAL.accent))
            .count();
        assert!(
            accent_rows > 0,
            "the scrolled thumb recolors its stretch of the border column in the accent: {accent_rows}"
        );

        // Back to the live bottom: no accent left, the thumb dims — the
        // same column speaks a different state (scrolled vs following).
        ui.scroll = 0;
        term.draw(|f| render_screen(f, &board, &mut ui, area))
            .unwrap();
        let buf = term.backend().buffer();
        let accent_rows = (2..42)
            .filter(|&y| buf[(col, y)].clone().style().fg == Some(PAL.accent))
            .count();
        let dim_rows = (2..42)
            .filter(|&y| buf[(col, y)].clone().style().fg == Some(PAL.subtext))
            .count();
        assert!(
            accent_rows == 0 && dim_rows > 0,
            "at the live end the thumb is dim, nothing screams scrolled: accent={accent_rows} dim={dim_rows}"
        );
    }
}
