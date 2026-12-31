//! The \[3\] hosts view — the fleet as a tree: host → its CLIs → the
//! panes running each CLI, with the agent-state dots and the fold rails.

use crate::agent_state::AgentState;
use crate::board::Board;
use crate::detail::agent_detail_lines;
use crate::text_editor::TextEditor;
use crate::ui::{
    board_detected, host_diag, hosts_tree, model_picker_for, rescan, simple_block, state_color,
    toast, tree_key, Modal, TreeKind, Ui, View, BG_CMD_TIMEOUT, PAL,
};
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent};
use drover_core::models;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

pub(crate) fn render_hosts(f: &mut Frame, board: &Board, ui: &mut Ui, area: Rect) {
    let [side, detail] =
        Layout::horizontal([Constraint::Length(34), Constraint::Min(8)]).areas(area);

    // The tree, manually windowed so a click maps to exactly one row (a
    // stateful List scrolls itself, which makes row→item guesses wrong).
    let rows = hosts_tree(board, ui);
    if ui.tree_idx >= rows.len() {
        ui.tree_idx = rows.len().saturating_sub(1);
    }
    let inner_h = side.height.saturating_sub(2) as usize;
    // The tree's PageUp/PageDown page by the CURRENT panel height — the
    // screen_h pattern: the renderer is the only one that knows it (a
    // resize mid-session must move the page size too).
    ui.tree_h = inner_h as u16;
    let max_offset = rows.len().saturating_sub(inner_h);
    let mut offset = ui.tree_offset.min(max_offset);
    if ui.tree_idx < offset {
        offset = ui.tree_idx;
    } else if inner_h > 0 && ui.tree_idx >= offset + inner_h {
        offset = ui.tree_idx + 1 - inner_h;
    }
    ui.tree_offset = offset;

    let mut lines: Vec<Line> = Vec::with_capacity(inner_h);
    for (i, r) in rows.iter().enumerate().skip(offset).take(inner_h) {
        let selected = i == ui.tree_idx;
        let base = if selected {
            Style::new().fg(PAL.accent).bold()
        } else {
            Style::new().fg(PAL.text)
        };
        // The lead (rails + caret) glows on the cursor row — the house's
        // one-glyph law ([2] rows, the journal, the palette, the navigator
        // all draw the pointer as an accent `▸ ` at the row's head): a
        // glowing caret IS the cursor, a dim ▸/▾ is only the fold. The
        // 1394 live lesson: the tree's caret sat exactly where every other
        // surface paints its pointer and never glowed — two drivers read
        // the fold mark as the cursor and went looking for the truth in
        // the card.
        let lead_style = if selected {
            base
        } else {
            Style::new().fg(PAL.subtext)
        };
        let mut spans = vec![Span::styled(format!("{}{}", r.prefix, r.caret), lead_style)];
        // The host's pane aggregate (wave 1411): the host row speaks the
        // word its panes already say — folded, cursor elsewhere, it still
        // answers "does this host hold a question". Same slot as the pane
        // rows' own glyph (state rides between the caret and the label),
        // same alphabet, the state's own color.
        if let Some(st) = r.agg {
            spans.push(Span::styled(
                format!("{} ", st.icon()),
                Style::new().fg(state_color(st)),
            ));
        }
        // P1.2: agent-state icon on pane rows (unknown = no marker).
        if r.kind == TreeKind::Pane {
            if let Some(pi) = r.pane_idx {
                if let Some(p) = ui.panes.get(pi) {
                    // The state key is the host's ID (the wave-912 address
                    // truth): two same-named hosts keep their marks apart.
                    let agent = board.agents.get(r.agent_idx).map_or("", |a| a.id.as_str());
                    let state = if p.dead {
                        Some(AgentState::Dead)
                    } else {
                        ui.pane_state(agent, &p.target)
                    };
                    if let Some(st) = state {
                        spans.push(Span::styled(
                            format!("{} ", st.icon()),
                            Style::new().fg(state_color(st)),
                        ));
                    }
                }
            }
        }
        spans.push(Span::styled(r.label.clone(), base));
        if !r.detail.is_empty() {
            spans.push(Span::styled(
                format!("  {}", r.detail),
                Style::new().fg(PAL.subtext),
            ));
        }
        if r.kind == TreeKind::Pane {
            if let Some(pi) = r.pane_idx {
                if pi == ui.pane_idx && r.agent_idx == ui.agent_idx {
                    // Wave 1108 (live find): the mark was the state ●'s twin
                    // — born with the tree (a8f7d80), before P1.2 put state
                    // glyphs on pane rows and before the 703 one-glyph law —
                    // so `✓ w08c ●` read as two contradicting state words
                    // (idle AND working?) and no surface taught the mark.
                    // The aim word is now ◉ in PAL.accent: a glyph the state
                    // vocabulary (● ◐ ✓ ✝) never uses, in the color the
                    // strip already aims with.
                    spans.push(Span::styled(" ◉", Style::new().fg(PAL.accent)));
                }
            }
        }
        lines.push(Line::from(spans));
    }
    if rows.is_empty() {
        lines.push(Line::from(Span::styled(
            "no hosts in the room",
            Style::new().fg(PAL.subtext),
        )));
    }
    f.render_widget(
        Paragraph::new(lines).block(simple_block(" fleet — ←/→ fold · ⏎ open ")),
        side,
    );
    ui.hit.agents = side;

    // Right: the card of the host under the cursor (or of a pane's host).
    let host_ai = rows.get(ui.tree_idx).map_or(ui.agent_idx, |r| r.agent_idx);
    // The card's window belongs to the HOST (wave 867, the 862 fresh-open
    // contract): a fresh host starts its card at the head (no slot yet
    // = 0) and a host visited before keeps its OWN reading place — the
    // slots are per host (the 1111 live leg: the single slot forgot on
    // every host change while this comment promised the keeping).
    let card_id = board.agents.get(host_ai).map(|a| a.id.clone());
    ui.card_agent = card_id.clone();
    let mut card = board
        .agents
        .get(host_ai)
        .map(|a| agent_detail_lines(a, board))
        .unwrap_or_default();
    // On a CLI row, lead with that CLI: it is what the verbs act on.
    if let Some(r) = rows.get(ui.tree_idx) {
        if let Some(kind) = r.cli {
            if r.kind == TreeKind::Cli {
                card.insert(
                    0,
                    Line::from(vec![
                        Span::styled("focus ", Style::new().fg(PAL.subtext)),
                        Span::styled(
                            kind.as_str().to_string(),
                            Style::new().fg(PAL.accent).bold(),
                        ),
                        Span::styled("  — m/K act on this CLI", Style::new().fg(PAL.subtext)),
                    ]),
                );
            }
        }
    }
    // On a pane row, lead with that pane: it is what the cursor is on and
    // what ⏎ opens (the CLI row's focus line, pane edition — the reseat
    // contract's "the card names what the cursor is on").
    if let Some(r) = rows.get(ui.tree_idx) {
        if r.kind == TreeKind::Pane {
            if let Some(pi) = r.pane_idx {
                if let Some(p) = ui.panes.get(pi) {
                    card.insert(
                        0,
                        Line::from(vec![
                            Span::styled("focus ", Style::new().fg(PAL.subtext)),
                            Span::styled(p.target.clone(), Style::new().fg(PAL.accent).bold()),
                            Span::styled("  — ⏎ opens this pane", Style::new().fg(PAL.subtext)),
                        ]),
                    );
                }
            }
        }
    }
    // The title must not advertise verbs the card's host refuses: on a
    // send-only peer every one of them fails fast with a toast (same wave-7
    // honesty as the card body — the frame tells the truth before the key).
    let send_only = matches!(board.agents.get(host_ai), Some(a) if !a.accepts_commands);
    // The reading family's card edition (waves 862/865/866/867): the exact
    // window by LOGICAL rows, long lines CROP — no re-wrap. The card is a
    // pane's share wide on narrow terminals and taller than the pane on
    // low ones (a host with a fistful of CLIs and dialogs); the wrapping
    // paragraph ballooned display rows and pushed the tail — the dialogs,
    // the very thing the card exists to show — below the fold with NO way
    // to reach it: the card had no window and no scroll at all.
    let total = card.len();
    let inner_h = detail.height.saturating_sub(2) as usize;
    let inner_w = detail.width.saturating_sub(2) as usize;
    ui.card_h = detail.height.saturating_sub(2);
    // G's `usize::MAX` lands here: "as far as it goes" = the honest tail.
    // The clamp reads and writes the SHOWN host's own slot — one host's
    // tail never bleeds into another's.
    let card_scroll = card_id
        .as_deref()
        .map(|id| {
            let clamped = crate::transcript::clamp_scroll(ui.card_scroll_of(id), total, inner_h);
            ui.set_card_scroll(id, clamped);
            clamped
        })
        .unwrap_or(0);
    let widest = card
        .iter()
        .map(|l| {
            l.spans
                .iter()
                .map(|s| unicode_width::UnicodeWidthStr::width(s.content.as_ref()))
                .sum::<usize>()
        })
        .max()
        .unwrap_or(0);
    let overflow_v = total > inner_h;
    let cut = crate::detail::cut_word(widest, inner_w);
    let card_title = card_title(send_only, overflow_v, cut, card_scroll, total, inner_w);
    let shown: Vec<Line<'static>> = card
        .iter()
        .skip(card_scroll)
        .take(inner_h)
        .map(|l| crate::detail::hslice_line(l, 0, inner_w))
        .collect();
    // The wheel reads this rect: over the card it scrolls the card, not
    // the tree cursor (the mouse drives the visible, wave 867).
    ui.hit.card = detail;
    f.render_widget(
        Paragraph::new(shown).block(simple_block(&card_title)),
        detail,
    );
}

