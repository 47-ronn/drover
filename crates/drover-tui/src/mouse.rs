//! The mouse: clicks select (hosts tree, workflow rows, needs-you) and
//! expand branches; the wheel scrolls the screen and moves list
//! selections. Live-proven with raw SGR injections (the wave-84 pass).

use crate::board::Board;
use crate::ui::{board_rows, hosts_tree, toast, tree_key, Detail, Modal, TreeKind, Ui, View};
use crossterm::event::{KeyModifiers, MouseEvent};

/// The wheel over a READING surface scrolls it in place — the same rows its
/// keys move, at the same currency: the transcript, the help, the envelope
/// detail and the contract detail step 3 LINES (the screen's wheel twin);
/// the journal's list and every modal LIST (dialogs, hits, inbox, palette,
/// navigator, the model/src/host pickers) step ONE cursor notch — routed
/// through the surface's OWN handler, so its clamp and its truth are the
/// law. The paint clamps every surface against what it actually drew (the
/// 868 family), so the wheel can never run past the ends. A form, Confirm
/// and Settings keep their contracts: the wheel is nothing there — Settings
/// closes on any KEY, and the wheel must not close a surface, so it acts
/// only where reading or walking is the point.
fn modal_wheel(ui: &mut Ui, board: &Board, up: bool) {
    // The LIST surfaces: the wheel walks the SAME cursor the surface's own
    // ↑↓ walks — routed through its OWN handler (`modal_key` with a
    // synthesized arrow): the clamp, the shown-set repair and the truth
    // recompute stay the handler's laws, the wheel adds nothing of its own.
    // One wheel notch = one ↑↓ step (the hosts-tree law; the reading
    // surfaces below keep the 3-line screen currency).
    if matches!(
        ui.modal,
        Some(
            Modal::DialogPicker { .. }
                | Modal::SearchHits { .. }
                | Modal::FleetHits { .. }
                | Modal::Inbox { .. }
                | Modal::Palette { .. }
                | Modal::Navigator { .. }
                | Modal::ModelPicker(_)
                | Modal::SrcPicker(_)
                | Modal::HostPicker(_)
        )
    ) {
        let key = crossterm::event::KeyEvent::new(
            if up {
                crossterm::event::KeyCode::Up
            } else {
                crossterm::event::KeyCode::Down
            },
            crossterm::event::KeyModifiers::NONE,
        );
        let m = ui.modal.clone().expect("the match above");
        let _ = crate::ui::modal_key(ui, board, m, &key);
        return;
    }
    match ui.modal.as_mut() {
        // The transcript (the 1225 ride law): an up-move into history
        // unpins the reader — the tail stops dragging them; a down-move
        // leaves the verdict to the paint, which re-derives tail
        // visibility every frame. usize::MAX (End) saturates in place.
        Some(Modal::TaskTranscript {
            scroll, at_tail, ..
        }) => {
            if up {
                *scroll = scroll.saturating_sub(3);
                *at_tail = false;
            } else {
                *scroll = scroll.saturating_add(3);
            }
        }
        // Help / host cards / job results: the body window clamps at
        // render (body_budget), the wheel just walks.
        Some(Modal::Info { scroll, .. }) => {
            if up {
                *scroll = scroll.saturating_sub(3);
            } else {
                *scroll = scroll.saturating_add(3);
            }
        }
        // The envelope read whole (the inbox's ⏎): the same reading twin
        // as the help — the body window clamps at render (the 862 family).
        Some(Modal::EnvelopeDetail { scroll, .. }) => {
            if up {
                *scroll = scroll.saturating_sub(3);
            } else {
                *scroll = scroll.saturating_add(3);
            }
        }
        // The journal's list: the SAME cursor ↑↓ drives, with the SAME
        // truth recompute (wave 773 — the footer's X/T follow the row).
        Some(Modal::Journal {
            entries,
            query,
            cursor,
            can_stop,
            can_read,
            ..
        }) => {
            let n = crate::journal::visible(entries, query.as_str()).len();
            *cursor = crate::journal::move_cursor(*cursor, n, if up { -1 } else { 1 });
            let sel = crate::journal::visible(entries, query.as_str())
                .get(*cursor)
                .copied();
            let (s, r) = crate::journal::row_verbs(&ui.store, sel);
            *can_stop = s;
            *can_read = r;
        }
        _ => {}
    }
    // The contract detail under the board: the SAME scroll j/k drives,
    // clamped the SAME way (bounds recomputed against the board's live
    // lines — the 860 law).
    if ui.modal.is_none() && ui.detail.is_some() {
        let (total, visible) = {
            let total = ui
                .detail
                .as_ref()
                .map(|d| match d {
                    Detail::Workflow(id) => {
                        let b = ui.board.blocking_read();
                        b.workflows
                            .iter()
                            .find(|w| w.id == *id)
                            .map(|w| crate::detail::wf_detail(w, &b).lines.len())
                            .unwrap_or(0)
                    }
                })
                .unwrap_or(0);
            (total, usize::from(ui.detail_h.max(1)))
        };
        ui.detail_scroll = if up {
            ui.detail_scroll.saturating_sub(3)
        } else {
            crate::transcript::clamp_scroll(ui.detail_scroll + 3, total, visible)
        };
    }
}

/// Mouse: direct manipulation (herdr-style). Click a host to select it, click
/// a workflow row to focus it, click "needs you" to jump there, wheel to
/// scroll the terminal. A modal keeps the keyboard contract (Esc): clicks are
/// ignored while one is open — but the wheel answers the surfaces that read
/// or walk: reading surfaces scroll in place and LIST surfaces walk their
/// cursor ([`modal_wheel`]); forms, Confirm and Settings stay silent, their
/// keys are their own.
pub(crate) fn handle_mouse(ui: &mut Ui, board: &Board, m: MouseEvent) {
    use crossterm::event::{MouseButton, MouseEventKind};
    if ui.modal.is_some() || ui.detail.is_some() {
        // The wheel over a reading surface is that surface's scroll — not a
        // dead click (the transcript is where task output is read; the wheel
        // scrolled the console BEHIND it by a whole class of nothing).
        if let MouseEventKind::ScrollUp = m.kind {
            modal_wheel(ui, board, true);
        } else if let MouseEventKind::ScrollDown = m.kind {
            modal_wheel(ui, board, false);
        }
        return;
    }
    // The link gesture (herdr's link_hover law): ctrl is drover's modifier
    // on the pane's surface. ctrl-motion hovers the URL under the pointer
    // (plain motion forwards nothing — translate_mouse — so the pane never
    // felt motion before; this costs it nothing), and ctrl-click on the
    // underlined span opens it whole (copy mode's `o`, without the mode).
    // A ctrl-click OFF a link keeps its old path — the pane's own bytes in
    // direct mode, the selection anchor otherwise: the carve-out is the
    // link, exactly.
    if ui.view == View::Screen
        && ui.copy.is_none()
        && ui.pane().is_some()
        && m.modifiers.contains(KeyModifiers::CONTROL)
    {
        match m.kind {
            MouseEventKind::Moved => {
                ui.link_hover = crate::copy_mode::hover_from_mouse(ui, m.column, m.row);
                return;
            }
            MouseEventKind::Down(MouseButton::Left) => {
                // The click paints what it opens: the hover lands with the
                // click — the pointer rests on the link, the underline is
                // the receipt. A miss leaves no hover (and no bark): the
                // old path resumes below.
                ui.link_hover = crate::copy_mode::hover_from_mouse(ui, m.column, m.row);
                if crate::copy_mode::open_link_from_mouse(ui, m.column, m.row) {
                    return;
                }
            }
            _ => {}
        }
    }
    // DIRECT hands the pointing device to the pane — the wave-1014/1148
    // keyboard law extended to the mouse (herdr #4685's class: with mouse
    // bytes forwarded, clients can click buttons in apps that enable mouse
    // reporting). Over the pane's own surface every event becomes the pane's
    // own SGR bytes; drover's furniture (the strip, the borders, the blank
    // under a short pane) keeps its verbs, and a scrolled snapshot stays
    // drover's — history rows are not the screen the bytes would land on.
    if ui.direct && ui.view == View::Screen && ui.copy.is_none() && ui.pane().is_some() {
        if let Some((bytes, flush)) = direct_bytes(ui, &m) {
            ui.direct_mouse(bytes, flush);
            return;
        }
    }
    let (col, row) = (m.column, m.row);
    match m.kind {
        MouseEventKind::ScrollUp => {
            // In copy mode the wheel moves the CURSOR (the mode owns the
            // screen; a viewport-only nudge strands the cursor off it).
            if ui.copy.is_some() {
                crate::copy_mode::wheel(ui, true);
            } else if ui.view == View::Screen {
                ui.scroll_by(3);
            } else if ui.view == View::Workflows {
                ui.record_wf_sel(board, ui.wf_idx.saturating_sub(1));
            } else if ui.view == View::Hosts {
                // The wheel drives the SAME cursor the j/k keys drive —
                // over the TREE. Over the CARD it scrolls the card's own
                // window (wave 867, the reading family): the mouse drives
                // the visible thing under the pointer, and the card is a
                // reading surface of its own on low terminals. The render
                // clamps the window every frame.
                if ui.hit.has(ui.hit.card, col, row) {
                    // The wheel scrolls the SHOWN host's own slot (the
                    // 1111 leg): the card under the pointer keeps its
                    // host's place, not a shared one.
                    if let Some(id) = ui.card_agent.clone() {
                        let v = ui.card_scroll_of(&id).saturating_sub(3);
                        ui.set_card_scroll(&id, v);
                    }
                } else {
                    // One tree row per step, the focus (and the card) follow it.
                    crate::hosts::step_tree_cursor(ui, board, false);
                }
            }
        }
        MouseEventKind::ScrollDown => {
            if ui.copy.is_some() {
                crate::copy_mode::wheel(ui, false);
            } else if ui.view == View::Screen {
                ui.scroll_by(-3);
            } else if ui.view == View::Workflows {
                // The wheel moves within the SAME rows the keys do — the
                // filtered list. The unfiltered count let the cursor past
                // the shown end: no highlight, mute verbs (the invisible
                // selection, the hosts-wheel's class).
                let n = crate::workflows::wf_rows(board, ui).len();
                if n > 0 {
                    ui.record_wf_sel(board, (ui.wf_idx + 1).min(n - 1));
                }
            } else if ui.view == View::Hosts {
                // Over the card: the card's own window (wave 867); over
                // the tree: the cursor, as the j/k keys step it.
                if ui.hit.has(ui.hit.card, col, row) {
                    if let Some(id) = ui.card_agent.clone() {
                        let v = ui.card_scroll_of(&id).saturating_add(3);
                        ui.set_card_scroll(&id, v);
                    }
                } else {
                    crate::hosts::step_tree_cursor(ui, board, true);
                }
            }
        }
        // The mouse's path to the commands (herdr's context_menu, wave 927's
        // reversal scan): right-click AIMES the row under the pointer — the
        // same selection the left click makes, minus the left click's side
        // effects (the tree does not unfold, a pane row does not dive) — and
        // opens the view's palette: every command the surface has, one
        // gesture. The agent's screen keeps its keys (the palette is a
        // list-view verb, the ctrl+k rule); a right click there is nothing.
        MouseEventKind::Down(MouseButton::Right) => {
            fn open_palette(ui: &mut Ui, is_workflows: bool) {
                ui.modal = Some(Modal::Palette {
                    items: crate::palette::cmds_for(is_workflows),
                    query: crate::text_editor::TextEditor::default(),
                    cursor: 0,
                });
            }
            if ui.view == View::Workflows {
                if ui.hit.has(ui.hit.wf_list, col, row) {
                    let item = (row.saturating_sub(ui.hit.wf_list.y + 1)) as usize;
                    if let Some(idx) = ui.wf_item_of.iter().position(|&x| x == item) {
                        ui.record_wf_sel(board, idx);
                    }
                    open_palette(ui, true);
                }
            } else if ui.view == View::Hosts && ui.hit.has(ui.hit.agents, col, row) {
                let line = (row.saturating_sub(ui.hit.agents.y + 1)) as usize;
                let idx = ui.tree_offset + line;
                let rows = hosts_tree(board, ui);
                if idx < rows.len() {
                    ui.tree_idx = idx;
                    // The click is an aim (wave 784): the reshapes between
                    // now and the next keypress follow this row's key.
                    ui.tree_sel = Some(tree_key(&rows[idx], board));
                    let r = rows[idx].clone();
                    if r.agent_idx != ui.agent_idx {
                        let a = ui.agents();
                        if let Some(a) = a.get(r.agent_idx) {
                            if a.accepts_commands {
                                ui.select_agent(r.agent_idx);
                            } else {
                                ui.point_agent(r.agent_idx);
                                ui.panes.clear();
                                ui.screen.clear();
                            }
                        }
                    }
                    // A menu gesture does not RESHAPE the tree: no unfold,
                    // no pane dive — the commands act on the aimed row.
                    open_palette(ui, false);
                }
            }
        }
        MouseEventKind::Down(MouseButton::Left) => {
            // The left column is a DIFFERENT surface per view: the agents
            // strip on [1], the fleet tree on [3], and on [2] — nothing,
            // the board is full-width. hit.agents / hit.needs hold whatever
            // the LAST painted view recorded; consulting them on [2] let
            // the INVISIBLE sidebar swallow board-row clicks (the operator
            // clicked a workflow row, an invisible agent got selected,
            // nothing else happened). A click only counts where the
            // surface is painted (the wave-651 rule, now per-view).
            let sidebar_painted = ui.view == View::Screen || ui.view == View::Hosts;
            // Hosts sidebar → the clicked tree row.
            if sidebar_painted && ui.hit.has(ui.hit.agents, col, row) {
                if ui.view == View::Hosts {
                    let line = (row.saturating_sub(ui.hit.agents.y + 1)) as usize;
                    let idx = ui.tree_offset + line;
                    let rows = hosts_tree(board, ui);
                    if idx < rows.len() {
                        ui.tree_idx = idx;
                        // The click is an aim: the reshapes between now and
                        // the next keypress follow this row's key (wave 784).
                        ui.tree_sel = Some(tree_key(&rows[idx], board));
                        let r = rows[idx].clone();
                        // Click = select, and open the branch if there is one
                        // (the drover "click a parent → its children drop
                        // down" behaviour). Clicking a pane row dives into it.
                        if r.agent_idx != ui.agent_idx {
                            let a = ui.agents();
                            if let Some(a) = a.get(r.agent_idx) {
                                if a.accepts_commands {
                                    ui.select_agent(r.agent_idx);
                                } else {
                                    ui.point_agent(r.agent_idx);
                                    ui.panes.clear();
                                    ui.screen.clear();
                                }
                            }
                        }
                        let key = tree_key(&r, board);
                        match r.kind {
                            TreeKind::Host | TreeKind::Cli => {
                                if r.caret.trim() != " " && !ui.expanded.remove(&key) {
                                    ui.expanded.insert(key);
                                }
                            }
                            TreeKind::Pane => {
                                ui.view = View::Screen;
                                if let Some(pi) = r.pane_idx {
                                    ui.select_pane(pi);
                                }
                            }
                            TreeKind::More => {
                                if let Some(k) = &r.more_key {
                                    ui.expanded.insert(k.clone());
                                }
                            }
                        }
                    }
                } else {
                    let idx = (row.saturating_sub(ui.hit.agents.y + 1)) as usize;
                    if idx < ui.agents().len() {
                        ui.select_agent(idx);
                    }
                }
                return;
            }
            // "needs you" → jump to the board on that workflow. The box is
            // painted on [1] ONLY — on other views the rect is stale (a
            // bottom-left board click used to jump to the first parked run
            // with no needs-you box anywhere on screen). Only rows the box
            // PAINTS are clickable (wave 651): the borders are not
            // rows (the top one used to underflow onto the first parked run),
            // and when more runs are parked than fit, the rows beyond the
            // shown names are invisible — a click there (and on the
            // disclosure row) opens [2] on the FIRST parked run instead of
            // jumping to a workflow the operator cannot see.
            if ui.view == View::Screen && ui.hit.has(ui.hit.needs, col, row) {
                if row <= ui.hit.needs.y {
                    return;
                }
                let inner_row = (row.saturating_sub(ui.hit.needs.y + 1)) as usize;
                let inner_h = usize::from(ui.hit.needs.height.saturating_sub(2));
                if inner_row >= inner_h {
                    return; // the bottom border and below
                }
                let needs: Vec<String> = board
                    .workflows
                    .iter()
                    .filter(|w| w.is_needs_human())
                    .map(|w| w.id.clone())
                    .collect();
                let (shown, more) = crate::screen::needs_you_visible(inner_h, needs.len());
                let id = if inner_row < shown {
                    needs.get(inner_row).cloned()
                } else if more > 0 {
                    // The disclosure row: show them all on [2].
                    needs.first().cloned()
                } else {
                    None
                };
                if let Some(id) = id {
                    ui.view = View::Workflows;
                    // The jump's intent is to SEE this workflow: it lands
                    // within the SHOWN rows. If the applied filter hides
                    // the target, the filter gives way — a jump onto a
                    // hidden row is the invisible-selection class.
                    let shown = crate::workflows::wf_rows(board, ui);
                    let rows = if shown.iter().any(|(w, _)| w.id == id) {
                        shown
                    } else {
                        ui.wf_filter.edit.clear();
                        ui.wf_filter.typing = false;
                        board_rows(board)
                    };
                    let idx = rows.iter().position(|(w, _)| w.id == id).unwrap_or(0);
                    ui.record_wf_sel(board, idx);
                }
                return;
            }
            // Workflow rows: the clicked LIST ITEM maps back to a workflow
            // (group headers are items too, so the index spaces differ).
            if ui.view == View::Workflows && ui.hit.has(ui.hit.wf_list, col, row) {
                let item = (row.saturating_sub(ui.hit.wf_list.y + 1)) as usize;
                if let Some(idx) = ui.wf_item_of.iter().position(|&x| x == item) {
                    ui.record_wf_sel(board, idx);
                    // ctrl+click is the checkbox (compozy's row-click
                    // selection): the click aims AND toggles the mark — the
                    // same set Space drives, so keyboard and mouse can never
                    // disagree about what dies together.
                    if m.modifiers.contains(KeyModifiers::CONTROL) {
                        let rows = crate::workflows::wf_rows(board, ui);
                        if let Some((wf, _)) = rows.get(idx) {
                            let id = wf.id.clone();
                            match ui.wf_multi.iter().position(|x| x == &id) {
                                Some(pos) => {
                                    ui.wf_multi.remove(pos);
                                }
                                None => ui.wf_multi.push(id),
                            }
                        }
                    }
                }
                return;
            }
            // Panes strip: pick by horizontal position (segments of ~14 cols).
            if ui.view == View::Screen && ui.hit.has(ui.hit.panes, col, row) && !ui.panes.is_empty()
            {
                let rel = col.saturating_sub(ui.hit.panes.x) as usize;
                let idx = if ui.panes.is_empty() {
                    0
                } else {
                    (rel / 14).min(ui.panes.len() - 1)
                };
                ui.select_pane(idx);
                return;
            }
            // The scrollbar track: grab the thumb and scrub (herdr's
            // scrollbar drag — one verb: press anywhere on the track, drag,
            // release). The track column is the block's right border —
            // drover's furniture in every mode (`direct_bytes` hands the
            // pane INNER cells only), so the grab is safe before the direct
            // hand-over. Copy mode is excluded: it owns the screen (the
            // wheel walks its cursor there), and its press is its own.
            if ui.view == View::Screen
                && ui.copy.is_none()
                && ui.pane().is_some()
                && ui.hit.has(ui.hit.screen, col, row)
                && col == ui.hit.screen.x + ui.hit.screen.width.saturating_sub(1)
            {
                if let Some(grab) = scrollbar_grab(ui, row) {
                    ui.mouse_gest.thumb_grab = Some(grab);
                    return;
                }
            }
            // The screen body: the button-down plants the selection anchor
            // (mouse_sel). Nothing is visible yet — a selection exists from
            // the first DRAG cell; the release decides (mouse_sel.rs). A
            // press on the strip/sidebar/needs-you never reaches here.
            // Copy mode owns selection while it is open: the mouse drives
            // its cursor/anchor (charwise, like `v`) instead of planting a
            // parallel gesture; its `y` stays the copy verb.
            if ui.view == View::Screen && ui.hit.has(ui.hit.screen, col, row) && ui.pane().is_some()
            {
                let lines: Vec<String> = ui.screen.lines().map(str::to_string).collect();
                let pos = crate::copy_mode::clamp_to(
                    &lines,
                    crate::mouse_sel::buffer_pos(
                        ui.hit.screen,
                        col,
                        row,
                        ui.hit.screen_first_row,
                        &lines,
                    ),
                );
                if let Some(st) = ui.copy.as_mut() {
                    // Copy mode owns selection: the mouse drives its
                    // cursor/anchor (charwise, like `v`) instead of planting
                    // a parallel gesture; its `y` stays the copy verb. A
                    // double-click takes the WORD under the cell (the same
                    // span the plain gesture plants — ready for `y`).
                    let now = std::time::Instant::now();
                    let double_click = ui
                        .mouse_gest
                        .last_press
                        .is_some_and(|p| p.is_double_click_for(col, row, now));
                    ui.mouse_gest.last_press =
                        Some(crate::mouse_sel::PanePress { col, row, at: now });
                    let (start, end) = if double_click {
                        crate::copy_mode::word_span(&lines, pos.row, pos.col)
                            .unwrap_or((pos.col, pos.col))
                    } else {
                        (pos.col, pos.col)
                    };
                    *st = crate::copy_mode::CopyState {
                        cursor: crate::copy_mode::Pos {
                            row: pos.row,
                            col: end,
                        },
                        anchor: Some(crate::copy_mode::Pos {
                            row: pos.row,
                            col: start,
                        }),
                        linewise: false,
                    };
                    return;
                }
                let now = std::time::Instant::now();
                let double_click = ui
                    .mouse_gest
                    .last_press
                    .is_some_and(|p| p.is_double_click_for(col, row, now));
                ui.mouse_gest.last_press = Some(crate::mouse_sel::PanePress { col, row, at: now });
                // A double-click plants the WORD under the cell (herdr
                // word_selection; drover owns the buffer, no round-trip).
                // Whitespace keeps the plain click: nothing to select.
                let sel = if double_click {
                    crate::copy_mode::word_span(&lines, pos.row, pos.col).map_or(
                        crate::mouse_sel::MouseSel {
                            anchor: pos,
                            cursor: pos,
                            word: false,
                            moved: false,
                        },
                        |(ws, we)| crate::mouse_sel::MouseSel {
                            anchor: crate::copy_mode::Pos {
                                row: pos.row,
                                col: ws,
                            },
                            cursor: crate::copy_mode::Pos {
                                row: pos.row,
                                col: we,
                            },
                            word: true,
                            moved: false,
                        },
                    )
                } else {
                    crate::mouse_sel::MouseSel {
                        anchor: pos,
                        cursor: pos,
                        word: false,
                        moved: false,
                    }
                };
                ui.mouse_sel = Some(sel);
            }
        }
        // The drag grows the selection in buffer coordinates (same currency
        // as copy_mode), so wheel scrolling mid-drag stays honest. A word
        // gesture extends by WHOLE WORDS; a copy-mode drag extends the copy
        // selection. Holding an edge arms the tick's autoscroll.
        MouseEventKind::Drag(MouseButton::Left) => {
            // A live thumb grab scrubs: the pointer's row carries the thumb
            // (minus the finger's offset) and the inverse map parks the
            // reading place there. Copy mode never holds a grab (its Down
            // never arms one) — the mode keeps its own drag.
            if ui.mouse_gest.thumb_grab.is_some() && ui.copy.is_none() {
                if let Some(scroll) = scrollbar_scrub(ui, row) {
                    ui.scroll_to(scroll);
                }
                return;
            }
            if ui.view != View::Screen {
                return;
            }
            let lines: Vec<String> = ui.screen.lines().map(str::to_string).collect();
            if let Some(st) = ui.copy.as_mut() {
                st.cursor = crate::copy_mode::clamp_to(
                    &lines,
                    crate::mouse_sel::buffer_pos(
                        ui.hit.screen,
                        col,
                        row,
                        ui.hit.screen_first_row,
                        &lines,
                    ),
                );
                // The edge-hold rides the copy branch too (the 1323 live
                // find): the plain gesture arms the tick's autoscroll on
                // this same drag, and a copy-mode drag held at the pane's
                // edge must arm the same hold — the tick feeds both, the
                // mode only decides WHAT walks (its cursor).
                ui.mouse_gest.drag_edge = crate::mouse_sel::edge_zone(ui.hit.screen, row);
                return;
            }
            if let Some(sel) = ui.mouse_sel.as_mut() {
                let raw = crate::copy_mode::clamp_to(
                    &lines,
                    crate::mouse_sel::buffer_pos(
                        ui.hit.screen,
                        col,
                        row,
                        ui.hit.screen_first_row,
                        &lines,
                    ),
                );
                sel.cursor = crate::mouse_sel::drag_cursor(sel, &lines, raw);
                // The pointer moved — remember it past the clamp: an empty
                // row's max_col is 0, the clamped cells can collapse onto
                // one point, and the release must still know this was a
                // drag (its verdict has to speak, not die as a "just-click").
                sel.moved = true;
                ui.mouse_gest.drag_edge = crate::mouse_sel::edge_zone(ui.hit.screen, row);
            }
        }
        // The release is the verdict: a just-click dies quietly, a release
        // outside the pane cancels, a real drag copies AT ONCE
        // (herdr's copy_on_select default — no second keystroke). Any
        // release also drops the edge-hold.
        MouseEventKind::Up(MouseButton::Left) => {
            ui.mouse_gest.drag_edge = None;
            if ui.mouse_gest.thumb_grab.take().is_some() {
                // The scrub's release: no selection was planted (the grab
                // consumed the press), nothing to copy — a quiet end.
                return;
            }
            let Some(sel) = ui.mouse_sel.take() else {
                return;
            };
            let inside = ui.view == View::Screen && ui.hit.has(ui.hit.screen, col, row);
            if !inside {
                return;
            }
            // A just-click is silent — "no selection" (the terminal's own
            // contract). But a pointer that MOVED is a drag even when the
            // clamp collapsed its cells back onto one point (an empty row's
            // max_col is 0): the collapse used to eat the gesture whole and
            // the release died quietly — a drag over the empty half of a
            // pane said nothing, ever (the live 1197/1198 find). The moved
            // pointer reaches the verdict and the verdict speaks.
            if !sel.is_drag() && !sel.moved {
                return;
            }
            let lines: Vec<String> = ui.screen.lines().map(str::to_string).collect();
            // The release cell counts too: a fast flick can skip the drag
            // motions and go straight from press to release.
            let mut sel = sel;
            sel.cursor = crate::mouse_sel::drag_cursor(
                &sel,
                &lines,
                crate::copy_mode::clamp_to(
                    &lines,
                    crate::mouse_sel::buffer_pos(
                        ui.hit.screen,
                        col,
                        row,
                        ui.hit.screen_first_row,
                        &lines,
                    ),
                ),
            );
            let Some(text) = sel.yank_text(&lines) else {
                toast(ui, "nothing to copy on this line".into(), true);
                return;
            };
            crate::ui::yank_out(ui, &text);
        }
        _ => {}
    }
}

/// The pane's 1-based SGR coordinates for one mouse event over the live
/// screen body, plus whether the gesture's bytes flush at once (a release
/// and a wheel step do; a press and drag-motion coalesce behind the tick).
/// `None` = not the pane's surface: the borders, the strip, the blank rows
/// under a short pane, a scrolled snapshot — the caller falls through to
/// drover's own handlers, exactly like compose mode.
/// The scrollbar-track press: grab the thumb at `row` and park the reading
/// place there. Inside the thumb the finger keeps its row offset (no jump
/// — the press is a grab, not a teleport); off the thumb the pressed row
/// sits mid-thumb after the jump (the track is a jump too, herdr's law).
/// `None` = no track here (the pane's world fits the viewport, or the cell
/// is the block's corner): the click falls through to the old path.
fn scrollbar_grab(ui: &mut Ui, row: u16) -> Option<usize> {
    let r = ui.hit.screen;
    let track_y = r.y + 1;
    let track_h = ui.screen_h.max(1) as usize;
    if row < track_y || usize::from(row - track_y) >= track_h {
        return None;
    }
    let total = ui.screen.lines().count();
    let max_scroll = total.saturating_sub(track_h) as u16;
    let (thumb_top, thumb_len) = crate::screen::scrollbar_thumb(
        ui.scroll,
        max_scroll,
        ui.screen_h.max(1) as usize,
        track_h,
        total,
    )?;
    let track_row = usize::from(row - track_y);
    let grab = if track_row >= thumb_top && track_row < thumb_top + thumb_len {
        track_row - thumb_top
    } else {
        thumb_len / 2
    };
    let desired_top = track_row.saturating_sub(grab);
    ui.scroll_to(crate::screen::scrollbar_scroll_for_thumb_top(
        desired_top,
        thumb_len,
        track_h,
        max_scroll,
    ));
    Some(grab)
}