/// The card's title words (the 773 rule — a hint only where it acts, the
/// detail_title family), fitted against the REAL budget: a title renders
/// between the corners (`width-2`) and the frame truncates whatever is
/// longer — the composer must know that budget, or the frame composes
/// silently. The rank is FACT, place, verbs: the cut fact outranks the
/// scroll place (the 944 law over the 741 convenience) because no key
/// reaches the crop — the card has no ←/→ of its own (the tree's fold
/// owns them), so the title is the fact's ONLY mouth; the place is
/// discoverable (the wheel, `g/G` — the footer names the movers). The
/// 741 priority keeps its letter: the verbs still trail, so a narrow
/// frame takes them first. The place word stays BARE of `↑↓` (wave 948,
/// the 866 word's own sibling — the card has no ↑↓ either; pressing them
/// re-aims the tree and a host change resets the place to the head, the
/// 862 fresh-open contract). And a word speaks WHOLE or stays silent — a
/// clipped word lies in the family's own voice (`scroll 1/1`, `x2`, a
/// `⏎ d` readable as the `d re-scan` verb it is not). A fitting card
/// keeps the quiet verb line. (BACKLOG #64: the old scroll-first order
/// let the frame eat the fact on the very width where the crop exists —
/// ` host card — scroll 1/17┐`.)
pub(crate) fn card_title(
    send_only: bool,
    overflow_v: bool,
    cut: Option<String>,
    scroll: usize,
    total: usize,
    budget: usize,
) -> String {
    use unicode_width::UnicodeWidthStr;
    let verbs = if send_only {
        "send-only: it runs nothing"
    } else {
        "⏎ dialogs · / search · S fleet · m model · K key · d re-scan · D diag"
    };
    let mut facts: Vec<String> = Vec::new();
    if let Some(w) = cut {
        facts.push(w);
    }
    if overflow_v {
        facts.push(format!("scroll {}/{}", scroll + 1, total.max(1)));
    }
    let mut shown: Vec<&str> = Vec::new();
    let mut used = " host card — ".width();
    for w in facts.iter().map(|s| s.as_str()) {
        let sep = usize::from(!shown.is_empty()) * 3;
        if used + sep + w.width() <= budget {
            shown.push(w);
            used += sep + w.width();
        }
    }
    // The verb line rides as its tokens (a prefix of the list, the primary
    // verbs first — the 741 letter: a narrow frame takes the verbs from the
    // tail); a send-only verdict is a one-token list.
    for v in verbs.split(" · ") {
        let sep = usize::from(!shown.is_empty()) * 3;
        if used + sep + v.width() <= budget {
            shown.push(v);
            used += sep + v.width();
        } else {
            break;
        }
    }
    if shown.is_empty() {
        " host card — ".to_string()
    } else {
        format!(" host card — {} ", shown.join(" · "))
    }
}