/// The drag's scrub: the pointer's row carries the thumb minus the
/// finger's grab offset — the inverse map reads the place back. Off-track
/// rows clamp at the ends; a track that vanished (the frame shrank under
/// the drag) is an honest hold, not a jump.
fn scrollbar_scrub(ui: &Ui, row: u16) -> Option<u16> {
    let r = ui.hit.screen;
    let track_y = r.y + 1;
    let track_h = ui.screen_h.max(1) as usize;
    let total = ui.screen.lines().count();
    let max_scroll = total.saturating_sub(track_h) as u16;
    let grab = ui.mouse_gest.thumb_grab?;
    if max_scroll == 0 {
        return None;
    }
    let thumb_len = crate::screen::scrollbar_thumb_len(ui.screen_h.max(1) as usize, track_h, total);
    let desired_top = usize::from(row.saturating_sub(track_y)).saturating_sub(grab);
    Some(crate::screen::scrollbar_scroll_for_thumb_top(
        desired_top,
        thumb_len,
        track_h,
        max_scroll,
    ))
}

fn direct_bytes(ui: &Ui, m: &MouseEvent) -> Option<(String, bool)> {
    use crossterm::event::MouseEventKind;
    let r = ui.hit.screen;
    let (col, row) = (m.column, m.row);
    // Inner cells only: the borders are drover's furniture, not the pane.
    let inner = col > r.x
        && col < r.x.saturating_add(r.width.saturating_sub(1))
        && row > r.y
        && row < r.y.saturating_add(r.height.saturating_sub(1));
    if !inner || ui.scroll != 0 {
        return None;
    }
    // scroll == 0 means the capture IS the pane's viewport (history 0):
    // buffer row == viewport row, so a cell on a row the pane has is the
    // pane's cell. Blank dead space below a short pane is drover's.
    let lines: Vec<String> = ui.screen.lines().map(str::to_string).collect();
    let buffer_row = ui.hit.screen_first_row + usize::from(row - r.y - 1);
    if buffer_row >= lines.len() {
        return None;
    }
    let pane_row = buffer_row + 1;
    let pane_col = usize::from(col - r.x);
    let flush = matches!(
        m.kind,
        MouseEventKind::Up(_) | MouseEventKind::ScrollUp | MouseEventKind::ScrollDown
    );
    crate::keys::translate_mouse(m, pane_row, pane_col).map(|bytes| (bytes, flush))
}

#[cfg(test)]
mod needs_you_click_tests {
    //! Wave 651 (live find under load): the needs-you box clicked past what
    //! it paints — the top border underflowed onto the FIRST parked run, and
    //! with five runs parked the bottom border mapped onto an INVISIBLE fifth
    //! workflow. A click lands only on a row the box paints; the disclosure
    //! row (and only it, among the hidden) opens [2] on the first parked run.

    use super::*;
    use crate::ui::direct_mode_tests::ui_with_engine;
    use crossterm::event::{
        KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
    };
    use ratatui::layout::Rect;

    fn click(col: u16, row: u16) -> MouseEvent {
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: col,
            row,
            modifiers: KeyModifiers::NONE,
        }
    }

    fn five_parked() -> (Ui, Board) {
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
        ui.view = View::Screen;
        // The stand's box: 6 rows tall (4 inner), 26 wide.
        ui.hit.needs = Rect::new(0, 20, 26, 6);
        let b = ui.board.blocking_read().clone();
        (ui, b)
    }

    #[test]
    fn a_click_on_a_painted_row_jumps_to_that_workflow() {
        let (mut ui, b) = five_parked();
        handle_mouse(&mut ui, &b, click(10, 21)); // inner row 0
        assert_eq!(ui.view, View::Workflows, "the jump happens");
        let rows = board_rows(&b);
        assert_eq!(
            rows.get(ui.wf_idx).map(|(w, _)| w.id.as_str()),
            Some("a"),
            "the first parked run: {}",
            rows.get(ui.wf_idx)
                .map(|(w, _)| w.name.clone())
                .unwrap_or_default()
        );
        // The box is painted on [1] only — the wave-729 contract. Back to
        // the screen view (esc from the board), then the second painted
        // row jumps to the second run. (The old form clicked the box AFTER
        // the first jump had already moved to [2] — that path went through
        // the STALE rect, the invisible-surface class this wave closed.)
        ui.view = View::Screen;
        handle_mouse(&mut ui, &b, click(10, 22)); // inner row 1
        let rows = board_rows(&b);
        assert_eq!(
            rows.get(ui.wf_idx).map(|(w, _)| w.id.as_str()),
            Some("b"),
            "the second row is the second run"
        );
    }

    #[test]
    fn a_click_on_a_hidden_row_never_jumps_to_an_invisible_workflow() {
        let (mut ui, b) = five_parked();
        // The bottom border row: the old mapping landed on needs[4] — the
        // fifth run, which the four-row box does not paint.
        handle_mouse(&mut ui, &b, click(10, 25));
        assert_eq!(ui.view, View::Screen, "a border is not a row: no jump");
        // The top border used to underflow (saturating) onto row 0.
        handle_mouse(&mut ui, &b, click(10, 20));
        assert_eq!(ui.view, View::Screen, "the top border is not a row either");
    }

    #[test]
    fn the_disclosure_row_opens_the_board_on_the_first_parked_run() {
        let (mut ui, b) = five_parked();
        // inner row 3 = the `… +2 more — [2]` row (three names above it).
        handle_mouse(&mut ui, &b, click(10, 24));
        assert_eq!(ui.view, View::Workflows, "the disclosure opens [2]");
        let rows = board_rows(&b);
        assert_eq!(
            rows.get(ui.wf_idx).map(|(w, _)| w.id.as_str()),
            Some("a"),
            "on the FIRST parked run, not a hidden one"
        );
    }

    #[test]
    fn four_parked_rows_stay_fully_clickable() {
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
            ];
        }
        ui.view = View::Screen;
        ui.hit.needs = Rect::new(0, 20, 26, 6);
        let b = ui.board.blocking_read().clone();
        handle_mouse(&mut ui, &b, click(10, 24)); // inner row 3 — the 4th name
        assert_eq!(
            ui.view,
            View::Workflows,
            "all four rows jump (no more-row yet)"
        );
        let rows = board_rows(&b);
        assert_eq!(rows.get(ui.wf_idx).map(|(w, _)| w.id.as_str()), Some("d"));
    }

    /// Guard so the module never rots into a compile-only shape: keys still
    /// route through handle_key on the same state (the box is mouse-only).
    #[test]
    fn the_board_jump_lands_on_a_real_workflow_row() {
        let (mut ui, b) = five_parked();
        ui.view = View::Workflows;
        ui.wf_idx = 0;
        // j moves within the board (the jump target must be a real item).
        crate::ui::handle_key(
            &mut ui,
            &b,
            KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE),
        )
        .unwrap();
        assert!(ui.wf_idx >= 1, "j moves on the board");
    }
}

#[cfg(test)]
mod stale_sidebar_tests {
    //! Wave 729 (live find): on [2] the hit.agents/hit.needs rects are
    //! STALE — recorded by the last [1] render. The mouse consulted them,
    //! so a click on a workflow row inside the left 26 columns selected an
    //! INVISIBLE agent (the board row was never reached), and a click on
    //! the board's bottom-left jumped to the first parked run while no
    //! needs-you box was anywhere on screen. A click only counts where the
    //! surface is painted — per view (the wave-651 rule, now view-gated).

    use super::*;
    use crate::ui::direct_mode_tests::ui_with_engine;
    use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
    use ratatui::layout::Rect;

    fn click(col: u16, row: u16) -> MouseEvent {
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: col,
            row,
            modifiers: KeyModifiers::NONE,
        }
    }

    /// The live [2] the wave found it on: one parked, one ended; the hit
    /// rects still hold what [1] recorded before the Tab.
    fn board_after_tab_from_screen(view: View) -> (Ui, Board) {
        let (mut ui, _cap) = ui_with_engine();
        let now = drover_core::now_ms();
        let mk = |id: &str, name: &str, state: &str| drover_core::workflow::Workflow {
            id: id.into(),
            name: name.into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: true,
            state: state.into(),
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
                mk("a", "m729", "needs_human"),
                mk("b", "m729b", "ended:failed"),
            ];
        }
        ui.view = view;
        // What [1] recorded: agents strip rows 1..36 (0-based), the
        // needs-you box rows 37..42 — both in the left 26 columns.
        ui.hit.agents = Rect::new(0, 1, 26, 36);
        ui.hit.needs = Rect::new(0, 37, 26, 6);
        // The board paints full-width (y=1, h=40, w=86); group headers
        // make the display items: 0 header, 1 m729, 2 header, 3 m729b.
        ui.hit.wf_list = Rect::new(0, 1, 86, 40);
        ui.wf_item_of = vec![1, 3];
        let b = ui.board.blocking_read().clone();
        (ui, b)
    }

    #[test]
    fn a_board_row_click_reaches_the_row_through_the_stale_sidebar_rect() {
        let (mut ui, b) = board_after_tab_from_screen(View::Workflows);
        ui.wf_idx = 1; // selection sits on m729b (where the live wave left it)
                       // Click m729's display row (item 1 → 0-based row 3): before the
                       // fix the stale agents strip swallowed this into select_agent.
        handle_mouse(&mut ui, &b, click(10, 3));
        assert_eq!(ui.wf_idx, 0, "the clicked row wins: m729 is selected");
        assert_eq!(ui.view, View::Workflows);
        // And the reverse: click m729b's row (item 3 → row 5).
        handle_mouse(&mut ui, &b, click(10, 5));
        assert_eq!(ui.wf_idx, 1, "the other row is clickable too");
    }

    #[test]
    fn a_board_click_never_selects_an_invisible_agent() {
        let (mut ui, b) = board_after_tab_from_screen(View::Workflows);
        // A left-column click in the stale strip area that is NOT a board
        // row (between rows): the sidebar is not painted here — nothing
        // may happen at all.
        handle_mouse(&mut ui, &b, click(5, 20));
        assert_eq!(ui.agent_idx, 0, "no invisible agent select");
        assert_eq!(ui.wf_idx, 0, "the board selection did not move");
        assert_eq!(ui.view, View::Workflows);
    }

    #[test]
    fn ctrl_click_on_a_board_row_toggles_its_mark() {
        // The checkbox (compozy's row-click selection): ctrl+click aims AND
        // toggles — the same `wf_multi` set Space drives, so mouse and
        // keyboard can never disagree about what dies together. A plain
        // click stays aim-only.
        let (mut ui, b) = board_after_tab_from_screen(View::Workflows);
        handle_mouse(
            &mut ui,
            &b,
            MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: 10,
                row: 3,
                modifiers: KeyModifiers::CONTROL,
            },
        );
        assert_eq!(ui.wf_idx, 0, "the click still aims");
        assert_eq!(ui.wf_multi, vec!["a".to_string()], "m729 is marked");
        handle_mouse(
            &mut ui,
            &b,
            MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: 10,
                row: 3,
                modifiers: KeyModifiers::CONTROL,
            },
        );
        assert!(ui.wf_multi.is_empty(), "the second ctrl+click unmarks");
        // The other row joins the set on its own ctrl+click (item 3 → row 5).
        handle_mouse(
            &mut ui,
            &b,
            MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: 10,
                row: 5,
                modifiers: KeyModifiers::CONTROL,
            },
        );
        assert_eq!(ui.wf_multi, vec!["b".to_string()]);
    }

    #[test]
    fn a_bottom_left_board_click_does_not_jump_to_needs_you() {
        let (mut ui, b) = board_after_tab_from_screen(View::Workflows);
        ui.wf_idx = 1;
        // The stale needs-you rect (rows 37..42): on [2] the box does not
        // exist — this click used to jump wf_idx to the first parked run.
        handle_mouse(&mut ui, &b, click(5, 38));
        assert_eq!(ui.view, View::Workflows, "no needs-you jump");
        assert_eq!(ui.wf_idx, 1, "the selection stays where it was");
    }

    #[test]
    fn the_needs_you_box_still_works_where_it_is_painted() {
        let (mut ui, b) = board_after_tab_from_screen(View::Screen);
        // Same coordinates, but now on [1] — the box IS painted there.
        handle_mouse(&mut ui, &b, click(5, 38));
        assert_eq!(ui.view, View::Workflows, "the painted box still jumps");
        assert_eq!(ui.wf_idx, 0, "lands on the first parked run");
    }

    /// The mouse's path to the commands (wave 928, herdr's context_menu
    /// lesson): a right click AIMES the row under the pointer and opens the
    /// view's palette — the commands of the aimed surface, one gesture.
    fn rclick(col: u16, row: u16) -> MouseEvent {
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Right),
            column: col,
            row,
            modifiers: KeyModifiers::NONE,
        }
    }

    #[test]
    fn a_right_click_aims_the_board_row_and_opens_its_palette() {
        let (mut ui, b) = board_after_tab_from_screen(View::Workflows);
        ui.wf_idx = 1; // the selection sits on m729b
        handle_mouse(&mut ui, &b, rclick(10, 3)); // m729's display row
        assert_eq!(ui.wf_idx, 0, "the right click aims the clicked row");
        assert!(
            matches!(ui.modal, Some(Modal::Palette { .. })),
            "the view's palette opens: {:?}",
            ui.modal
        );
    }

    #[test]
    fn a_right_click_on_the_screen_is_nothing_the_agent_keeps_its_keys() {
        let (mut ui, b) = board_after_tab_from_screen(View::Screen);
        let before = ui.wf_idx;
        handle_mouse(&mut ui, &b, rclick(10, 3));
        assert!(
            ui.modal.is_none(),
            "no palette on the agent's screen: {:?}",
            ui.modal
        );
        assert_eq!(ui.wf_idx, before, "the selection does not move either");
    }
}

#[cfg(test)]
mod mouse_sel_tests {
    //! The mouse drag-selects on the agent's screen (mouse_sel.rs): press
    //! plants the anchor, drag grows it in buffer coordinates, release
    //! copies at once (copy_on_select, herdr's default). A just-click and
    //! a release outside the pane select nothing; any key press or an
    //! agent/pane switch clears the gesture — a selection must never paint
    //! under a foreign pane's header.

    use super::*;
    use crate::ui::direct_mode_tests::ui_with_engine;
    use crate::ui::handle_key;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEventKind};
    use ratatui::layout::Rect;

    fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, mods)
    }

    /// [1]'s recorded rects: the pane box at (26, 1) 118×36, viewport
    /// starting at buffer row 0 (the fixture's "render").
    fn sel_ui() -> Ui {
        let (mut ui, _cap) = ui_with_engine();
        ui.view = View::Screen;
        ui.screen = "alpha beta\ngamma delta\nepsilon zeta\nprompt$ \nline five\nline six".into();
        ui.screen_h = 10;
        ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
            target: "ra:1.0".into(),
            pane_id: "%1".into(),
            session: "ra".into(),
            window: "1".into(),
            command: "bash".into(),
            dead: false,
        }];
        ui.hit.screen = Rect::new(26, 1, 118, 36);
        ui.hit.screen_first_row = 0;
        ui
    }

    fn press(col: u16, row: u16) -> MouseEvent {
        mouse(MouseEventKind::Down(MouseButton::Left), col, row)
    }

    fn drag(col: u16, row: u16) -> MouseEvent {
        mouse(MouseEventKind::Drag(MouseButton::Left), col, row)
    }

    fn release(col: u16, row: u16) -> MouseEvent {
        mouse(MouseEventKind::Up(MouseButton::Left), col, row)
    }

    fn mouse(kind: MouseEventKind, col: u16, row: u16) -> MouseEvent {
        MouseEvent {
            kind,
            column: col,
            row,
            modifiers: KeyModifiers::NONE,
        }
    }

    fn board_of(ui: &Ui) -> Board {
        ui.board.blocking_read().clone()
    }

    #[test]
    fn press_drag_release_copies_the_dragged_text() {
        let mut ui = sel_ui();
        let b = board_of(&ui);
        // The box sits at (26, 1): inner origin is (27, 2). The press at
        // (30, 5) is buffer (3, 3) — "prompt$ "'s 'm'; the drag to (32, 6)
        // is buffer (4, 5) — "line f". The release yanks "mpt$ \nline f"
        // — 12 chars.
        handle_mouse(&mut ui, &b, press(30, 5));
        assert!(ui.mouse_sel.is_some(), "the press plants the gesture");
        handle_mouse(&mut ui, &b, drag(32, 6));
        let sel = ui.mouse_sel.expect("the drag grows the gesture");
        assert_eq!(
            (sel.anchor, sel.cursor),
            (
                crate::copy_mode::Pos { row: 3, col: 3 },
                crate::copy_mode::Pos { row: 4, col: 5 }
            ),
            "screen cells map through the recorded viewport slice"
        );
        handle_mouse(&mut ui, &b, release(32, 6));
        let last = ui
            .toasts
            .last()
            .map(|t| t.text().to_string())
            .unwrap_or_default();
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("copied 12 chars · ctrl+v pastes")),
            "release copies at once, got: {last}"
        );
        assert!(ui.mouse_sel.is_none(), "the gesture ends at the release");
    }

    #[test]
    fn a_just_click_selects_nothing() {
        let mut ui = sel_ui();
        let b = board_of(&ui);
        handle_mouse(&mut ui, &b, press(30, 5));
        handle_mouse(&mut ui, &b, release(30, 5));
        assert!(
            ui.toasts.is_empty(),
            "a click is not a selection: no yank, no toast"
        );
        assert!(ui.mouse_sel.is_none(), "the gesture is gone either way");
    }

    /// The empty-half drag (live find, waves 1197/1198): a drag whose rows
    /// are empty clamps anchor AND cursor onto one cell (`max_col` of an
    /// empty row is 0) — the collapsed gesture used to die as a
    /// just-click, silent. The pointer moved; the verdict must speak the
    /// same words a copy-mode y on a blank line speaks.
    #[test]
    fn a_drag_over_empty_space_speaks_the_refusal_not_silence() {
        let mut ui = sel_ui();
        ui.screen = "alpha beta\ngamma delta\n\n\nprompt$ \nline five\nline six".into();
        let b = board_of(&ui);
        // Row 2 of the buffer is EMPTY: drover row 4 = buffer row 2. The
        // press and the drag both clamp to col 0 — but the pointer moved.
        handle_mouse(&mut ui, &b, press(30, 4));
        handle_mouse(&mut ui, &b, drag(36, 4));
        handle_mouse(&mut ui, &b, release(36, 4));
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("nothing to copy on this line")),
            "the moved pointer's verdict speaks, got: {:?}",
            ui.toasts.iter().map(|t| t.text()).collect::<Vec<_>>()
        );
        assert!(
            !ui.toasts.iter().any(|t| t.text().contains("copied")),
            "and there is nothing to copy — no yank toast either"
        );
        assert!(ui.mouse_sel.is_none(), "the gesture ended at the release");
        assert!(
            !ui.toasts.is_empty(),
            "silence was the defect: exactly one refusal, not zero toasts"
        );
    }

    #[test]
    fn a_release_outside_the_pane_cancels_the_gesture() {
        let mut ui = sel_ui();
        let b = board_of(&ui);
        handle_mouse(&mut ui, &b, press(30, 5));
        handle_mouse(&mut ui, &b, drag(32, 6));
        // Released over the sidebar — outside the pane box.
        handle_mouse(&mut ui, &b, release(5, 10));
        assert!(
            ui.toasts.is_empty(),
            "the drag died where it left the pane: nothing copied"
        );
        assert!(ui.mouse_sel.is_none(), "the gesture does not linger");
    }

    /// THE wave-933 pin (beside #41, found in 932's live pass): a drag over
    /// a wide-glyph row selects the CELLS under the drag. The old naive map
    /// returned the char of the same index — a release at display column 7
    /// of a CJK row landed on char 7 (`n` of " end"), yanking glyphs the
    /// drag never crossed.
    #[test]
    fn a_drag_over_a_wide_row_selects_the_cells_under_the_pointer() {
        let mut ui = sel_ui();
        ui.screen = format!("{} end\nsecond row", "日".repeat(4));
        let b = board_of(&ui);
        // Inner origin (27, 2): the press at (27, 2) is inner column 0 =
        // glyph 0; the drag to (34, 2) is inner column 7 = glyph 3's right
        // half — cells 0..=7 hold glyphs 0..=3.
        handle_mouse(&mut ui, &b, press(27, 2));
        handle_mouse(&mut ui, &b, drag(34, 2));
        let sel = ui.mouse_sel.expect("the drag grows the gesture");
        assert_eq!(sel.anchor, crate::copy_mode::Pos { row: 0, col: 0 });
        assert_eq!(
            sel.cursor,
            crate::copy_mode::Pos { row: 0, col: 3 },
            "display columns 0..=7 are exactly glyphs 0..=3"
        );
        handle_mouse(&mut ui, &b, release(34, 2));
        let last = ui
            .toasts
            .last()
            .map(|t| t.text().to_string())
            .unwrap_or_default();
        assert!(
            last.contains("copied 4 chars"),
            "the yank reads the dragged glyphs: {last}"
        );
    }

    /// The same map serves copy mode's mouse-driven cursor (the shared
    /// buffer_pos): a drag in copy mode parks the cursor on the glyph under
    /// the pointer, not on the char of the same index.
    #[test]
    fn a_copy_mode_drag_lands_on_the_glyph_under_the_pointer() {
        let mut ui = sel_ui();
        ui.screen = format!("{} end\nsecond row", "日".repeat(4));
        let b = board_of(&ui);
        handle_key(&mut ui, &b, key(KeyCode::F(2), KeyModifiers::NONE)).unwrap();
        assert!(ui.copy.is_some(), "F2 entered copy mode");
        handle_mouse(&mut ui, &b, press(27, 2));
        handle_mouse(&mut ui, &b, drag(34, 2));
        let cp = ui.copy.expect("copy mode held");
        assert_eq!(
            cp.cursor,
            crate::copy_mode::Pos { row: 0, col: 3 },
            "the drag's end cell is glyph 3, not char 7"
        );
        assert_eq!(
            cp.anchor.expect("the press anchors").col,
            0,
            "the press anchored on glyph 0"
        );
    }

    #[test]
    fn a_strip_click_does_not_plant_a_selection() {
        let mut ui = sel_ui();
        ui.panes = vec![
            drover_core::remote_agents_shared::PaneInfo {
                target: "ra:1.0".into(),
                pane_id: "%1".into(),
                session: "ra".into(),
                window: "1".into(),
                command: "bash".into(),
                dead: false,
            },
            drover_core::remote_agents_shared::PaneInfo {
                target: "ra:1.1".into(),
                pane_id: "%2".into(),
                session: "ra".into(),
                window: "1".into(),
                command: "shell".into(),
                dead: false,
            },
        ];
        // The strip is its own row ABOVE the box (row 0 here): its cells
        // are outside hit.screen, so picking a pane must not start a drag.
        ui.hit.panes = Rect::new(26, 0, 118, 1);
        let b = board_of(&ui);
        handle_mouse(&mut ui, &b, press(54, 0)); // segment 2 → the shell pane
        assert!(ui.mouse_sel.is_none(), "the strip keeps its own verb");
        assert_eq!(ui.pane_idx, 1, "the pane was still picked");
    }

    #[test]
    fn any_key_press_clears_the_gesture() {
        let mut ui = sel_ui();
        let b = board_of(&ui);
        handle_mouse(&mut ui, &b, press(30, 5));
        handle_mouse(&mut ui, &b, drag(32, 6));
        handle_key(&mut ui, &b, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
        assert!(
            ui.mouse_sel.is_none(),
            "the keyboard takes the screen back from the mouse"
        );
    }

    #[test]
    fn an_agent_switch_clears_the_gesture() {
        let mut ui = sel_ui();
        let b = board_of(&ui);
        handle_mouse(&mut ui, &b, press(30, 5));
        handle_mouse(&mut ui, &b, drag(32, 6));
        ui.select_agent(0);
        assert!(
            ui.mouse_sel.is_none(),
            "a selection belongs to the pane it was drawn on — never under a foreign header"
        );
    }

    // === the gesture completes (herdr parity, BACKLOG #30) =================

    #[test]
    fn a_double_click_selects_the_word_under_the_cell() {
        let mut ui = sel_ui();
        let b = board_of(&ui);
        // Two press+release pairs on the same cell inside the window. The
        // cell (27+6, 2) is buffer (0,6) — the 'b' of "beta" (cols 6..9).
        handle_mouse(&mut ui, &b, press(33, 2));
        handle_mouse(&mut ui, &b, release(33, 2));
        assert!(
            ui.toasts.is_empty(),
            "the first click is a just-click: nothing copied yet"
        );
        handle_mouse(&mut ui, &b, press(33, 2));
        let sel = ui.mouse_sel.expect("the double-click plants the gesture");
        assert_eq!(
            (sel.anchor, sel.cursor, sel.word),
            (
                crate::copy_mode::Pos { row: 0, col: 6 },
                crate::copy_mode::Pos { row: 0, col: 9 },
                true
            ),
            "the word's inclusive span, not the bare cell"
        );
        handle_mouse(&mut ui, &b, release(33, 2));
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("copied 4 chars · ctrl+v pastes")),
            "release copies the word at once (copy_on_select)"
        );
        assert!(ui.mouse_sel.is_none(), "the gesture ends at the release");
        assert!(
            ui.mouse_gest.drag_edge.is_none(),
            "the release drops the edge hold too"
        );
    }

    #[test]
    fn a_word_drag_takes_whole_words() {
        let mut ui = sel_ui();
        let b = board_of(&ui);
        // Double-click "beta" (buffer (0,6)), then drag into "gamma" —
        // buffer (1,2), 'a'. The word gesture grows to gamma's END (1,4),
        // so the yank covers "beta\ngamma" — 10 chars.
        handle_mouse(&mut ui, &b, press(33, 2));
        handle_mouse(&mut ui, &b, release(33, 2));
        handle_mouse(&mut ui, &b, press(33, 2));
        handle_mouse(&mut ui, &b, drag(29, 3));
        let sel = ui.mouse_sel.expect("the drag grows the word gesture");
        assert_eq!(
            sel.cursor,
            crate::copy_mode::Pos { row: 1, col: 4 },
            "forward of the anchor = the word end under the pointer"
        );
        handle_mouse(&mut ui, &b, release(29, 3));
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("copied 10 chars · ctrl+v pastes")),
            "whole words ride along: {:?}",
            ui.toasts.last().map(|t| t.text())
        );
    }

    #[test]
    fn two_slow_clicks_are_two_clicks() {
        let mut ui = sel_ui();
        let b = board_of(&ui);
        // A stale press (outside the 350ms window): the second press is a
        // fresh gesture, not a double-click.
        ui.mouse_gest.last_press = Some(crate::mouse_sel::PanePress {
            col: 33,
            row: 2,
            at: std::time::Instant::now() - std::time::Duration::from_millis(400),
        });
        handle_mouse(&mut ui, &b, press(33, 2));
        let sel = ui
            .mouse_sel
            .expect("a plain click still plants the gesture");
        assert!(
            !sel.word && sel.anchor == sel.cursor,
            "past the window: the bare cell, no word span"
        );
        handle_mouse(&mut ui, &b, release(33, 2));
        assert!(ui.toasts.is_empty(), "a click copies nothing");
    }

    #[test]
    fn a_double_click_on_whitespace_selects_nothing() {
        let mut ui = sel_ui();
        let b = board_of(&ui);
        // "alpha beta" col 5 is the space: the honest answer is no
        // selection, not a glyph-wide yank of the separator.
        handle_mouse(&mut ui, &b, press(32, 2));
        handle_mouse(&mut ui, &b, release(32, 2));
        handle_mouse(&mut ui, &b, press(32, 2));
        let sel = ui.mouse_sel.expect("the gesture plants, but plain");
        assert!(
            !sel.word && sel.anchor == sel.cursor,
            "whitespace keeps the bare cell"
        );
        handle_mouse(&mut ui, &b, release(32, 2));
        assert!(ui.toasts.is_empty(), "no word, no yank");
    }

    #[test]
    fn a_key_press_clears_the_double_click_memory() {
        let mut ui = sel_ui();
        let b = board_of(&ui);
        handle_mouse(&mut ui, &b, press(33, 2));
        handle_key(&mut ui, &b, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
        assert!(
            ui.mouse_gest.last_press.is_none(),
            "the keyboard takes the screen back ENTIRELY — the next click is a first click"
        );
    }

    #[test]
    fn copy_mode_drag_drives_the_copy_state_not_a_parallel_gesture() {
        let mut ui = sel_ui();
        let b = board_of(&ui);
        // Enter copy mode through the real handler (F2), then press+drag.
        handle_key(&mut ui, &b, key(KeyCode::F(2), KeyModifiers::NONE)).unwrap();
        assert!(ui.copy.is_some(), "copy mode is on");
        // Press (30, 3) is buffer (1,3) — the drag plants anchor AND cursor
        // there (charwise, like `v`), no mouse_sel alongside.
        handle_mouse(&mut ui, &b, press(30, 3));
        assert!(ui.mouse_sel.is_none(), "no parallel gesture in copy mode");
        let st = ui.copy.expect("copy mode owns the selection");
        assert_eq!(
            (st.cursor, st.anchor, st.linewise),
            (
                crate::copy_mode::Pos { row: 1, col: 3 },
                Some(crate::copy_mode::Pos { row: 1, col: 3 }),
                false
            ),
            "the press anchors the copy selection"
        );
        // Drag (35, 4) is buffer (2,8): the cursor extends, anchor stays.
        handle_mouse(&mut ui, &b, drag(35, 4));
        let st = ui.copy.expect("copy mode still owns it");
        assert_eq!(
            (st.cursor, st.anchor),
            (
                crate::copy_mode::Pos { row: 2, col: 8 },
                Some(crate::copy_mode::Pos { row: 1, col: 3 })
            ),
            "the drag extends the copy selection"
        );
        // The release stays silent: copy mode's `y` is the copy verb.
        handle_mouse(&mut ui, &b, release(35, 4));
        assert!(
            ui.toasts.is_empty(),
            "no auto-yank in copy mode — its own keys speak"
        );
    }

    /// The 1323 live find: copy mode's drag held at the pane's edge arms
    /// the SAME tick autoscroll as the plain gesture — but its walk moves
    /// the COPY CURSOR (the mode owns the screen, the wave-778 law: a
    /// viewport-only nudge strands the cursor off it), so a selection can
    /// cross the viewport boundary while held, without a wheel detour.
    /// The drag event itself is the cursor's extension: by the time the
    /// tick fires, the cursor sits at the drag's edge cell — the walk has
    /// headroom only when the viewport is NOT the buffer's head, so the
    /// fixture records a real copy viewport (rows 20..29 shown of 30).
    #[test]
    fn a_copy_mode_drag_at_the_edge_arms_the_hold_and_the_tick_walks_the_cursor() {
        let mut ui = tall_ui();
        let b = board_of(&ui);
        handle_key(&mut ui, &b, key(KeyCode::F(2), KeyModifiers::NONE)).unwrap();
        assert!(ui.copy.is_some(), "copy mode is on");
        ui.hit.screen_first_row = 20; // the copy viewport: rows 20..29 of 30
                                      // Press deep in the buffer (buffer row 28), then drag to the TOP
                                      // edge (row 2 = the box's first inner row, y=1+1): the drag extends
                                      // the cursor ONTO the edge cell (buffer row 20) and arms the hold.
        handle_mouse(&mut ui, &b, press(30, 10));
        let anchor = ui.copy.expect("copy mode owns it").anchor;
        handle_mouse(&mut ui, &b, drag(30, 2));
        assert_eq!(
            ui.mouse_gest.drag_edge,
            Some(1),
            "copy mode arms the same edge hold"
        );
        let held = ui.copy.expect("copy mode owns it").cursor;
        assert_eq!(
            held.row, 20,
            "the drag's edge cell mapped through the recorded viewport"
        );
        ui.step_drag_autoscroll();
        let st = ui.copy.expect("the walk keeps the mode");
        assert_eq!(
            st.cursor.row,
            held.row.saturating_sub(3),
            "one tick = one wheel step — the CURSOR walks"
        );
        assert_eq!(
            st.anchor, anchor,
            "the anchor stays: the walk EXTENDS the selection"
        );
        assert_eq!(
            ui.mouse_gest.drag_edge,
            Some(1),
            "the hold survives the tick — the pointer is still held"
        );
        // The bottom edge walks the cursor back toward live (row 36 maps
        // past the buffer — clamp_to parks it on the last row, 29).
        handle_mouse(&mut ui, &b, drag(30, 36));
        assert_eq!(
            ui.mouse_gest.drag_edge,
            Some(-1),
            "the bottom edge arms too"
        );
        let live = ui.copy.expect("copy mode owns it").cursor;
        assert_eq!(live.row, 29, "the bottom drag parks on the last row");
        ui.step_drag_autoscroll();
        let st = ui.copy.expect("copy mode owns it");
        assert_eq!(
            st.cursor.row, live.row,
            "clamped at live — the walk cannot pass the buffer's end"
        );
        // Back in the middle: the zone disarms, the tick goes quiet.
        handle_mouse(&mut ui, &b, drag(30, 15));
        assert_eq!(ui.mouse_gest.drag_edge, None);
        let keep = ui.copy.expect("copy mode owns it").cursor;
        ui.step_drag_autoscroll();
        assert_eq!(
            ui.copy.expect("copy mode owns it").cursor,
            keep,
            "no edge, no walk"
        );
        // The release drops the hold (the plain-mode law, same release arm).
        handle_mouse(&mut ui, &b, drag(30, 2));
        assert_eq!(ui.mouse_gest.drag_edge, Some(1));
        handle_mouse(&mut ui, &b, release(30, 2));
        assert_eq!(
            ui.mouse_gest.drag_edge, None,
            "a released copy drag must not keep ticking the walk"
        );
    }

    #[test]
    fn a_drag_at_the_pane_edge_arms_the_tick_autoscroll() {
        let mut ui = sel_ui();
        // Room to scroll: 6 lines in a 2-line viewport → max_scroll 4.
        ui.screen_h = 2;
        let b = board_of(&ui);
        handle_mouse(&mut ui, &b, press(40, 10));
        // Drag to the top edge (row 2 = the box's first inner row, y=1+1):
        // the zone arms; the tick walks back in time.
        handle_mouse(&mut ui, &b, drag(40, 2));
        assert_eq!(ui.mouse_gest.drag_edge, Some(1), "the top edge arms");
        ui.step_drag_autoscroll();
        assert_eq!(ui.scroll, 3, "one tick = one wheel step back");
        ui.step_drag_autoscroll();
        assert_eq!(ui.scroll, 4, "clamped at max_scroll");
        // Drag to the bottom edge (row 35 = y+h-2): walking toward live.
        handle_mouse(&mut ui, &b, drag(40, 36));
        assert_eq!(ui.mouse_gest.drag_edge, Some(-1), "the bottom edge arms");
        ui.step_drag_autoscroll();
        assert_eq!(ui.scroll, 1);
        ui.step_drag_autoscroll();
        assert_eq!(ui.scroll, 0, "clamped at live");
        // Back in the middle: the zone disarms, the tick goes quiet.
        handle_mouse(&mut ui, &b, drag(40, 15));
        assert_eq!(ui.mouse_gest.drag_edge, None);
        ui.step_drag_autoscroll();
        assert_eq!(ui.scroll, 0, "no edge, no scroll");
    }

    #[test]
    fn the_release_drops_the_edge_hold() {
        let mut ui = sel_ui();
        let b = board_of(&ui);
        handle_mouse(&mut ui, &b, press(40, 10));
        handle_mouse(&mut ui, &b, drag(40, 2));
        assert_eq!(ui.mouse_gest.drag_edge, Some(1));
        handle_mouse(&mut ui, &b, release(40, 2));
        assert_eq!(
            ui.mouse_gest.drag_edge, None,
            "a released drag must not keep ticking the scroll"
        );
    }

    // === copy mode speaks mouse (wave 778) =================================

    fn tall_ui() -> Ui {
        let mut ui = sel_ui();
        ui.screen = (0..30)
            .map(|i| format!("row {i} padding"))
            .collect::<Vec<_>>()
            .join("\n");
        ui.screen_h = 5;
        ui
    }

    fn wheel_up() -> MouseEvent {
        mouse(MouseEventKind::ScrollUp, 40, 10)
    }

    fn wheel_down() -> MouseEvent {
        mouse(MouseEventKind::ScrollDown, 40, 10)
    }

    /// The old behavior scrolled the VIEWPORT under a stationary cursor —
    /// the cursor stranded off screen (copy mode's whole point is seeing
    /// it) and a pointless PaneRead fired behind the pin guard. The wheel
    /// now speaks the mode's language: cursor moves, viewport re-pins.
    #[test]
    fn copy_mode_wheel_moves_the_cursor_and_keeps_it_visible() {
        let mut ui = tall_ui();
        let b = board_of(&ui);
        handle_key(&mut ui, &b, key(KeyCode::F(2), KeyModifiers::NONE)).unwrap();
        let st = ui.copy.expect("copy mode is on");
        assert_eq!(st.cursor.row, 29, "entry lands the cursor at the bottom");
        handle_mouse(&mut ui, &b, wheel_down());
        let st = ui.copy.expect("copy mode owns the screen");
        assert_eq!(st.cursor.row, 29, "clamped at the last row");
        assert_eq!(ui.scroll, 0);
        handle_mouse(&mut ui, &b, wheel_up());
        let st = ui.copy.expect("copy mode owns the screen");
        assert_eq!(st.cursor.row, 26, "one wheel = 3 rows up, plain motion");
        assert_eq!(ui.scroll, 0, "still visible in rows 25..30");
        handle_mouse(&mut ui, &b, wheel_up());
        let st = ui.copy.expect("copy mode owns the screen");
        assert_eq!(st.cursor.row, 23);
        assert_eq!(
            ui.scroll, 2,
            "the viewport re-pinned to keep the cursor on screen"
        );
        handle_mouse(&mut ui, &b, wheel_down());
        let st = ui.copy.expect("copy mode owns the screen");
        assert_eq!(st.cursor.row, 26);
        assert_eq!(ui.scroll, 2, "26 is inside rows 23..28 — no nudge");
    }

    /// A double-click inside copy mode takes the word under the cell (the
    /// same span the plain gesture plants); the release stays silent —
    /// `y` remains the copy verb and yanks the word.
    #[test]
    fn copy_mode_double_click_takes_the_word_and_release_stays_silent() {
        let mut ui = sel_ui();
        let b = board_of(&ui);
        handle_key(&mut ui, &b, key(KeyCode::F(2), KeyModifiers::NONE)).unwrap();
        // Two clicks on the 'b' of "beta" (buffer (0,6), word 6..9).
        handle_mouse(&mut ui, &b, press(33, 2));
        handle_mouse(&mut ui, &b, release(33, 2));
        handle_mouse(&mut ui, &b, press(33, 2));
        let st = ui.copy.expect("copy mode owns the selection");
        assert_eq!(
            (st.anchor, st.cursor),
            (
                Some(crate::copy_mode::Pos { row: 0, col: 6 }),
                crate::copy_mode::Pos { row: 0, col: 9 }
            ),
            "the word's inclusive span, not the bare cell"
        );
        assert!(ui.mouse_sel.is_none(), "no parallel gesture");
        handle_mouse(&mut ui, &b, release(33, 2));
        assert!(ui.toasts.is_empty(), "the release stays silent");
        // `y` (copy mode's verb) yanks the word and leaves the mode.
        handle_key(&mut ui, &b, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("copied 4 chars · ctrl+v pastes")),
            "the word rode the selection into the yank"
        );
        assert!(ui.copy.is_none(), "y leaves copy mode");
    }

    // === the copy `/` prompt is a REAL editor (wave 796, the 792/793/794/
    // === 795 class): routing pins through the REAL copy_key ==============

    /// The old push/pop line swallowed the arrows as silent no-ops while
    /// the prompt was open: fix one letter meant retype the query.
    #[test]
    fn the_copy_search_prompt_edits_mid_line_at_the_caret() {
        let mut ui = tall_ui();
        let b = board_of(&ui);
        handle_key(&mut ui, &b, key(KeyCode::F(2), KeyModifiers::NONE)).unwrap();
        handle_key(&mut ui, &b, key(KeyCode::Char('/'), KeyModifiers::NONE)).unwrap();
        assert!(ui.copy_search.is_some(), "the prompt is open");
        for ch in ['r', 'o', 'w'] {
            handle_key(&mut ui, &b, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
        }
        // THE pin: the arrow edits (the old code swallowed it silently).
        handle_key(&mut ui, &b, key(KeyCode::Left, KeyModifiers::NONE)).unwrap();
        handle_key(&mut ui, &b, key(KeyCode::Char('z'), KeyModifiers::NONE)).unwrap();
        let q = ui
            .copy_search
            .as_ref()
            .expect("the prompt stays open — the arrow is not a no-op");
        assert_eq!(q.as_str(), "rozw", "the insert landed AT the caret");
        // ctrl+a + ctrl+k: the whole line dies (caret-0 → kill-to-end).
        handle_key(&mut ui, &b, key(KeyCode::Char('a'), KeyModifiers::CONTROL)).unwrap();
        handle_key(&mut ui, &b, key(KeyCode::Char('k'), KeyModifiers::CONTROL)).unwrap();
        let q = ui.copy_search.as_ref().expect("still open");
        assert_eq!(q.as_str(), "", "the whole line is dead");
        // Esc cancels the PROMPT; copy mode stays (the resurrected-state
        // guard class, ui.rs esc-guard).
        handle_key(&mut ui, &b, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
        assert!(ui.copy_search.is_none(), "esc closes the prompt");
        assert!(ui.copy.is_some(), "esc does NOT leave copy mode");
    }

    /// The commit path survives the editor conversion: ⏎ closes the prompt,
    /// the query rides as copy_last (n/N keep working), the jump lands.
    #[test]
    fn the_prompt_commit_jumps_and_keeps_the_query_for_n_and_n() {
        let mut ui = tall_ui();
        let b = board_of(&ui);
        handle_key(&mut ui, &b, key(KeyCode::F(2), KeyModifiers::NONE)).unwrap();
        handle_key(&mut ui, &b, key(KeyCode::Char('/'), KeyModifiers::NONE)).unwrap();
        for ch in "row 29".chars() {
            handle_key(&mut ui, &b, key(KeyCode::Char(ch), KeyModifiers::NONE)).unwrap();
        }
        handle_key(&mut ui, &b, key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
        assert!(ui.copy_search.is_none(), "⏎ closes the prompt");
        assert_eq!(
            ui.copy_last.as_deref(),
            Some("row 29"),
            "the committed query rides for n/N"
        );
        let st = ui.copy.as_ref().expect("copy mode stays");
        assert_eq!(st.cursor.row, 29, "the jump landed on the match");
        assert!(ui.copy_hit.is_some(), "the ⌕ i/n indicator speaks");
    }

    /// The contrast pin: outside copy mode the wheel keeps its own verb.
    #[test]
    fn wheel_outside_copy_mode_still_scrolls_the_viewport() {
        let mut ui = tall_ui();
        ui.screen_h = 2; // 30 lines in a 2-line viewport: room to scroll
        let b = board_of(&ui);
        handle_mouse(&mut ui, &b, wheel_up());
        assert_eq!(ui.scroll, 3, "the viewport scrolled, no cursor involved");
        assert!(ui.copy.is_none());
        handle_mouse(&mut ui, &b, wheel_down());
        assert_eq!(ui.scroll, 0, "back to live");
    }

    /// The live answer of wave 777 (the 776 record said "cancel" and was
    /// wrong — grep -n's 1-based numbering was misread as 0-based): the
    /// release ON the border row is INSIDE the recorded rect, and the walk
    /// yanks (the border maps onto the text — the wave-775 contract). One
    /// row above the box is outside: honest cancel, nothing copied.
    #[test]
    fn the_edge_release_yanks_the_walk_and_the_row_above_cancels() {
        let mut ui = sel_ui();
        let b = board_of(&ui);
        // The box (26,1,118,36): its border row 1 arms the autoscroll AND
        // receives the release — the walked range copies.
        handle_mouse(&mut ui, &b, press(40, 10));
        handle_mouse(&mut ui, &b, drag(40, 1));
        assert_eq!(ui.mouse_gest.drag_edge, Some(1));
        handle_mouse(&mut ui, &b, release(40, 1));
        let yanks = |ui: &Ui| {
            ui.toasts
                .iter()
                .filter(|t| t.text().contains("copied"))
                .count()
        };
        assert_eq!(yanks(&ui), 1, "the border row is text: the walk is copied");
        // The row ABOVE the box (row 0 < y=1) is outside the pane — the
        // gesture dies without a yank (the 775 rule, untouched).
        handle_mouse(&mut ui, &b, press(40, 10));
        handle_mouse(&mut ui, &b, drag(40, 1));
        handle_mouse(&mut ui, &b, release(40, 0));
        assert_eq!(
            yanks(&ui),
            1,
            "the row above the box cancels: still exactly one yank toast"
        );
    }
}

#[cfg(test)]
mod hosts_wheel_tests {
    //! The wheel on [3] drives the SAME cursor the j/k keys drive: one
    //! tree row per step, the focus (and the card) following it. The old
    //! wheel moved a silent `model_idx` re-aim instead — nothing visible
    //! moved on [3] (the cursor and the card follow `tree_idx`), and the
    //! next [1] landing switched to a host nobody had seen selected ("the
    //! mouse drives the invisible", the stale-sidebar class).

    use super::*;
    use crate::ui::direct_mode_tests::{agent, ui_with_engine};
    use crossterm::event::{KeyModifiers, MouseEventKind};

    fn wheel(kind: MouseEventKind) -> MouseEvent {
        MouseEvent {
            kind,
            column: 10,
            row: 5,
            modifiers: KeyModifiers::NONE,
        }
    }

    fn hosts_ui(names: &[&str]) -> (Ui, Board) {
        let (mut ui, _cap) = ui_with_engine();
        {
            let mut b = ui.board.blocking_write();
            b.agents = names.iter().map(|n| agent(n)).collect();
        }
        ui.view = View::Hosts;
        let b = ui.board.blocking_read().clone();
        (ui, b)
    }

    /// The right click aims the tree row and opens the palette WITHOUT
    /// reshaping the tree (wave 928): no unfold on a host row, no dive on
    /// a pane row — a menu gesture leaves the tree as it found it.
    #[test]
    fn a_right_click_aims_the_tree_row_and_never_unfolds_it() {
        use crossterm::event::{MouseButton, MouseEvent};
        use ratatui::layout::Rect;
        let (mut ui, b) = hosts_ui(&["kkk", "local"]);
        ui.hit.agents = Rect::new(0, 1, 26, 36);
        ui.tree_offset = 0;
        let folded_before = ui.expanded.clone();
        let ev = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Right),
            column: 10,
            row: 2, // tree line 0: the first host row
            modifiers: KeyModifiers::NONE,
        };
        handle_mouse(&mut ui, &b, ev);
        assert_eq!(ui.tree_idx, 0, "the right click aims the clicked row");
        assert_eq!(
            ui.expanded, folded_before,
            "a menu gesture does not unfold the tree"
        );
        assert!(
            matches!(ui.modal, Some(Modal::Palette { .. })),
            "the hosts palette opens: {:?}",
            ui.modal
        );
    }

    /// The root pin: the wheel moves the VISIBLE cursor, and the focus
    /// (with the recorded name) follows it. The old code moved only a
    /// silent agent re-aim — `tree_idx` stayed put and nothing on [3]
    /// answered the wheel.
    #[test]
    fn the_hosts_wheel_walks_the_tree_and_the_focus_follows() {
        let (mut ui, b) = hosts_ui(&["kkk", "local"]);
        handle_mouse(&mut ui, &b, wheel(MouseEventKind::ScrollDown));
        assert_eq!(ui.tree_idx, 1, "one wheel = one tree row");
        assert_eq!(ui.agent_idx, 1, "the focus followed the cursor");
        assert_eq!(
            ui.sel_name, "local",
            "the aim is recorded (roster changes re-aim by name)"
        );
        let rows = hosts_tree(&b, &ui);
        assert_eq!(
            rows[ui.tree_idx].agent_idx, ui.agent_idx,
            "the card names the host the cursor is on"
        );
        handle_mouse(&mut ui, &b, wheel(MouseEventKind::ScrollUp));
        assert_eq!(ui.tree_idx, 0, "the wheel walks back");
        assert_eq!(ui.agent_idx, 0);
    }

    /// The edges clamp exactly like the keys do.
    #[test]
    fn the_hosts_wheel_stops_at_the_edges() {
        let (mut ui, b) = hosts_ui(&["kkk", "local"]);
        handle_mouse(&mut ui, &b, wheel(MouseEventKind::ScrollUp));
        assert_eq!(ui.tree_idx, 0, "clamped at the first row");
        assert_eq!(ui.agent_idx, 0, "no focus move past the top");
        handle_mouse(&mut ui, &b, wheel(MouseEventKind::ScrollDown));
        handle_mouse(&mut ui, &b, wheel(MouseEventKind::ScrollDown));
        assert_eq!(ui.tree_idx, 1, "clamped at the last row");
        assert_eq!(ui.agent_idx, 1);
    }

    /// A send-only host under the wheel takes the point path: the strip
    /// and the screen clear (nothing foreign survives the move) and the
    /// aim is recorded — the same contract the j/k keys keep.
    #[test]
    fn the_wheel_onto_a_send_only_host_points_without_a_wire() {
        let (mut ui, _cap) = ui_with_engine();
        {
            let mut b = ui.board.blocking_write();
            let mut ghost = agent("ghost");
            ghost.accepts_commands = false;
            b.agents = vec![agent("kkk"), ghost];
        }
        ui.view = View::Hosts;
        ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
            target: "ra:old.0".into(),
            pane_id: "%1".into(),
            session: "ra".into(),
            window: "old".into(),
            command: "bash".into(),
            dead: false,
        }];
        ui.screen = "stale screen".into();
        let b = ui.board.blocking_read().clone();
        handle_mouse(&mut ui, &b, wheel(MouseEventKind::ScrollDown));
        assert_eq!(ui.agent_idx, 1);
        assert_eq!(ui.sel_name, "ghost", "the aim is recorded even send-only");
        assert!(ui.panes.is_empty(), "a send-only host hosts no strip");
        assert!(ui.screen.is_empty(), "no foreign screen under the wheel");
        assert_eq!(ui.scroll, 0, "the scroll belongs to the old host");
    }
}