/// Keep the card and the wire data on the host under the cursor. Returns
/// true when the focus MOVED — that reshapes the tree (pane children
/// attach to the focused host only), so the caller must re-seat the cursor.
/// The tree's own focus move (the card and the verbs follow): used by
/// the cursor steps AND — through [`aim_hosts_at`] — by the journal
/// door's landing. `pub(crate)` so the reaim test family can pre-aim.
pub(crate) fn focus_host(ui: &mut Ui, ai: usize) -> bool {
    if ai == ui.agent_idx {
        return false;
    }
    let a = ui.agents();
    let Some(a) = a.get(ai) else { return false };
    if a.accepts_commands {
        ui.select_agent(ai);
    } else {
        ui.point_agent(ai);
        ui.panes.clear();
        ui.screen.clear();
        ui.scroll = 0;
    }
    true
}

/// The cursor is a ROW index into a tree whose SHAPE follows the focus.
/// After a focus move the row under tree_idx can be a different host —
/// re-seat it on the focused host, or the card shows one host while the
/// verbs act on another (live: the card said `drover` and `m` opened
/// `local`'s model picker). The move is recorded as an aim: the reshapes
/// between keypresses follow the key (wave 784).
fn reseat(ui: &mut Ui, board: &Board) {
    let rows = hosts_tree(board, ui);
    if let Some(i) = rows.iter().position(|r| r.agent_idx == ui.agent_idx) {
        ui.tree_idx = i;
        ui.tree_sel = rows.get(i).map(|r| tree_key(r, board));
    }
}