#[cfg(test)]
mod board_wheel_tests {
    //! The board's wheel and the needs-you jump speak the SAME rows the
    //! keys speak — the FILTERED list. Both used to map through the
    //! unfiltered rows: the wheel could push the cursor past the shown
    //! end (no highlight, mute verbs) and a needs-you jump could land on
    //! a row the applied filter hides — the invisible-selection class.

    use super::*;
    use crate::ui::direct_mode_tests::ui_with_engine;
    use crossterm::event::{
        KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
    };
    use ratatui::layout::Rect;

    fn click(col: u16, row: u16) -> MouseEvent {
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: col,
            row,
            modifiers: KeyModifiers::NONE,
        }
    }

    fn wheel_down() -> MouseEvent {
        MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 40,
            row: 10,
            modifiers: KeyModifiers::NONE,
        }
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn five_parked() -> (Ui, Board) {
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
        ui.view = View::Screen;
        ui.hit.needs = Rect::new(0, 20, 26, 6);
        let b = ui.board.blocking_read().clone();
        (ui, b)
    }

    /// The wheel's cursor must stay inside the rows the board SHOWS: with
    /// one workflow surviving the filter, wheel downs beyond the first row
    /// clamp at it — the selection never sits on a hidden row. The old
    /// unfiltered count walked the cursor to index 3 of a one-row list.
    #[test]
    fn the_wheel_moves_within_the_shown_rows_under_a_filter() {
        let (mut ui, b) = five_parked();
        ui.view = View::Workflows;
        ui.wf_filter.set_text("w651c");
        ui.wf_filter.typing = false;
        for _ in 0..4 {
            handle_mouse(&mut ui, &b, wheel_down());
        }
        let shown = crate::workflows::wf_rows(&b, &ui);
        assert_eq!(ui.wf_idx, 0, "clamped at the one shown row");
        assert!(
            shown.get(ui.wf_idx).is_some(),
            "the cursor sits on a row the board paints"
        );
        // The keyboard shares the currency: j from the same spot stays in
        // the shown rows too (the wheel is no looser than the keys).
        crate::ui::handle_key(&mut ui, &b, key(KeyCode::Char('j'))).unwrap();
        assert_eq!(ui.wf_idx, 0);
    }

    /// Typing is the same context for the wheel: the live matches are the
    /// rows, and the wheel never walks past them mid-word.
    #[test]
    fn the_wheel_stays_within_the_matches_while_typing() {
        let (mut ui, b) = five_parked();
        ui.view = View::Workflows;
        ui.wf_filter.set_text("w651a");
        ui.wf_filter.typing = true;
        for _ in 0..7 {
            handle_mouse(&mut ui, &b, wheel_down());
        }
        let shown = crate::workflows::wf_rows(&b, &ui);
        assert_eq!(shown.len(), 1, "the live matches narrowed to one");
        assert_eq!(ui.wf_idx, shown.len() - 1, "clamped at the last match");
        assert!(shown.get(ui.wf_idx).is_some());
    }

    /// A needs-you click under an applied filter must land the selection
    /// on a VISIBLE row: the filter that hides the target gives way.
    #[test]
    fn a_needs_you_jump_is_visible_when_the_filter_hides_the_target() {
        let (mut ui, b) = five_parked();
        ui.wf_filter.set_text("w651a"); // shown: only `a`; target `c` hidden
        ui.wf_filter.typing = false;
        handle_mouse(&mut ui, &b, click(10, 23)); // inner row 2 → "c"
        assert_eq!(ui.view, View::Workflows);
        assert!(
            ui.wf_filter.is_off(),
            "the filter hiding the target cleared"
        );
        let rows = board_rows(&b);
        assert_eq!(
            rows.get(ui.wf_idx).map(|(w, _)| w.id.as_str()),
            Some("c"),
            "the jump names the clicked run on the unpainted board"
        );
    }

    /// A filter that SHOWS the target survives the jump — the selection
    /// lands within the filtered rows (index spaces differ from the full
    /// list; the mapping must run through the shown rows).
    #[test]
    fn a_needs_you_jump_keeps_a_filter_that_shows_the_target() {
        let (mut ui, b) = five_parked();
        ui.wf_filter.set_text("w651c"); // shown: only `c`
        ui.wf_filter.typing = false;
        handle_mouse(&mut ui, &b, click(10, 23)); // inner row 2 → "c"
        assert_eq!(ui.view, View::Workflows);
        assert_eq!(ui.wf_filter.text(), "w651c", "a showing filter stays");
        let shown = crate::workflows::wf_rows(&b, &ui);
        assert_eq!(
            shown.get(ui.wf_idx).map(|(w, _)| w.id.as_str()),
            Some("c"),
            "the selection is the target INSIDE the shown rows"
        );
    }
}

#[cfg(test)]
mod direct_mouse_forward_tests {
    //! DIRECT hands the pointing device to the pane: over the pane's own
    //! surface a click is the pane's own SGR bytes (the 1014/1148 keyboard
    //! law extended to the mouse; herdr #4685's class). The pins drive the
    //! REAL handler and the REAL send worker: the bytes the fake wire
    //! receives are the bytes the pane's stdin gets.

    use super::*;
    use crate::ui::direct_mode_tests::ui_with_engine;
    use crossterm::event::{
        KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
    };
    use ratatui::layout::Rect;
    use std::time::Duration;

    /// Capture patience (the storm law, freeze_tests wording): these
    /// waits ride in-process workers that answer in µs on an idle
    /// machine, but a loaded machine schedules everyone late — the
    /// deadline exists so a broken worker FAILS instead of hanging, and
    /// it must survive that storm. 30 s still bounds the red.
    const PATIENCE: Duration = Duration::from_secs(30);

    /// The selection fixture, direct. The box at (26, 1) 118×36 — inner
    /// origin (27, 2); a click at (30, 5) is pane cell col 4, row 4.
    fn direct_ui() -> (
        Ui,
        std::sync::mpsc::Receiver<(String, bool, Option<String>)>,
    ) {
        let (mut ui, cap) = ui_with_engine();
        ui.view = View::Screen;
        ui.screen = "alpha beta\ngamma delta\nepsilon zeta\nprompt$ \nline five\nline six".into();
        ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
            target: "ra:1.0".into(),
            pane_id: "%1".into(),
            session: "ra".into(),
            window: "1".into(),
            command: "bash".into(),
            dead: false,
        }];
        ui.hit.screen = Rect::new(26, 1, 118, 36);
        ui.hit.screen_first_row = 0;
        ui.direct = true;
        (ui, cap)
    }

    fn mouse(kind: MouseEventKind, col: u16, row: u16) -> MouseEvent {
        MouseEvent {
            kind,
            column: col,
            row,
            modifiers: KeyModifiers::NONE,
        }
    }

    fn click(col: u16, row: u16, mods: KeyModifiers) -> Vec<MouseEvent> {
        vec![
            MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: col,
                row,
                modifiers: mods,
            },
            MouseEvent {
                kind: MouseEventKind::Up(MouseButton::Left),
                column: col,
                row,
                modifiers: mods,
            },
        ]
    }

    fn board_of(ui: &Ui) -> Board {
        ui.board.blocking_read().clone()
    }

    #[test]
    fn a_direct_click_lands_as_the_panes_own_press_and_release() {
        let (mut ui, cap) = direct_ui();
        let b = board_of(&ui);
        for m in click(30, 5, KeyModifiers::NONE) {
            handle_mouse(&mut ui, &b, m);
        }
        assert!(
            ui.mouse_sel.is_none(),
            "the click is the agent's input, not a drover selection"
        );
        // The whole gesture rides one send (press+release coalesce behind
        // the release's flush): pane cell col 30-26=4, row 4 — 1-based.
        let (text, enter, keys) = cap.recv_timeout(PATIENCE).unwrap();
        assert_eq!(
            text, "\x1b[<0;4;4M\x1b[<0;4;4m",
            "press M + release m, one send, the pane's own cells"
        );
        assert!(!enter && keys.is_none(), "the gesture is literal text");
        assert!(
            cap.try_recv().is_err(),
            "one gesture, one send — no trailing noise"
        );
    }

    #[test]
    fn compose_mode_clicks_still_select() {
        // The same gestures with direct OFF are today's selection: no wire
        // bytes, the drag yanks (a press-drag-release, the 775 family — a
        // just-click consumes the gesture before a drag could grow).
        let (mut ui, cap) = direct_ui();
        ui.direct = false;
        let b = board_of(&ui);
        handle_mouse(
            &mut ui,
            &b,
            mouse(MouseEventKind::Down(MouseButton::Left), 30, 5),
        );
        assert!(cap.try_recv().is_err(), "no bytes: the mouse is drover's");
        handle_mouse(
            &mut ui,
            &b,
            mouse(MouseEventKind::Drag(MouseButton::Left), 32, 6),
        );
        handle_mouse(
            &mut ui,
            &b,
            mouse(MouseEventKind::Up(MouseButton::Left), 32, 6),
        );
        assert!(
            ui.toasts.iter().any(|t| t.text().contains("copied")),
            "the compose drag still selects and copies"
        );
        assert!(cap.try_recv().is_err(), "and still no pane bytes");
    }

    #[test]
    fn direct_wheel_forwards_and_keeps_the_snapshot() {
        let (mut ui, cap) = direct_ui();
        let b = board_of(&ui);
        handle_mouse(&mut ui, &b, mouse(MouseEventKind::ScrollUp, 30, 5));
        let (text, _, _) = cap.recv_timeout(PATIENCE).unwrap();
        assert_eq!(text, "\x1b[<64;4;4M", "wheel up speaks 64, press-only");
        assert_eq!(
            ui.scroll, 0,
            "the snapshot does not scroll — the agent's view moves"
        );
    }

    #[test]
    fn ctrl_click_rides_the_modifier_byte() {
        let (mut ui, cap) = direct_ui();
        let b = board_of(&ui);
        for m in click(30, 5, KeyModifiers::CONTROL) {
            handle_mouse(&mut ui, &b, m);
        }
        let (text, _, _) = cap.recv_timeout(PATIENCE).unwrap();
        assert_eq!(
            text, "\x1b[<16;4;4M\x1b[<16;4;4m",
            "ctrl rides +16 in the button byte"
        );
    }

    #[test]
    fn drag_bytes_coalesce_behind_the_release() {
        let (mut ui, cap) = direct_ui();
        let b = board_of(&ui);
        for m in click(30, 5, KeyModifiers::NONE) {
            handle_mouse(&mut ui, &b, m);
        }
        let press_and_release = cap.recv_timeout(PATIENCE).unwrap();
        assert_eq!(press_and_release.0, "\x1b[<0;4;4M\x1b[<0;4;4m");
        // A drag: motion coalesces — one send when the release flushes.
        handle_mouse(
            &mut ui,
            &b,
            mouse(MouseEventKind::Drag(MouseButton::Left), 31, 5),
        );
        handle_mouse(
            &mut ui,
            &b,
            mouse(MouseEventKind::Drag(MouseButton::Left), 32, 6),
        );
        assert!(
            cap.try_recv().is_err(),
            "motion waits: no wire call per pixel"
        );
        handle_mouse(
            &mut ui,
            &b,
            mouse(MouseEventKind::Up(MouseButton::Left), 33, 6),
        );
        let (text, _, _) = cap.recv_timeout(PATIENCE).unwrap();
        assert_eq!(
            text, "\x1b[<32;5;4M\x1b[<32;6;5M\x1b[<0;7;5m",
            "motion-motion-release, one stream, in order"
        );
    }

    #[test]
    fn borders_and_blank_space_stay_drovers() {
        let (mut ui, cap) = direct_ui();
        let b = board_of(&ui);
        // The top border row (y=1) and the left border column (x=26).
        for m in [
            click(30, 1, KeyModifiers::NONE),
            vec![MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: 26,
                row: 5,
                modifiers: KeyModifiers::NONE,
            }],
        ]
        .concat()
        {
            handle_mouse(&mut ui, &b, m);
        }
        assert!(
            cap.try_recv().is_err(),
            "drover's furniture keeps its verbs — no pane bytes"
        );
        // The pane has 6 lines; the box is 34 inner rows — a click on the
        // blank under the pane is not a click on the agent's screen.
        for m in click(30, 20, KeyModifiers::NONE) {
            handle_mouse(&mut ui, &b, m);
        }
        assert!(
            cap.try_recv().is_err(),
            "the blank below a short pane is drover's, not the pane's"
        );
    }

    #[test]
    fn a_scrolled_snapshot_stays_drovers() {
        let (mut ui, cap) = direct_ui();
        ui.scroll = 3;
        let b = board_of(&ui);
        for m in click(30, 5, KeyModifiers::NONE) {
            handle_mouse(&mut ui, &b, m);
        }
        assert!(
            cap.try_recv().is_err(),
            "history rows are not the live screen the bytes would land on"
        );
        assert!(
            ui.mouse_sel.is_none(),
            "and nothing was selected by accident"
        );
    }

    #[test]
    fn direct_keys_still_flush_a_pending_gesture_first() {
        // Order matters: the pane's stdin is a stream — a typed char
        // pending in the buffer lands BEFORE the mouse bytes appended
        // after it, in one flush.
        let (mut ui, cap) = direct_ui();
        let b = board_of(&ui);
        handle_mouse(&mut ui, &b, mouse(MouseEventKind::ScrollUp, 30, 5));
        let (wheel, _, _) = cap.recv_timeout(PATIENCE).unwrap();
        assert_eq!(
            wheel, "\x1b[<64;4;4M",
            "the wheel's flush carries no strays"
        );
        let mut k = KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE);
        k.kind = KeyEventKind::Press;
        crate::ui::handle_key(&mut ui, &b, k).unwrap();
        assert!(
            cap.try_recv().is_err(),
            "typed text coalesces — the keyboard-quiet flush owns it"
        );
        for m in click(30, 5, KeyModifiers::NONE) {
            handle_mouse(&mut ui, &b, m);
        }
        let (text, _, _) = cap.recv_timeout(PATIENCE).unwrap();
        assert_eq!(
            text, "x\x1b[<0;4;4M\x1b[<0;4;4m",
            "the stream order: typed char first, then the click"
        );
    }
}