/// Aim the tree cursor at a host BY NAME (the journal door's landing,
/// wave 879): the same focus+reseat move the tree's own Right uses, so
/// the card, the verbs and the cursor all name ONE host. The address is
/// the resolver's truth (`peer::resolve_target`, the wave-909 rule): an
/// exact id or a UNIQUE name lands on its host; a name that answers to
/// SEVERAL hosts is not an address — `Err` with the resolver's words,
/// never a silent first-twin landing; an unknown name is `Err` too — the
/// caller speaks (the 841 rule). Pure (unit-tested).
pub(crate) fn aim_hosts_at(ui: &mut Ui, board: &Board, name: &str) -> Result<(), String> {
    let target = drover_core::peer::resolve_target(&board.agents, name)?;
    let Some(idx) = board.agents.iter().position(|a| a.id == target) else {
        return Err(format!("{name} is not in the roster"));
    };
    focus_host(ui, idx);
    reseat(ui, board);
    Ok(())
}

/// One step of the tree cursor — the j/k keys AND the wheel share it.
/// The wheel used to drive a silent agent re-aim instead (`model_idx`):
/// nothing on \[3\] moved (the cursor and the card follow `tree_idx`), and
/// the next \[1\] landing switched to a host nobody had seen selected —
/// the "the mouse drives the invisible" class. The step records the new
/// row's key: the reshapes between keypresses re-aim by it (wave 784).
pub(crate) fn step_tree_cursor(ui: &mut Ui, board: &Board, down: bool) {
    let rows = hosts_tree(board, ui);
    let n = rows.len();
    if n == 0 {
        return;
    }
    let idx = ui.tree_idx.min(n - 1);
    ui.tree_idx = if down {
        (idx + 1).min(n - 1)
    } else {
        idx.saturating_sub(1)
    };
    if let Some(r) = rows.get(ui.tree_idx) {
        ui.tree_sel = Some(tree_key(r, board));
        if focus_host(ui, r.agent_idx) {
            reseat(ui, board);
        }
    }
}