#[cfg(test)]
mod link_hover_tests {
    //! The link gesture (herdr's link_hover): ctrl-motion hovers the URL
    //! under the pointer, ctrl-click on the underlined span opens it whole
    //! — the mouse twin of copy mode's `o`. Off a link the ctrl-click
    //! keeps the old path (the selection anchor); any key, an agent switch
    //! or a ctrl-motion off the span clears the hover.

    use super::*;
    use crate::ui::direct_mode_tests::ui_with_engine;
    use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEventKind};
    use ratatui::layout::Rect;

    fn me(kind: MouseEventKind, col: u16, row: u16, ctrl: bool) -> MouseEvent {
        MouseEvent {
            kind,
            column: col,
            row,
            modifiers: if ctrl {
                KeyModifiers::CONTROL
            } else {
                KeyModifiers::NONE
            },
        }
    }

    /// The box at (26, 1): inner origin (27, 2) — buffer col = x−27,
    /// buffer row = y−2 (the mouse_sel fixture's arithmetic). Row 0 reads
    /// `docs at https://a.b/c here`: the url spans buffer cols 8..21.
    fn hover_ui() -> Ui {
        let (mut ui, _cap) = ui_with_engine();
        ui.view = View::Screen;
        ui.screen = "docs at https://a.b/c here\nsecond row".into();
        ui.screen_h = 10;
        ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
            target: "ra:1.0".into(),
            pane_id: "%1".into(),
            session: "ra".into(),
            window: "1".into(),
            command: "bash".into(),
            dead: false,
        }];
        ui.hit.screen = Rect::new(26, 1, 118, 36);
        ui.hit.screen_first_row = 0;
        ui
    }

    fn board_of(ui: &Ui) -> Board {
        ui.board.blocking_read().clone()
    }

    #[test]
    fn a_ctrl_motion_hovers_the_link_under_the_pointer() {
        let mut ui = hover_ui();
        let b = board_of(&ui);
        // Buffer col 8 = the `h` of the scheme: display (35, 2).
        handle_mouse(&mut ui, &b, me(MouseEventKind::Moved, 35, 2, true));
        let h = ui.link_hover.expect("the hover landed");
        assert_eq!(
            (h.row, h.start, h.end),
            (0, 8, 21),
            "the fragment on the pointer's row"
        );
        assert_eq!(h.url, "https://a.b/c");
    }

    #[test]
    fn a_ctrl_motion_off_the_link_clears_the_hover() {
        let mut ui = hover_ui();
        let b = board_of(&ui);
        handle_mouse(&mut ui, &b, me(MouseEventKind::Moved, 35, 2, true));
        assert!(ui.link_hover.is_some());
        // Row 1 ("second row") has no link.
        handle_mouse(&mut ui, &b, me(MouseEventKind::Moved, 35, 3, true));
        assert!(ui.link_hover.is_none(), "the underline follows the pointer");
    }

    #[test]
    fn a_plain_motion_leaves_the_hover_alone() {
        let mut ui = hover_ui();
        let b = board_of(&ui);
        handle_mouse(&mut ui, &b, me(MouseEventKind::Moved, 35, 2, true));
        let before = ui.link_hover.clone();
        // Plain motion forwards nothing and commands nothing: the hover is
        // ctrl's word only.
        handle_mouse(&mut ui, &b, me(MouseEventKind::Moved, 29, 2, false));
        assert_eq!(ui.link_hover, before, "plain motion is inert here");
    }

    #[test]
    fn a_ctrl_click_on_the_link_opens_whole_and_keeps_the_hover() {
        let mut ui = hover_ui();
        let b = board_of(&ui);
        handle_mouse(
            &mut ui,
            &b,
            me(MouseEventKind::Down(MouseButton::Left), 35, 2, true),
        );
        assert!(
            ui.toasts.iter().any(|t| t.text() == "open https://a.b/c"),
            "open_url's own word, got: {:?}",
            ui.toasts.iter().map(|t| t.text()).collect::<Vec<_>>()
        );
        assert!(
            ui.mouse_sel.is_none(),
            "no selection planted: the click was drover's"
        );
        assert!(
            ui.link_hover.is_some(),
            "the pointer has not moved — it still hovers"
        );
    }

    #[test]
    fn a_ctrl_click_off_a_link_keeps_the_old_gesture() {
        let mut ui = hover_ui();
        let b = board_of(&ui);
        // Buffer (2, 0) — `c` of "docs", prose: no link, so the click falls
        // through and plants the selection anchor as any plain click would.
        handle_mouse(
            &mut ui,
            &b,
            me(MouseEventKind::Down(MouseButton::Left), 29, 2, true),
        );
        assert!(ui.link_hover.is_none());
        assert!(
            ui.mouse_sel.is_some(),
            "the carve-out is the link, exactly — prose keeps the anchor"
        );
        assert!(
            ui.toasts.is_empty(),
            "a miss never barks: the miss toast belongs to the deliberate `o`"
        );
    }

    #[test]
    fn any_key_press_clears_the_hover() {
        let mut ui = hover_ui();
        let b = board_of(&ui);
        handle_mouse(&mut ui, &b, me(MouseEventKind::Moved, 35, 2, true));
        assert!(ui.link_hover.is_some());
        crate::ui::handle_key(
            &mut ui,
            &b,
            KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE),
        )
        .unwrap();
        assert!(
            ui.link_hover.is_none(),
            "the keyboard takes the screen back — the underline dies with it"
        );
    }

    #[test]
    fn an_agent_switch_clears_the_hover() {
        let mut ui = hover_ui();
        let b = board_of(&ui);
        handle_mouse(&mut ui, &b, me(MouseEventKind::Moved, 35, 2, true));
        assert!(ui.link_hover.is_some());
        ui.select_agent(0);
        assert!(
            ui.link_hover.is_none(),
            "a link belongs to the pane it was read on — never under a foreign header"
        );
    }
}

#[cfg(test)]
mod scrollbar_drag_tests {
    //! The scrollbar thumb comes alive (herdr's scrollbar drag): press the
    //! track, the reading place parks there; drag, it scrubs; release, the
    //! gesture ends. The track column is the block's right border — drover's
    //! furniture in every mode — so the grab works in DIRECT too, and copy
    //! mode (which owns the screen) never arms one.

    use super::*;
    use crate::ui::direct_mode_tests::ui_with_engine;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEventKind};
    use ratatui::layout::Rect;

    fn board_of(ui: &Ui) -> Board {
        ui.board.blocking_read().clone()
    }

    fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, mods)
    }

    /// A 60-line pane in a 34-row viewport: max_scroll 26, thumb_len 19,
    /// span 15. The track rides the block's right border column (x = 143)
    /// over rows 2..36.
    fn thumb_ui() -> Ui {
        let (mut ui, _cap) = ui_with_engine();
        ui.view = View::Screen;
        ui.screen = (0..60)
            .map(|i| format!("row {i:02} of the long capture"))
            .collect::<Vec<_>>()
            .join("\n");
        ui.screen_h = 34;
        ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
            target: "ra:1.0".into(),
            pane_id: "%1".into(),
            session: "ra".into(),
            window: "1".into(),
            command: "bash".into(),
            dead: false,
        }];
        ui.hit.screen = Rect::new(26, 1, 118, 36);
        ui.hit.screen_first_row = 0;
        ui
    }

    fn down(col: u16, row: u16) -> MouseEvent {
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: col,
            row,
            modifiers: KeyModifiers::NONE,
        }
    }

    fn drag(col: u16, row: u16) -> MouseEvent {
        MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            column: col,
            row,
            modifiers: KeyModifiers::NONE,
        }
    }

    fn up(col: u16, row: u16) -> MouseEvent {
        MouseEvent {
            kind: MouseEventKind::Up(MouseButton::Left),
            column: col,
            row,
            modifiers: KeyModifiers::NONE,
        }
    }

    const TRACK_X: u16 = 143; // hit.screen.x + width - 1

    #[test]
    fn pressing_the_thumb_where_it_stands_is_a_grab_not_a_teleport() {
        let mut ui = thumb_ui();
        let b = board_of(&ui);
        // The live end parks the thumb at the track's bottom edge; its top
        // row sits at track row 15 → screen row 17. The press grabs offset 0
        // and keeps the reading place.
        handle_mouse(&mut ui, &b, down(TRACK_X, 17));
        assert_eq!(ui.mouse_gest.thumb_grab, Some(0), "the thumb's own top");
        assert_eq!(ui.scroll, 0, "a grab is not a jump: live stays live");
        handle_mouse(&mut ui, &b, up(TRACK_X, 17));
        assert_eq!(ui.mouse_gest.thumb_grab, None, "the release ends it");
    }

    #[test]
    fn pressing_the_track_off_the_thumb_jumps_and_grabs() {
        let mut ui = thumb_ui();
        let b = board_of(&ui);
        // The track's second row, far above the live thumb: the pressed row
        // recenters (thumb_len/2 = 9 rides mid-thumb) and the place jumps
        // toward the buffer's top.
        handle_mouse(&mut ui, &b, down(TRACK_X, 3));
        assert_eq!(ui.mouse_gest.thumb_grab, Some(9), "the finger's offset");
        assert_eq!(
            ui.scroll, 26,
            "a top-edge press reads the buffer's top (desired top clamps to 0)"
        );
        handle_mouse(&mut ui, &b, up(TRACK_X, 3));
        assert_eq!(ui.mouse_gest.thumb_grab, None);
    }

    #[test]
    fn the_drag_scrubs_and_the_release_ends_it() {
        let mut ui = thumb_ui();
        let b = board_of(&ui);
        handle_mouse(&mut ui, &b, down(TRACK_X, 3));
        assert_eq!(ui.scroll, 26);
        // Drag down the track: the thumb (and the reading place) follows —
        // a mid-track row reads a mid-buffer place, monotone, never past
        // the frame's own depth.
        handle_mouse(&mut ui, &b, drag(TRACK_X, 17));
        let mid = ui.scroll;
        assert!(
            mid > 0 && mid < 26,
            "a mid-track drag reads a mid-buffer place: {mid}"
        );
        let lower = ui.scroll;
        handle_mouse(&mut ui, &b, drag(TRACK_X, 30));
        assert!(
            ui.scroll < lower,
            "further down the track = closer to live: {lower} → {}",
            ui.scroll
        );
        handle_mouse(&mut ui, &b, drag(TRACK_X, 2));
        assert_eq!(ui.scroll, 26, "back at the top edge = the buffer's top");
        handle_mouse(&mut ui, &b, up(TRACK_X, 2));
        assert_eq!(ui.mouse_gest.thumb_grab, None, "the release ends it");
        let ended = ui.scroll;
        handle_mouse(&mut ui, &b, drag(TRACK_X, 30));
        assert_eq!(
            ui.scroll, ended,
            "a drag without a grab is nobody's gesture"
        );
    }

    #[test]
    fn a_grab_survives_no_release_but_dies_on_any_key() {
        let mut ui = thumb_ui();
        let b = board_of(&ui);
        handle_mouse(&mut ui, &b, down(TRACK_X, 3));
        assert!(ui.mouse_gest.thumb_grab.is_some());
        // The keyboard takes the screen back: the grab rides the same
        // Default the other gestures die on (a stale grab must not eat
        // drags after the operator typed).
        crate::ui::handle_key(&mut ui, &b, key(KeyCode::Char('j'), KeyModifiers::NONE)).unwrap();
        assert_eq!(
            ui.mouse_gest.thumb_grab, None,
            "any key press drops the grab"
        );
    }

    #[test]
    fn copy_mode_never_arms_the_grab() {
        let mut ui = thumb_ui();
        ui.copy = Some(crate::copy_mode::CopyState::default());
        let b = board_of(&ui);
        handle_mouse(&mut ui, &b, down(TRACK_X, 17));
        assert_eq!(
            ui.mouse_gest.thumb_grab, None,
            "the mode owns the screen — its press is its own"
        );
        assert!(ui.copy.is_some(), "copy mode held");
    }

    #[test]
    fn direct_mode_still_scrubs_the_furniture_column() {
        let mut ui = thumb_ui();
        ui.direct = true;
        let b = board_of(&ui);
        // The track column is the block's border — the pane never receives
        // those bytes (direct_bytes hands inner cells only), so the thumb
        // keeps its verb in DIRECT too.
        handle_mouse(&mut ui, &b, down(TRACK_X, 3));
        assert_eq!(ui.mouse_gest.thumb_grab, Some(9), "the border is drover's");
        assert_eq!(ui.scroll, 26);
        handle_mouse(&mut ui, &b, up(TRACK_X, 3));
    }

    #[test]
    fn a_fitting_buffer_falls_through_to_the_old_path() {
        let mut ui = thumb_ui();
        ui.screen = "short\nscreen".into();
        let b = board_of(&ui);
        handle_mouse(&mut ui, &b, down(TRACK_X, 3));
        assert_eq!(
            ui.mouse_gest.thumb_grab, None,
            "no track, no grab — the block border stays the old path"
        );
        assert!(
            ui.mouse_sel.is_some(),
            "the press falls through to the selection anchor"
        );
    }

    // === wave 1392: the wheel over a reading modal scrolls THAT surface ===

    fn mwheel(kind: MouseEventKind) -> MouseEvent {
        MouseEvent {
            kind,
            column: 40,
            row: 10,
            modifiers: KeyModifiers::NONE,
        }
    }

    fn transcript_modal() -> Modal {
        Modal::TaskTranscript {
            wf_name: "w1392".into(),
            agent: "a".into(),
            task: None,
            scroll: 40,
            hx: 0,
            at_tail: true,
            verify: vec![],
            wf_id: None,
            verify_ts: 0,
            receipt: None,
            job: None,
            restore: None,
            filter: None,
            applied: String::new(),
            history: vec![],
            hcur: 0,
        }
    }

    #[test]
    fn the_wheel_scrolls_the_open_transcript_and_up_unpins_the_ride() {
        let (mut ui, _cap) = ui_with_engine();
        let b = board_of(&ui);
        ui.modal = Some(transcript_modal());
        handle_mouse(&mut ui, &b, mwheel(MouseEventKind::ScrollUp));
        if let Some(Modal::TaskTranscript {
            scroll, at_tail, ..
        }) = &ui.modal
        {
            assert_eq!(*scroll, 37, "three lines up — the screen's wheel currency");
            assert!(!*at_tail, "an up-move into history unpins the ride (1225)");
        } else {
            panic!("the transcript stays open under the wheel");
        }
        handle_mouse(&mut ui, &b, mwheel(MouseEventKind::ScrollDown));
        if let Some(Modal::TaskTranscript {
            scroll, at_tail, ..
        }) = &ui.modal
        {
            assert_eq!(*scroll, 40, "the walk is symmetric");
            assert!(
                !*at_tail,
                "a down-move leaves the verdict to the paint — up's unpin stands"
            );
        }
        // End's usize::MAX saturates in place — the wheel cannot wrap it.
        if let Some(Modal::TaskTranscript { scroll, .. }) = ui.modal.as_mut() {
            *scroll = usize::MAX;
        }
        handle_mouse(&mut ui, &b, mwheel(MouseEventKind::ScrollDown));
        if let Some(Modal::TaskTranscript { scroll, .. }) = &ui.modal {
            assert_eq!(*scroll, usize::MAX, "End's last-page word survives");
        }
    }

    #[test]
    fn the_wheel_scrolls_the_open_help_but_not_a_form_contract() {
        let (mut ui, _cap) = ui_with_engine();
        let b = board_of(&ui);
        ui.modal = Some(Modal::Info {
            title: "keys".into(),
            body: "a\nb\nc".into(),
            scroll: 5,
            filter: None,
            applied: String::new(),
        });
        handle_mouse(&mut ui, &b, mwheel(MouseEventKind::ScrollUp));
        if let Some(Modal::Info { scroll, .. }) = &ui.modal {
            assert_eq!(*scroll, 2, "the help reads the wheel too");
        }
        handle_mouse(&mut ui, &b, mwheel(MouseEventKind::ScrollDown));
        if let Some(Modal::Info { scroll, .. }) = &ui.modal {
            assert_eq!(*scroll, 5);
        }
        // A form keeps its contract: the wheel is nothing there — and it
        // must not CLOSE anything (Settings closes on any KEY, not a wheel).
        ui.modal = Some(Modal::Settings);
        handle_mouse(&mut ui, &b, mwheel(MouseEventKind::ScrollUp));
        handle_mouse(&mut ui, &b, mwheel(MouseEventKind::ScrollDown));
        assert!(
            matches!(ui.modal, Some(Modal::Settings)),
            "the wheel opens, closes and recreates nothing on a non-reading modal"
        );
    }

    #[test]
    fn the_wheel_walks_the_journals_cursor_and_the_row_truth_follows() {
        let (mut ui, _cap) = ui_with_engine();
        let b = board_of(&ui);
        // A task row the store keeps: the footer's truth must follow the
        // cursor (wave 773), not stay whatever the opening row spoke.
        let wf = drover_core::Workflow {
            id: "w1392".into(),
            name: "wheel".into(),
            sources: vec![],
            join: drover_core::workflow::Join::All,
            dst_agent: "dst".into(),
            prompt: "do it".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: "armed".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: drover_core::now_ms(),
            state_changed_at: drover_core::now_ms(),
            wake_at: None,
            fired_task_status: None,
        };
        ui.store.insert(&wf).expect("seed");
        ui.store.set_fired("w1392", "t-1392", 1).expect("fired");
        let line = |s: &str| drover_core::board::JournalLine {
            t: 0,
            agent: None,
            line: s.to_string(),
        };
        ui.modal = Some(Modal::Journal {
            entries: vec![line("relay noise"), line("fired task t-1392 → Running")],
            query: crate::text_editor::TextEditor::default(),
            cursor: 0,
            can_stop: false,
            can_read: false,
            hx: 0,
        });
        handle_mouse(&mut ui, &b, mwheel(MouseEventKind::ScrollDown));
        if let Some(Modal::Journal {
            cursor, can_read, ..
        }) = &ui.modal
        {
            assert_eq!(*cursor, 1, "one cursor notch per wheel — the ↑↓ currency");
            assert!(
                *can_read,
                "the truth recomputed for the row the wheel landed on (773)"
            );
        }
        handle_mouse(&mut ui, &b, mwheel(MouseEventKind::ScrollUp));
        if let Some(Modal::Journal {
            cursor, can_read, ..
        }) = &ui.modal
        {
            assert_eq!(*cursor, 0, "and back");
            assert!(!*can_read, "noise speaks of nothing — recomputed again");
        }
        // The cursor never leaves the list (the walk clamps, like ↑↓).
        handle_mouse(&mut ui, &b, mwheel(MouseEventKind::ScrollUp));
        if let Some(Modal::Journal { cursor, .. }) = &ui.modal {
            assert_eq!(*cursor, 0, "clamped at the top");
        }
    }

    #[test]
    fn the_wheel_leaves_the_esc_contract_intact_on_the_real_handler() {
        // The invisible-modal class: a wheel must not bend the keyboard
        // contract. Wheel the open transcript, then the REAL key handler
        // gets Esc — the modal clears, exactly as it does without the wheel.
        let (mut ui, _cap) = ui_with_engine();
        let b = board_of(&ui);
        ui.modal = Some(transcript_modal());
        handle_mouse(&mut ui, &b, mwheel(MouseEventKind::ScrollUp));
        assert!(ui.modal.is_some());
        crate::ui::handle_key(
            &mut ui,
            &b,
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Esc,
                crossterm::event::KeyModifiers::NONE,
            ),
        )
        .expect("esc");
        assert!(
            ui.modal.is_none(),
            "esc closes the wheeled transcript — the contract survives the wheel"
        );
    }

    #[test]
    fn the_wheel_walks_the_model_picker_within_its_shown_set() {
        let (mut ui, _cap) = ui_with_engine();
        let b = board_of(&ui);
        ui.modal = Some(Modal::ModelPicker(crate::model_picker::ModelPickerState {
            agent: "local".into(),
            kind: drover_core::models::AgentKind::Opencode,
            models: vec!["m1".into(), "m2".into(), "m3".into()],
            current: None,
            cursor: 0,
            job: None,
            query: crate::text_editor::TextEditor::default(),
            typing: false,
            path: String::new(),
            win: 0,
        }));
        handle_mouse(&mut ui, &b, mwheel(MouseEventKind::ScrollDown));
        handle_mouse(&mut ui, &b, mwheel(MouseEventKind::ScrollDown));
        if let Some(Modal::ModelPicker(p)) = &ui.modal {
            assert_eq!(p.cursor, 2, "one shown-row per wheel — the picker's own ↑↓");
        }
        // The clamp is the handler's law: the wheel saturates at the shown end.
        for _ in 0..5 {
            handle_mouse(&mut ui, &b, mwheel(MouseEventKind::ScrollDown));
        }
        if let Some(Modal::ModelPicker(p)) = &ui.modal {
            assert_eq!(p.cursor, 2, "the shown set's end holds");
        }
        // And back up past the top — saturates at 0.
        for _ in 0..4 {
            handle_mouse(&mut ui, &b, mwheel(MouseEventKind::ScrollUp));
        }
        if let Some(Modal::ModelPicker(p)) = &ui.modal {
            assert_eq!(p.cursor, 0, "the shown set's top holds");
        }
    }

    #[test]
    fn the_wheel_walks_the_palette_cursor_and_clamps_the_ends() {
        let (mut ui, _cap) = ui_with_engine();
        let b = board_of(&ui);
        let cmd = |label| crate::palette::Cmd {
            label,
            hint: "test",
            key: crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Char('x'),
                crossterm::event::KeyModifiers::NONE,
            ),
        };
        ui.modal = Some(Modal::Palette {
            items: vec![cmd("one"), cmd("two"), cmd("three")],
            query: crate::text_editor::TextEditor::default(),
            cursor: 1,
        });
        handle_mouse(&mut ui, &b, mwheel(MouseEventKind::ScrollDown));
        if let Some(Modal::Palette { cursor, .. }) = &ui.modal {
            assert_eq!(*cursor, 2, "one command per wheel notch");
        }
        handle_mouse(&mut ui, &b, mwheel(MouseEventKind::ScrollUp));
        handle_mouse(&mut ui, &b, mwheel(MouseEventKind::ScrollUp));
        if let Some(Modal::Palette { cursor, .. }) = &ui.modal {
            assert_eq!(*cursor, 0, "the top clamps, like ↑↓");
        }
    }

    #[test]
    fn the_wheel_scrolls_the_envelope_detail_like_the_help() {
        let (mut ui, _cap) = ui_with_engine();
        let b = board_of(&ui);
        let env = drover_core::envelope::Envelope {
            id: "e1394".into(),
            to_agent: "local".into(),
            topic: "handoff".into(),
            payload: "body".into(),
            from: "peer".into(),
            state: "queued".into(),
            task_id: None,
            reply: None,
            created_at: 0,
            delivered_at: None,
            delivery_note: None,
        };
        ui.modal = Some(Modal::EnvelopeDetail {
            env,
            scroll: 9,
            hx: 0,
            row: 0,
            query: crate::text_editor::TextEditor::default(),
        });
        handle_mouse(&mut ui, &b, mwheel(MouseEventKind::ScrollUp));
        if let Some(Modal::EnvelopeDetail { scroll, .. }) = &ui.modal {
            assert_eq!(*scroll, 6, "the reading twin of the help: 3 lines a notch");
        }
        handle_mouse(&mut ui, &b, mwheel(MouseEventKind::ScrollDown));
        if let Some(Modal::EnvelopeDetail { scroll, .. }) = &ui.modal {
            assert_eq!(*scroll, 9, "and back");
        }
    }

    #[test]
    fn the_wheel_scrolls_the_contract_detail_clamped_by_its_board() {
        let (mut ui, _cap) = ui_with_engine();
        let b = board_of(&ui);
        ui.detail = Some(Detail::Workflow("w1392".into()));
        ui.detail_h = 5;
        ui.detail_scroll = 9;
        handle_mouse(&mut ui, &b, mwheel(MouseEventKind::ScrollUp));
        assert_eq!(ui.detail_scroll, 6, "the contract reads the wheel");
        // Down: the workflow is not in the board — total 0 clamps the walk
        // (the bounds recomputed against the live board, the 860 law).
        handle_mouse(&mut ui, &b, mwheel(MouseEventKind::ScrollDown));
        assert_eq!(ui.detail_scroll, 0, "an empty board clamps to the top");
    }
}