/// Page the tree cursor (wave 803): the fleet tree was the LAST list
/// without the wave-10 paging pattern — board, journal, inbox, dialogs,
/// models and src all page, and the tree is the longest list of all
/// (a host with 30 panes was 30+ `j` presses). The page is the tree's
/// CURRENT viewport height (`tree_h`, set by the renderer — the screen_h
/// pattern), and the cursor re-seats exactly like a j/k step: the
/// selection rides the row's key, the focus (and the card) follow it.
pub(crate) fn page_tree_cursor(ui: &mut Ui, board: &Board, down: bool) {
    let rows = hosts_tree(board, ui);
    let n = rows.len();
    if n == 0 {
        return;
    }
    let page = usize::from(ui.tree_h.max(1));
    ui.tree_idx = crate::wf_filter::page_cursor(ui.tree_idx.min(n - 1), n, page, down);
    if let Some(r) = rows.get(ui.tree_idx) {
        ui.tree_sel = Some(tree_key(r, board));
        if focus_host(ui, r.agent_idx) {
            reseat(ui, board);
        }
    }
}

/// Jump the tree cursor to a VISIBLE end (the 1176/1177 dictionary:
/// Home/End walk the shown ends on every list — the tree was the last
/// list without them; its g/G are the card's scroll pair, so the ends
/// needed their own keys). The cursor re-seats exactly like a j/k step:
/// the selection rides the row's key, the focus (and the card) follow it.
pub(crate) fn jump_tree_cursor(ui: &mut Ui, board: &Board, end: bool) {
    let rows = hosts_tree(board, ui);
    let n = rows.len();
    if n == 0 {
        return;
    }
    ui.tree_idx = if end { n - 1 } else { 0 };
    if let Some(r) = rows.get(ui.tree_idx) {
        ui.tree_sel = Some(tree_key(r, board));
        if focus_host(ui, r.agent_idx) {
            reseat(ui, board);
        }
    }
}

pub(crate) fn host_keys(ui: &mut Ui, board: &Board, key: KeyEvent) -> Result<()> {
    // Row-independent verbs answer FIRST — even on an EMPTY tree (a drained
    // roster: the relay went away, every peer left). The fleet search and
    // the help are view verbs (no row decides them — S's own comment says
    // so), and esc must always reach home. The row verbs fall through to
    // the empty-tree guard below.
    match key.code {
        KeyCode::Char('S') => {
            // The FLEET search (wave 786): one query, every drivable host's
            // own BM25 index — the dialogs live on the hosts, and finding
            // "where did we discuss this" should not mean visiting each
            // machine to retype the query. A view verb: no row decides it.
            ui.modal = Some(Modal::FleetSearchForm {
                query: TextEditor::new("", true),
            });
            ui.fleet_search = None;
        }
        KeyCode::Char('?') => {
            ui.modal = Some(Modal::Info {
                title: " help ".into(),
                body: crate::help::HELP.into(),
                scroll: 0,
                filter: None,
                applied: String::new(),
            });
        }
        KeyCode::Esc => crate::ui::esc_home(ui),
        _ => {}
    }
    let rows = hosts_tree(board, ui);
    let n = rows.len();
    if n == 0 {
        // The row verbs answer even with no row to point at (the 853
        // view-verb placement, row-verb edition; the 841 rule — a verb the
        // footer advertises never swallows): `⏎ open · m model · K key ·
        // d re-scan` each speak the roster's situation. Movement stays
        // inert — there is nothing to move through, and an inert arrow is
        // not a dead key (wave 794's empty-line contract).
        if matches!(
            key.code,
            KeyCode::Enter | KeyCode::Char('m') | KeyCode::Char('K') | KeyCode::Char('d')
        ) {
            toast(
                ui,
                "no hosts yet — the tree fills when peers join".into(),
                true,
            );
        }
        return Ok(());
    }
    let idx = ui.tree_idx.min(n - 1);
    let row = rows[idx].clone();
    let row_key = tree_key(&row, board);
    let toggle = |ui: &mut Ui, key: String| {
        if !ui.expanded.remove(&key) {
            ui.expanded.insert(key);
        }
    };
    match key.code {
        KeyCode::Down | KeyCode::Char('j') => step_tree_cursor(ui, board, true),
        KeyCode::Up | KeyCode::Char('k') => step_tree_cursor(ui, board, false),
        // The tree is a list like every other: page it (wave 803 — the
        // wave-10 board pattern's last missing surface).
        KeyCode::PageDown | KeyCode::PageUp => {
            page_tree_cursor(ui, board, key.code == KeyCode::PageDown);
        }
        // The ends join the walk (the 1176/1177 dictionary — Home/End
        // reach the first/last VISIBLE row; the card scroll pair g/G
        // stays untouched, the ends needed their own keys).
        KeyCode::Home => jump_tree_cursor(ui, board, false),
        KeyCode::End => jump_tree_cursor(ui, board, true),
        // The card joins the reading family (wave 867): g/G are its head/
        // tail pair — on a low terminal the dialogs tail sat below the
        // fold with no way to reach it. G means "as far as it goes": the
        // render clamps `usize::MAX` to the honest tail (the card's own
        // height is the renderer's knowledge — the screen_h pattern).
        // Both write the row's OWN host slot (the 1111 leg): one host's
        // place must not bleed into another's, and a round trip keeps it.
        KeyCode::Char('g') => {
            if let Some(id) = board.agents.get(row.agent_idx).map(|a| a.id.clone()) {
                ui.set_card_scroll(&id, 0);
            }
        }
        KeyCode::Char('G') => {
            if let Some(id) = board.agents.get(row.agent_idx).map(|a| a.id.clone()) {
                ui.set_card_scroll(&id, usize::MAX);
            }
        }
        KeyCode::Right | KeyCode::Char('l' | ' ') => {
            // Open (or, if already open, step into the first child).
            if row.caret.trim() == "▸" {
                focus_host(ui, row.agent_idx);
                toggle(ui, row_key.clone());
            } else if row.caret.trim() == "▾" {
                ui.tree_idx = (idx + 1).min(n - 1);
                if let Some(r) = rows.get(ui.tree_idx) {
                    ui.tree_sel = Some(tree_key(r, board));
                    if focus_host(ui, r.agent_idx) {
                        reseat(ui, board);
                    }
                }
            }
        }
        KeyCode::Left | KeyCode::Char('h') => {
            if row.caret.trim() == "▾" {
                toggle(ui, row_key.clone());
            } else if row.prefix.len() > 3 {
                // Jump to the parent row (the nearest shallower one above).
                let depth = row.prefix.chars().count();
                for i in (0..idx).rev() {
                    if rows[i].prefix.chars().count() < depth {
                        ui.tree_idx = i;
                        ui.tree_sel = Some(tree_key(&rows[i], board));
                        if focus_host(ui, rows[i].agent_idx) {
                            reseat(ui, board);
                        }
                        break;
                    }
                }
            }
        }
        KeyCode::Char('d') => {
            // The row is the source of truth — the same host the card shows.
            // (Live: the card said `drover` while the focus was still on the
            // host the cursor had left, and `d` would have re-scanned THAT.)
            if let Some(a) = ui.agents().get(row.agent_idx).cloned() {
                rescan(ui, &a);
            }
        }
        KeyCode::Char('D') => {
            // Host diagnostics (wave 1157): one read-only probe — uptime /
            // memory / disk + the wire's round-trip time — on the row's OWN
            // host. The row is the source of truth (the `d` lesson above).
            if let Some(a) = ui.agents().get(row.agent_idx).cloned() {
                host_diag(ui, &a);
            }
        }
        KeyCode::Char('m') | KeyCode::Enter if row.kind == TreeKind::Cli => {
            // On a CLI row both ⏎ and m edit THAT CLI's model — the row you
            // point at is the thing you mean.
            let Some(a) = ui.agents().get(row.agent_idx).cloned() else {
                return Ok(());
            };
            let Some(kind) = row.cli else {
                toast(ui, "shell panes have no model".into(), true);
                return Ok(());
            };
            // The row's whole Detected — the roots ride to the picker (the
            // companion's config is isolated; kind+home alone would lie).
            let det = board_detected(board, &a.id)
                .and_then(|d| d.iter().find(|x| x.kind == kind).cloned())
                .unwrap_or(models::Detected {
                    kind,
                    home: String::new(),
                    config_root: String::new(),
                    data_root: String::new(),
                });
            model_picker_for(ui, &a, det);
        }
        KeyCode::Char('m') => {
            let Some(a) = ui.agents().get(row.agent_idx).cloned() else {
                return Ok(());
            };
            // A send-only peer runs nothing and is never scanned — refuse
            // HERE, on the host the card shows, instead of falling through to
            // another host's CLIs (live: the card said `drover` and `m`
            // opened `local`'s model picker) or promising a scan that can
            // never come ("still scanning", wave-7 class, verb edition).
            if !a.accepts_commands {
                toast(
                    ui,
                    format!("{} is send-only (it runs nothing)", a.name),
                    true,
                );
                return Ok(());
            }
            let Some(dets) = board_detected(board, &a.id) else {
                toast(
                    ui,
                    "still scanning this host… (auto at startup)".into(),
                    true,
                );
                return Ok(());
            };
            // Shell rows have nothing to edit: a pane (or "… more" row)
            // under the shell pseudo-CLI is bash — the model verb refuses,
            // exactly like it does on the shell CLI row itself (wave 851).
            // Falling back to another CLI's picker from a shell row is the
            // aim-off-the-row lie (the 649 class). Host rows keep the
            // first-editable fallback — THE HOST is the aim there.
            if row.cli.is_none() && row.kind != TreeKind::Host {
                toast(ui, "shell panes have no model".into(), true);
                return Ok(());
            }
            // THE ROW LEADS, like its `K` twin one arm below: a pane/More
            // row carries the CLI it runs under — `m` edits THAT CLI's
            // model, never the host's first editable one (the 855 board
            // lesson, tree edition: on a host with two editable CLIs, `m`
            // on a claude pane row opened opencode's picker). Rows without
            // a CLI of their own (the host row, the shell subtree) keep
            // the first-editable fallback.
            let kind = row
                .cli
                .or_else(|| dets.iter().find(|d| d.kind.editable()).map(|d| d.kind));
            let Some(d) = kind.and_then(|k| dets.iter().find(|x| x.kind == k).cloned()) else {
                toast(ui, format!("no editable CLI on {}", a.name), true);
                return Ok(());
            };
            model_picker_for(ui, &a, d);
        }
        KeyCode::Char('K') => {
            let Some(a) = ui.agents().get(row.agent_idx).cloned() else {
                return Ok(());
            };
            // Same row-is-the-truth contract as `m`: refuse on the send-only
            // host itself, never reach for another host's provider list.
            if !a.accepts_commands {
                toast(
                    ui,
                    format!("{} is send-only (it runs nothing)", a.name),
                    true,
                );
                return Ok(());
            }
            let Some(dets) = board_detected(board, &a.id) else {
                toast(
                    ui,
                    "still scanning this host… (auto at startup)".into(),
                    true,
                );
                return Ok(());
            };
            // Shell rows have no key slot either (the 851 design note:
            // "m/K would refuse there"): a bash pane edits no provider's
            // auth.json — refuse on the row instead of silently opening
            // the first editable CLI's key form. Host rows keep the
            // first-editable fallback — THE HOST is the aim there.
            if row.cli.is_none() && row.kind != TreeKind::Host {
                toast(ui, "shell panes have no key".into(), true);
                return Ok(());
            }
            let kind = row
                .cli
                .or_else(|| dets.iter().find(|d| d.kind.editable()).map(|d| d.kind));
            let Some(kind) = kind else {
                toast(ui, format!("no editable CLI on {}", a.name), true);
                return Ok(());
            };
            let d = dets.iter().find(|d| d.kind == kind).cloned();
            let Some(d) = d else {
                toast(ui, format!("{} not detected here", kind.as_str()), true);
                return Ok(());
            };
            // Providers from the host's auth slots; default = openrouter,
            // or the first existing slot if openrouter is absent.
            // BOUNDED (BACKLOG #15): this sync verb opens the form NOW — a
            // silent host costs the 2 s bg budget + a toast, not 30 s of
            // parked console before the form appears.
            let mut providers = match models::list_providers(
                &models::BoundedCmd(&ui.req, BG_CMD_TIMEOUT),
                &a.id,
                &d,
            ) {
                Ok(v) => v,
                Err(e) => {
                    toast(ui, format!("providers: {e:#}"), true);
                    Vec::new()
                }
            };
            if !providers.contains(&models::DEFAULT_KEY_PROVIDER.to_string()) {
                providers.insert(0, models::DEFAULT_KEY_PROVIDER.into());
            }
            // The form NAMES the file it will write (wave 1031): the
            // operator — and the driver reading the frame — sees WHERE the
            // write lands before ⏎ can fire. The local companion shares
            // XDG_DATA_HOME with the operator (the login-survival
            // invariant): "on local" does NOT mean a sandboxed file.
            let path = models::write_target(&d).unwrap_or_default();
            ui.modal = Some(Modal::KeyForm {
                // The row is the ADDRESS (the 913/914 family): the hybrid
                // aim_prefill — the name when it resolves to exactly this
                // host, the id on a same-named fleet — so the write lands
                // on THE host the row points at, and the form speaks the
                // same word.
                agent: crate::ui::aim_prefill(&board.agents, &a.name, &a.id),
                kind,
                provider: providers
                    .first()
                    .cloned()
                    .unwrap_or_else(|| models::DEFAULT_KEY_PROVIDER.into()),
                value: TextEditor::new("", true),
                path,
            });
        }
        KeyCode::Char('/') => {
            // Search the host's whole dialog history (the agent's own BM25
            // index — "search all the bases on the host", from drover).
            let Some(a) = ui.agents().get(row.agent_idx).cloned() else {
                return Ok(());
            };
            // A send-only peer maintains no index — refuse on the host the
            // card shows instead of opening a form that can only fail.
            if !a.accepts_commands {
                toast(
                    ui,
                    format!("{} is send-only (it runs nothing)", a.name),
                    true,
                );
                return Ok(());
            }
            ui.modal = Some(Modal::SearchForm {
                // The row is the ADDRESS (see the K arm): the hybrid
                // aim_prefill — the search and its hits speak and wire the
                // same host the row pointed at.
                agent: crate::ui::aim_prefill(&board.agents, &a.name, &a.id),
                query: TextEditor::new("", true),
            });
        }
        KeyCode::Enter => match row.kind {
            TreeKind::More => {
                // Reveal the hidden panes of this CLI.
                if let Some(k) = row.more_key {
                    ui.expanded.insert(k);
                }
            }
            TreeKind::Pane => {
                // A pane row is a door into the screen view on that pane.
                // The aim goes through point_agent like every other write
                // (the wave-746 invariant): a raw index write is unrecorded,
                // and an unrecorded focus is the tick's roster re-aim
                // snapping back under the dove-into pane's screen — the
                // alien-screen class, latent while pane rows only exist for
                // the focused host, fatal the day they don't.
                ui.point_agent(row.agent_idx);
                if let Some(pi) = row.pane_idx {
                    ui.view = View::Screen;
                    ui.select_pane(pi);
                }
            }
            _ => {
                // The host's indexed dialogs: pick one → resume it in place.
                let Some(a) = ui.agents().get(row.agent_idx).cloned() else {
                    return Ok(());
                };
                focus_host(ui, row.agent_idx);
                // Wave-7 honesty, verb edition: a send-only peer never
                // indexes dialogs, so "still indexing" would be a forever-lie.
                if !a.accepts_commands {
                    toast(
                        ui,
                        format!("{} is send-only (it runs nothing)", a.name),
                        true,
                    );
                    return Ok(());
                }
                match board.sessions.get(&a.id) {
                    Some(hs) if !hs.list.is_empty() => {
                        ui.modal = Some(Modal::DialogPicker {
                            // The row is the ADDRESS (see the K arm): the
                            // word rides the title and the resume door —
                            // the resume dispatches to THE host picked.
                            agent: crate::ui::aim_prefill(&board.agents, &a.name, &a.id),
                            agent_id: a.id.clone(),
                            sessions: hs.list.clone(),
                            active: hs.active.clone(),
                            cursor: 0,
                            query: crate::text_editor::TextEditor::new("", false),
                            typing: false,
                            win: 0, // fresh open: the const applies until the first paint
                        });
                    }
                    Some(_) => toast(ui, "no dialogs indexed on this host".into(), true),
                    None => toast(ui, "still indexing this host's dialogs…".into(), true),
                }
            }
        },
        // S / ? / esc are handled ABOVE the empty-tree guard — they are
        // row-independent view verbs and must answer on a drained roster.
        _ => {}
    }
    Ok(())
}
