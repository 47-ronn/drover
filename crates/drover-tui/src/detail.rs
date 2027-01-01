//! The detail overlay: the selected workflow's full contract (`wf_
//! detail`) and the selected host's card (`agent_detail_lines`) — the
//! `⏎` answers on the board.

use crate::board::Board;
use crate::ui::{
    open_rearm_form, open_task_transcript, shorten, simple_block, toast, Action, Detail, Modal, Ui,
    PAL,
};
use anyhow::Result;
use crossterm::event::KeyCode;
use drover_core::workflow::Workflow;
use ratatui::layout::Rect;
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};
use ratatui::Frame;

pub(crate) fn render_detail(
    f: &mut Frame,
    board: &Board,
    area: Rect,
    detail: &Detail,
    scroll: &mut usize,
    hx: &mut usize,
    h: &mut u16,
) {
    let text: ratatui::text::Text = match detail {
        Detail::Workflow(id) => match board.workflows.iter().find(|w| w.id == *id) {
            Some(w) => wf_detail(w, board),
            None => ratatui::text::Text::raw(format!("workflow {id} is gone")),
        },
    };
    // Exact-line rendering (the transcript family's decision, BACKLOG #4:
    // "re-wrap не делаем — точный скролл требует слайса"): the window is
    // `skip(scroll) · take(inner_h)` over LOGICAL lines, long lines slice
    // horizontally at `hx` (styles ride — the gate's red is information).
    // The last reading surface without scroll clipped its tail below the
    // fold: a failure note is the marker + the runner's output, a prompt
    // may be dozens of lines — the contract must read WHOLE.
    let total = text.lines.len();
    let inner_h = area.height.saturating_sub(2);
    let inner_w = area.width.saturating_sub(2);
    let widest = text
        .lines
        .iter()
        .map(|l| {
            l.spans
                .iter()
                .map(|s| unicode_width::UnicodeWidthStr::width(s.content.as_ref()))
                .sum::<usize>()
        })
        .max()
        .unwrap_or(0);
    *scroll = crate::transcript::clamp_scroll(*scroll, total, inner_h as usize);
    *hx = crate::hscroll::clamp_h(*hx, widest, inner_w as usize);
    // The keys read the window they'll page (the screen_h/tree_h pattern):
    // the renderer publishes its inner height, detail_key pages by it.
    *h = inner_h;
    f.render_widget(Clear, area);
    let overflow_v = total > inner_h as usize;
    let overflow_h = widest > inner_w as usize;
    let title = match detail {
        Detail::Workflow(_) => detail_title(overflow_v, overflow_h, *scroll, total, *hx),
    };
    let rows: Vec<Line<'static>> = text
        .lines
        .iter()
        .skip(*scroll)
        .take(inner_h as usize)
        .map(|l| hslice_line(l, *hx, inner_w as usize))
        .collect();
    f.render_widget(Paragraph::new(rows).block(simple_block(&title)), area);
}

/// The contract's title words (the 773 rule — a hint only where it acts):
/// the verb set always; the reading place only where it acts — a vertical
/// overflow names the position (`↑↓ scroll 5/42`), a horizontal cut names
/// the window (`x3+`, the transcript's own words; `x0+` = at the head,
/// more to the right — ← reaches it). A fitting contract keeps the quiet
/// verb line: a `1/9` on a fitting page is a lie about needing to scroll.
/// The position sits FIRST after the name — the verbs trail, so a narrow
/// terminal clips the verbs and keeps the place (the 741 priority).
pub(crate) fn detail_title(
    overflow_v: bool,
    overflow_h: bool,
    scroll: usize,
    total: usize,
    hx: usize,
) -> String {
    let base = " workflow · y approve · x cancel · t transcript · J journal · R re-arm · esc back ";
    if !overflow_v && !overflow_h {
        return base.into();
    }
    let mut pos = Vec::new();
    if overflow_v {
        pos.push(format!("↑↓ scroll {}/{}", scroll + 1, total.max(1)));
    }
    if overflow_h {
        pos.push(format!("x{hx}+"));
    }
    format!(
        " workflow · {} · y approve · x cancel · t transcript · J journal · R re-arm · esc back ",
        pos.join(" · ")
    )
}

/// The visible window of a STYLED line at horizontal offset `x`, `w` wide:
/// spans are sliced with their running DISPLAY-column offset, empty ones
/// dropped. The styles ride (the gate's red, the name's accent) —
/// flattening the contract to plain strings would mute the loud state.
/// The columns are DISPLAY cells (wave 868), not chars: a glyph is 1 or 2
/// cells (emoji, box-drawing) and a char-counted slice could still
/// overpaint the pane edge and wrap the tail into the next row. A glyph
/// straddling either edge is dropped — the window stays exact.
/// The named cut (the 944 law — ONE word across the family): `x{N}+`
/// names the width the rows actually slice at, spoken only when a row
/// really exceeds it. The CALLER owns the cut width — the Info popup
/// slices 3 short of the border (the anti-wrap margin: a crop exactly
/// AT the wrap boundary still wraps the tail word), the card, the
/// settings and the diag slice AT the border — so the marker's number
/// differs per surface BY DESIGN; the word and the law do not. A new
/// cropping surface takes this helper, never re-shapes the word: an
/// unnamed cut hides the tails forever (the 863 data lie alive on
/// narrow frames — the poll hint read `min ` for `min 250 ms`).
pub(crate) fn cut_word(widest: usize, cut_w: usize) -> Option<String> {
    (widest > cut_w).then(|| format!("x{cut_w}+"))
}

pub(crate) fn hslice_line(line: &Line<'_>, x: usize, w: usize) -> Line<'static> {
    use unicode_width::UnicodeWidthChar;
    if w == 0 {
        return Line::default();
    }
    let mut out: Vec<Span<'static>> = Vec::new();
    let mut consumed = 0usize; // display columns of the ORIGINAL line consumed
    for span in &line.spans {
        let mut text = String::new();
        let mut crossed = false; // the window's right edge lands mid-span
        for ch in span.content.chars() {
            let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
            if consumed + cw > x + w {
                crossed = true; // the glyph would cross the RIGHT edge
                break;
            }
            if consumed >= x {
                text.push(ch); // starts at/after the LEFT edge — in frame
            }
            consumed += cw;
        }
        if !text.is_empty() {
            out.push(Span::styled(text, span.style));
        }
        if crossed {
            return Line::from(out);
        }
        if consumed >= x + w {
            return Line::from(out);
        }
    }
    Line::from(out)
}

pub(crate) fn wf_detail(w: &Workflow, board: &Board) -> ratatui::text::Text<'static> {
    let mut lines = vec![
        Line::from(vec![
            Span::styled(w.name.clone(), Style::new().bold().fg(PAL.accent)),
            // The id rides as the SHORT handle (id8) — the same currency the
            // journal rows and `drover log` speak. A full 36-char uuid in a
            // card title is machinery the eye cannot read (the 811 rule:
            // names and handles for humans; the full id stays in
            // `drover list`, machine-facing).
            Span::raw(format!("  —  {}", drover_core::engine::short_id(&w.id))),
        ]),
        Line::from(format!("state   {}", w.state)),
        Line::from(format!(
            "join    {} over {} {} → dst {}",
            w.join.as_str(),
            w.sources.len(),
            drover_core::workflow::plural(w.sources.len(), "source", "sources"),
            crate::workflows::dst_word(&w.dst_agent, &board.agents)
        )),
    ];
    // The approval decision's EARLY words (wave 1043 — the 1042 family
    // reaches the reading surface): the roster is re-judged at PAINT time
    // (the 1041 snapshot's own caveat — the roster may change between the
    // arm and the approve), so a contract that cannot complete says so
    // where the contract READS — the surface the human stares at when
    // their y releases the burn (the 1039 live find: a whole follow-up
    // burned to learn what the room already knew). An ACTIVE row only:
    // an ended row's verdict already landed (the wire judged — a "will
    // refuse" on a corpse is the 735 lie). ACTIVE is the MACHINE's word
    // (the 1359 law's reader half): `state_of` parses, so a machine-legal
    // spelling (`" ended:done"`) keeps its silence and a corrupt string —
    // a row nobody can read — gets no advice words either.
    let active = matches!(w.state_of(), Some(s) if !s.is_ended());
    // The fire word rides under the line that names the dst (the join
    // line), the verify word under the verify line — the form's
    // under-the-field law (1042).
    if active {
        if let Some(word) = drover_core::engine::dst_roster_words(&board.agents, w.dst_agent.trim())
        {
            lines.push(crate::forms::words_row(&word));
        }
    }
    // The host's own word for the fired task (`queued`/`running`), from the
    // `fired` poll. Only on a live `fired` row — a terminal row's stale word
    // is history, the note and the log already tell it. The machine says
    // `fired` (the 1359 reader law): any machine-legal spelling rides, an
    // exact-byte compare dropped the word off a machine-fired row. The
    // row's why slot speaks the SAME word through the same derivation
    // (`fired_host_word` — one read, no drift).
    if matches!(w.state_of(), Some(drover_core::workflow::WfState::Fired)) {
        if let Some(word) = crate::workflows::fired_host_word(w) {
            lines.push(Line::from(format!(
                "task    {word} on {}",
                crate::workflows::dst_word(&w.dst_agent, &board.agents)
            )));
        }
    }
    for (i, s) in w.sources.iter().enumerate() {
        lines.push(Line::from(format!("  {}. {}#{}", i + 1, s.agent, s.task)));
    }
    // The prompt is operator text and may be multi-line (CLI --prompt
    // 'line1\nline2'); a raw \n inside one Line is not a row break — it
    // swallows the break and fuses the words (the wave-716 find, note's
    // sibling). Real rows, continuations aligned under the label.
    lines.push(Line::from(format!(
        "prompt  {}",
        w.prompt.lines().next().unwrap_or("")
    )));
    for cont in w.prompt.lines().skip(1) {
        lines.push(Line::from(format!("        {cont}")));
    }
    if w.prompt.is_empty() {
        lines.push(Line::from("prompt  "));
    }
    if let Some(v) = &w.verify {
        lines.push(Line::from(format!("verify  {} $ {}", v.agent, v.command)));
        // The verify word under ITS line (the 1042 law on the reading
        // surface): the half already mutes itself when the dst spoke —
        // the fire refusal makes every later step moot.
        if active {
            if let Some(word) =
                drover_core::engine::verify_roster_words(&board.agents, w.dst_agent.trim(), Some(v))
            {
                lines.push(crate::forms::words_row(&word));
            }
        }
    }
    lines.push(Line::from(format!(
        "iter    {}/{}",
        w.iterations, w.max_iterations
    )));
    // P2 parity: a timed workflow shows WHEN it will fire — but ONLY while
    // the deadline is the row's live contract: the PRE-approval states
    // (`armed`, where the timer IS the contract for the ungated, and the
    // parked `needs_human:*`, where the deadline context belongs to the
    // decision the human is reading). A terminal workflow fires never —
    // the countdown phrase on a corpse is a lie (the wave-735 live find:
    // an `ended:done` contract said "wake fires now"). And a GATED row
    // holds past its deadline (the 1026 invariant, §5: the deadline
    // escapes the join, never the human): the clock never fires this row —
    // the approval does. The arm receipt speaks it (1026: "the gate holds,
    // never fires"); the detail kept promising the fire the gate will not
    // allow — the receipt's own lie, still alive on the decision surface
    // (wave 1044 unifies the grammar). Wave 1045 finishes the sweep:
    // `approved`/`fired`/`verifying` rows NEVER read the deadline again
    // (no engine step consults wake_at past the gate) — the countdown
    // there promised a firing that already happened (fired) or that the
    // next tick decides by other means (approved/verifying). The deadline
    // is spent; silence is the honest absence, the same grammar 735 gave
    // ended rows.
    if let Some(t) = w.wake_at {
        if matches!(
            w.state_of(),
            Some(
                drover_core::workflow::WfState::Armed
                    | drover_core::workflow::WfState::NeedsHuman { .. }
            )
        ) {
            // The machine's armed/needs_human word (the 1359 reader law) —
            // the park REASON after the colon rides the variant, no prefix
            // grammar of our own ("needs_human:no sources — …"; the
            // exact-equality check once missed every real parked row and
            // the lie survived the first live frame; wave 1044).
            if w.require_gate {
                lines.push(Line::from(format!(
                    "wake    {} — the gate holds it: the approval fires, never the deadline",
                    drover_core::engine::fmt_age_until(t)
                )));
            } else {
                lines.push(Line::from(format!(
                    "wake    fires {}",
                    drover_core::engine::fmt_age_until(t)
                )));
            }
        }
    }
    // The gate speaks the truth of its state (the wave-735 live find: a done
    // contract still wore the red "human approval required" the human had
    // released long ago). Pending = loud red; dispatched-or-finished past the
    // gate = released (the log's own words — only an approval dispatches);
    // cancelled = the gate died with the workflow, neither required nor
    // released.
    if w.require_gate {
        let line = if matches!(
            w.state_of(),
            Some(
                drover_core::workflow::WfState::NeedsHuman { .. }
                    | drover_core::workflow::WfState::Armed
            )
        ) {
            Line::from(Span::styled(
                "gate    human approval required",
                Style::new().fg(PAL.red),
            ))
        } else if matches!(
            w.state_of(),
            Some(drover_core::workflow::WfState::Ended {
                ending: drover_core::workflow::Ending::Cancelled,
            })
        ) {
            Line::from("gate    cancelled with the workflow")
        } else {
            Line::from("gate    released by a human")
        };
        lines.push(line);
    }
    if let Some(note) = &w.note {
        // The note is multi-line (a failure note is the marker + newline +
        // the runner's output). A raw \n inside one Line is NOT a row break:
        // ratatui swallows it and fuses the words mid-word (`…big-pickleError:
        // …` — wave 716's live find). Real rows, continuations aligned under
        // the label; the row on the left stays the one-line slice (715).
        let mut note_lines = note.lines();
        if let Some(first) = note_lines.next() {
            lines.push(Line::from(format!("note    {first}")));
        }
        for cont in note_lines {
            lines.push(Line::from(format!("        {cont}")));
        }
        if note.is_empty() {
            lines.push(Line::from("note    "));
        }
    } else if let Some(word) =
        crate::workflows::wire_holds_the_next_step(&w.state, None, board.connected)
    {
        // The same mouth as the row (BACKLOG #46 (в)): offline, a pending
        // row with no engine note is held by the wire — the card says so
        // where the operator reads the why.
        lines.push(Line::from(format!("note    {word}")));
    }
    // The age line speaks only facts the row CARRIES (the 1407 derivation,
    // its third face): a row with no timestamp fact (`== 0` — older than the
    // field) printed a saturating `99d+` for a moment that never happened —
    // machinery, not honesty (the 153/154 class). A carried fact keeps the
    // old grammar; a missing half is silent; both missing — the line is.
    let now = board.updated_at;
    let created = crate::workflows::state_age_words(w.created_at, now);
    let transition = crate::workflows::state_age_words(w.state_changed_at, now);
    if created.is_some() || transition.is_some() {
        let mut words = String::from("age     ");
        let mut parts: Vec<String> = Vec::new();
        if let Some(a) = created {
            parts.push(format!("created {a} ago"));
        }
        if let Some(a) = transition {
            parts.push(format!("last transition {a} ago"));
        }
        words.push_str(&parts.join(" · "));
        lines.push(Line::from(words));
    }
    lines.into()
}

pub(crate) fn agent_detail_lines(a: &drover_core::AgentInfo, board: &Board) -> Vec<Line<'static>> {
    let mut lines = vec![
        Line::from(vec![
            Span::styled(a.name.clone(), Style::new().bold().fg(PAL.accent)),
            // The peer id rides as the SHORT handle (id8) — the 811 rule on
            // the card the live probe caught: a full 36-char uuid in the
            // title is machinery, the handle is what the journal and relay
            // words correlate with. The roster id is a wire-carried word a
            // non-drover peer passes no border of ours with, so the
            // DISPLAY handle cleans itself (1293, the clean_id8 law).
            Span::raw(format!("  ({})", drover_core::workflow::clean_id8(&a.id))),
        ]),
        Line::from(format!("mode    {:?}  v{}", a.mode, a.version)),
        Line::from(format!("host    {} · {} / {}", a.hostname, a.os, a.arch)),
        Line::from(format!(
            "caps    autonomous {} · exec {}",
            a.autonomous, a.accepts_commands
        )),
        Line::from(format!(
            "up      {}",
            drover_core::engine::fmt_age(board.updated_at.saturating_sub(a.connected_at)),
        )),
    ];
    // A send-only peer is never scanned (there is nothing to ask it): say so
    // once instead of showing "scanning…" forever. That empty card is what
    // made the hosts view look broken when the cursor sat on drover itself.
    if !a.accepts_commands {
        lines.push(Line::from(""));
        // The self-row's identity word (wave 1457; the tree row says the
        // same `· self`): the console's own record is one of the fleet's
        // rows — the card names it, so "which row is me" never needs the
        // id8 arithmetic.
        if board.me == a.id {
            lines.push(Line::from(Span::styled(
                "this row is this console — the one you drive",
                Style::new().fg(PAL.accent),
            )));
        }
        lines.push(Line::from(Span::styled(
            "send-only peer — it dispatches work but runs nothing,",
            Style::new().fg(PAL.peach),
        )));
        lines.push(Line::from(Span::styled(
            "so there are no CLIs or dialogs to show. Pick another host ↑↓.",
            Style::new().fg(PAL.subtext),
        )));
        // The relay's duplicate count (the twin-identity class, #85): the
        // room answers one id with N connections — twin consoles blind
        // each other, and only a healthy console can see it. The card
        // says the fact and the fix; the row's `identity ×N` is the word.
        if let Some(n) = a.connections.filter(|c| *c > 1) {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                format!("identity shared by {n} — {n} connections answer to this id;"),
                Style::new().fg(PAL.red),
            )));
            lines.push(Line::from(Span::styled(
                "twins blind each other — give each console its own --id/--name.",
                Style::new().fg(PAL.subtext),
            )));
        }
        return lines;
    }
    // CLIs — auto-detected at startup (the engine's scan), never by hand.
    lines.push(Line::from(Span::styled("CLIs", Style::new().bold())));
    match board.detected.get(&a.id) {
        Some(dets) if !dets.is_empty() => {
            for d in dets {
                lines.push(Line::from(format!(
                    "  {:<10} {}",
                    d.kind.as_str(),
                    if d.kind.editable() {
                        "model/key editable"
                    } else {
                        "detected"
                    }
                )));
            }
        }
        Some(_) => lines.push(Line::from(Span::styled(
            "  none found",
            Style::new().fg(PAL.subtext),
        ))),
        None => lines.push(Line::from(Span::styled(
            "  scanning… (auto at startup)",
            Style::new().fg(PAL.subtext),
        ))),
    }
    // Dialogs — the host's existing AI conversations, indexed by its own
    // agent at drover's startup. ⏎ opens the picker (resume), / searches.
    lines.push(Line::from(Span::styled("dialogs", Style::new().bold())));
    if let Some(err) = board.scan_err.get(&a.id) {
        lines.push(Line::from(Span::styled(
            format!("  scan failed: {err}"),
            Style::new().fg(PAL.red),
        )));
        lines.push(Line::from(Span::styled(
            "  d re-scans — a cold index on a big history can pass the 60s wire timeout",
            Style::new().fg(PAL.subtext),
        )));
    }
    match board.sessions.get(&a.id) {
        Some(hs) if !hs.list.is_empty() => {
            for s in hs.list.iter().take(8) {
                let live = hs.active.contains(&s.id);
                let mark = if live {
                    Span::styled(" ●", Style::new().fg(PAL.green))
                } else if !s.resumable {
                    Span::styled(" ◌", Style::new().fg(PAL.subtext))
                } else {
                    Span::raw("  ")
                };
                lines.push(Line::from(vec![
                    Span::styled(format!("  {:<9}", s.provider), Style::new().fg(PAL.subtext)),
                    Span::styled(
                        format!(
                            "{:>7} ",
                            drover_core::engine::fmt_age(
                                board.updated_at.saturating_sub(s.updated)
                            )
                        ),
                        Style::new().fg(PAL.subtext),
                    ),
                    mark,
                    Span::raw(format!(
                        " {}",
                        shorten(crate::dialogs::display_title(&s.title), 44)
                    )),
                ]));
            }
            if hs.list.len() > 8 {
                lines.push(Line::from(Span::styled(
                    format!("  … +{} more — ⏎ to pick one", hs.list.len() - 8),
                    Style::new().fg(PAL.subtext),
                )));
            }
        }
        Some(_) => lines.push(Line::from(Span::styled(
            "  none on this host",
            Style::new().fg(PAL.subtext),
        ))),
        None => lines.push(Line::from(Span::styled(
            "  indexing… (auto at startup)",
            Style::new().fg(PAL.subtext),
        ))),
    }
    lines
}

/// The detail overlay's verbs (the wave-47 contract): `y` approves the
/// gate, `t` opens the fired task's transcript, `J` opens the workflow's
/// journal (the 882 door from the reading place), `o` jumps to the dst
/// agent's screen (the 1030 bench door), `R` re-arms an ended
/// run, `x` hands over to the cancel confirm; Esc/Enter back out.
/// The contract READS whole (the transcript family): j/k/↑↓ move one row,
/// PgUp/PgDn a page, g/G the ends, ←/→ slice long lines — the same axes
/// the transcript and the envelope detail already answer.
pub(crate) fn detail_key(ui: &mut Ui, code: KeyCode) -> Result<()> {
    // The workflow detail answers its verbs (wave 47's live trap: `y`
    // with the detail open died silently — the operator reads the full
    // contract, then approves/cancels right there).
    if let Some(crate::ui::Detail::Workflow(id)) = ui.detail.clone() {
        // The scroll bounds come from the SAME lines the renderer draws —
        // the board may have flipped the contract under the reader (the
        // 860 live fact: the detail re-renders ended states live), so the
        // max is recomputed per key, never cached.
        let total = {
            let b = ui.board.blocking_read();
            b.workflows
                .iter()
                .find(|w| w.id == *id)
                .map(|w| wf_detail(w, &b).lines.len())
                .unwrap_or(0)
        };
        // The window is the renderer's own (the screen_h/tree_h pattern):
        // render_detail writes its inner height every frame, the keys read
        // it — a page is what you SEE, not a constant.
        let visible = usize::from(ui.detail_h.max(1));
        match code {
            KeyCode::Esc | KeyCode::Enter => {
                ui.detail = None;
                ui.detail_scroll = 0;
                ui.detail_hx = 0;
                return Ok(());
            }
            KeyCode::Down | KeyCode::Char('j') => {
                ui.detail_scroll =
                    crate::transcript::clamp_scroll(ui.detail_scroll + 1, total, visible);
                return Ok(());
            }
            KeyCode::Up | KeyCode::Char('k') => {
                ui.detail_scroll = ui.detail_scroll.saturating_sub(1);
                return Ok(());
            }
            KeyCode::PageDown => {
                ui.detail_scroll =
                    crate::transcript::clamp_scroll(ui.detail_scroll + visible, total, visible);
                return Ok(());
            }
            KeyCode::PageUp => {
                ui.detail_scroll = ui.detail_scroll.saturating_sub(visible);
                return Ok(());
            }
            KeyCode::Home | KeyCode::Char('g') => {
                ui.detail_scroll = 0;
                ui.detail_hx = 0;
                return Ok(());
            }
            KeyCode::End | KeyCode::Char('G') => {
                ui.detail_scroll = crate::transcript::clamp_scroll(usize::MAX, total, visible);
                ui.detail_hx = 0;
                return Ok(());
            }
            KeyCode::Left => {
                ui.detail_hx = ui.detail_hx.saturating_sub(1);
                return Ok(());
            }
            KeyCode::Right => {
                ui.detail_hx += 1;
                return Ok(());
            }
            KeyCode::Char('y') => {
                // The verdict rides the shared words (confirm::approve_words,
                // the board's `y` twin): success carries the NAME (the old
                // toast was a bare "approved" while the board spoke the
                // name), the store's refusal keeps the dead-end words, and
                // a store ERROR speaks its own — the old `_` arm turned
                // "the write failed" into "not parked at a gate", a lie
                // about a row that may well be parked.
                let name = {
                    let b = ui.board.blocking_read();
                    b.workflows
                        .iter()
                        .find(|w| w.id == *id)
                        .map(|w| w.name.clone())
                }
                .or_else(|| ui.store.get(&id).ok().flatten().map(|w| w.name))
                .unwrap_or_else(|| drover_core::engine::short_id(&id));
                let res = ui.store.approve(&id);
                let released = matches!(res, Ok(true));
                toast(ui, crate::confirm::approve_words(&res, &name), !released);
                if released {
                    let _ = ui.wake.try_send(());
                }
            }
            // `t`: the fired task's transcript, right from the detail.
            KeyCode::Char('t') => {
                let wf = ui
                    .board
                    .blocking_read()
                    .workflows
                    .iter()
                    .find(|w| w.id == *id)
                    .cloned();
                if let Some(wf) = wf {
                    open_task_transcript(ui, &wf, None);
                }
                return Ok(());
            }
            // `J`: the workflow's journal, right from the contract (wave
            // 882 — the board row's reverse door, from the reading place
            // too): the F3 journal narrowed to THIS workflow's life.
            KeyCode::Char('J') => {
                let (wf, journal) = {
                    let b = ui.board.blocking_read();
                    (
                        b.workflows.iter().find(|w| w.id == *id).cloned(),
                        b.journal.clone(),
                    )
                };
                if let Some(wf) = wf {
                    crate::journal::open_workflow_journal(ui, journal, &wf);
                }
                return Ok(());
            }
            // `o`: the row's bench door, from the reading place (the 882
            // rule — the full-screen contract answers the row's verbs):
            // the dst agent's screen. A jump closes the contract — the
            // screen IS the landing; a refusal speaks and the contract
            // STAYS (the 800 rule — a reading surface never closes
            // itself), esc remains the close.
            KeyCode::Char('o') => {
                let found = ui
                    .board
                    .blocking_read()
                    .workflows
                    .iter()
                    .find(|w| w.id == *id)
                    .cloned();
                if let Some(wf) = found {
                    let dst = wf.dst_agent.clone();
                    let board = ui.board.blocking_read().clone();
                    match crate::workflows::aim_screen_at(ui, &board, &dst) {
                        Ok(()) => {
                            ui.detail = None;
                            ui.detail_scroll = 0;
                            ui.detail_hx = 0;
                        }
                        Err(words) => toast(ui, words, true),
                    }
                }
                return Ok(());
            }
            // `R`: re-arm (ended only) — the form replaces the detail.
            KeyCode::Char('R') => {
                let wf = ui
                    .board
                    .blocking_read()
                    .workflows
                    .iter()
                    .find(|w| w.id == *id)
                    .cloned();
                if let Some(wf) = wf {
                    open_rearm_form(ui, &wf);
                }
                return Ok(());
            }
            KeyCode::Char('x') => {
                // One board read decides BOTH the words and the confirm:
                // the name rides the question, the state rides the
                // press-time guard (wave 919, the board's x twin — an
                // ended row's verdict is known; no doomed confirm). The
                // detail STAYS either way: the toast speaks over it, the
                // confirm rides ON TOP of the reading surface (the 800
                // rule — a reading surface never closes itself).
                let found = ui
                    .board
                    .blocking_read()
                    .workflows
                    .iter()
                    .find(|w| w.id == *id)
                    .cloned();
                let Some(wf) = found else {
                    // The board no longer carries the row (pruned between
                    // open and press): the old path stands — the confirm's
                    // yes consults the STORE, which holds the truth.
                    let name = id.clone();
                    ui.modal = Some(Modal::Confirm {
                        question: format!("cancel workflow '{name}'?"),
                        then_do: Box::new(Action::CancelWorkflow { id, name }),
                        restore: None,
                    });
                    return Ok(());
                };
                if !wf.is_active() {
                    toast(ui, crate::confirm::verdict_words(&wf.name, &wf.state), true);
                    return Ok(());
                }
                ui.modal = Some(Modal::Confirm {
                    question: format!("cancel workflow '{}'?", wf.name),
                    then_do: Box::new(Action::CancelWorkflow {
                        id: wf.id.clone(),
                        name: wf.name.clone(),
                    }),
                    restore: None,
                });
                return Ok(());
            }
            _ => {}
        }
    }
    if matches!(code, KeyCode::Esc | KeyCode::Enter) {
        ui.detail = None;
    }
    Ok(())
}

#[cfg(test)]
mod detail_tests {
    use super::*;

    /// The named cut's truth table (the 944 law, ONE word across the
    /// family): a row that fits names no cut; a row wider than the cut
    /// width names `x{N}+` with the ACTUAL slice width — the Info
    /// popup's anti-wrap margin (−3) rides the caller's number, the
    /// word never reshapes per surface.
    #[test]
    fn the_cut_word_names_the_actual_slice_width_only_when_a_row_exceeds_it() {
        assert_eq!(cut_word(65, 58).as_deref(), Some("x58+"));
        assert_eq!(cut_word(59, 58).as_deref(), Some("x58+"));
        assert_eq!(cut_word(58, 58), None, "exactly the cut width fits");
        assert_eq!(cut_word(0, 0), None, "an empty surface names no cut");
    }

    /// Minimal contract for the roster-words pins (the confirm.rs shape).
    fn confirm_wf() -> Workflow {
        Workflow {
            id: "detail-wf".into(),
            name: "detail proof".into(),
            sources: Vec::new(),
            join: drover_core::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: true,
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

    /// Wave 862: the horizontal slice of a STYLED line keeps the styles
    /// (the gate's red is information — flattening the contract to plain
    /// strings would mute the loud state), is char-safe (multibyte never
    /// panics), and never cuts a line shorter than the view (the hscroll
    /// rule).
    #[test]
    fn hslice_keeps_styles_multibyte_and_short_lines_whole() {
        let line = Line::from(vec![
            Span::styled("gate    ", Style::new()),
            Span::styled("human approval required", Style::new().fg(PAL.red)),
        ]);
        // At x=0 the whole line rides, both spans, styles intact.
        let full = hslice_line(&line, 0, 100);
        assert_eq!(full.spans.len(), 2, "both spans survive at x=0");
        assert_eq!(
            full.spans[1].style,
            Style::new().fg(PAL.red),
            "the red rides"
        );
        // A slice mid-line keeps ITS span's style (x=10 falls mid-"human").
        let mid = hslice_line(&line, 10, 6);
        let joined: String = mid.spans.iter().map(|s| s.content.to_string()).collect();
        assert_eq!(joined, "man ap");
        // Multibyte: the window is char-based, no torn glyph, no panic.
        let cyr = Line::from("проверка-длины-строки");
        let s: String = hslice_line(&cyr, 3, 5)
            .spans
            .iter()
            .map(|c| c.content.to_string())
            .collect();
        assert_eq!(s, "верка");
    }

    /// Wave 1043 (the 1042 family reaches the reading surface): the
    /// contract's detail re-judges the roster at PAINT time — a PROVEN
    /// send-only verifier on an ACTIVE row grows the peach word right
    /// under the verify line (the form's under-the-field law), with the
    /// 1007 advice. A capable roster stays silent (byte-stable detail).
    /// This is the y decision: the human reads the contract and approves
    /// — the words must be THERE, not only on the arm form (the roster
    /// may change between the arm and the approve — the 1041 caveat).
    #[test]
    fn the_contract_reads_the_rosters_verify_word_at_the_approval() {
        let mut silent = crate::ui::direct_mode_tests::agent("gatekeeper");
        silent.accepts_commands = false;
        let capable = crate::ui::direct_mode_tests::agent("local");
        let mut w = confirm_wf();
        w.state = "needs_human".into();
        w.dst_agent = "local".into();
        w.verify = Some(drover_core::VerifyStep {
            agent: "gatekeeper".into(),
            command: "echo ok".into(),
        });
        let board = Board {
            agents: vec![silent, capable],
            ..Default::default()
        };
        let text = wf_detail(&w, &board);
        let painted: Vec<String> = text
            .lines
            .iter()
            .map(|l| l.spans.iter().map(|s| s.content.clone()).collect())
            .collect();
        let vi = painted
            .iter()
            .position(|r| r.contains("verify  gatekeeper $ echo ok"))
            .expect("the verify line");
        assert!(
            painted[vi + 1].contains("⚠")
                && painted[vi + 1].contains("gatekeeper is send-only")
                && painted[vi + 1].contains("the verify will refuse there")
                && painted[vi + 1].contains("pick a command-capable verifier"),
            "the word rides under the verify line: {}",
            painted[vi + 1]
        );
        let word_line = &text.lines[vi + 1];
        assert_eq!(
            word_line.spans.len(),
            1,
            "one span — the row is the sentence"
        );
        assert_eq!(
            word_line.spans[0].style.fg,
            Some(PAL.peach),
            "the toast's own peach — same words, same carrier"
        );
        assert_eq!(
            painted.iter().filter(|r| r.contains("send-only")).count(),
            1,
            "one word, not a lecture"
        );

        // The same contract with a capable roster: silent, byte-stable.
        let capable_board = Board {
            agents: vec![crate::ui::direct_mode_tests::agent("gatekeeper")],
            ..Default::default()
        };
        let text = wf_detail(&w, &capable_board);
        assert!(
            text.lines
                .iter()
                .all(|l| !l.to_string().contains("send-only")),
            "capable roster speaks nothing"
        );
    }

    /// The fire word rides under the JOIN line (the one that names the
    /// dst) and MUTES the verify word: a send-only dst's refusal makes
    /// every later step moot — one warning on the earliest impossibility
    /// (the half's own rule, the composer's grammar).
    #[test]
    fn the_fire_word_rides_under_the_join_line_and_mutes_the_verify_word() {
        let mut silent = crate::ui::direct_mode_tests::agent("drover");
        silent.accepts_commands = false;
        let mut w = confirm_wf();
        w.state = "needs_human".into();
        w.dst_agent = "drover".into();
        w.verify = Some(drover_core::VerifyStep {
            agent: "drover".into(),
            command: "echo ok".into(),
        });
        let board = Board {
            agents: vec![silent],
            ..Default::default()
        };
        let text = wf_detail(&w, &board);
        let painted: Vec<String> = text
            .lines
            .iter()
            .map(|l| l.spans.iter().map(|s| s.content.clone()).collect())
            .collect();
        let ji = painted
            .iter()
            .position(|r| r.contains("join    all over") && r.contains("→ dst"))
            .expect("the join line");
        assert!(
            painted[ji + 1].contains("⚠") && painted[ji + 1].contains("the fire will refuse there"),
            "the fire word under the join line: {}",
            painted[ji + 1]
        );
        assert!(
            painted
                .iter()
                .all(|r| !r.contains("the verify will refuse")),
            "the moot step says nothing"
        );
        assert_eq!(
            painted.iter().filter(|r| r.contains("send-only")).count(),
            1,
            "the fire word speaks alone"
        );
    }

    /// An ended row never says "will refuse": the verdict already landed,
    /// the wire judged — a warning on a corpse is the 735 lie (a done
    /// contract that said "wake fires now" once taught that).
    #[test]
    fn an_ended_row_never_says_will_refuse() {
        let mut silent = crate::ui::direct_mode_tests::agent("gatekeeper");
        silent.accepts_commands = false;
        let mut w = confirm_wf();
        w.state = "ended:failed".into();
        w.dst_agent = "gatekeeper".into();
        w.verify = Some(drover_core::VerifyStep {
            agent: "gatekeeper".into(),
            command: "echo ok".into(),
        });
        let board = Board {
            agents: vec![silent],
            ..Default::default()
        };
        let text = wf_detail(&w, &board);
        assert!(
            text.lines
                .iter()
                .all(|l| !l.to_string().contains("send-only")),
            "the corpse keeps its verdict, not a prophecy"
        );
    }

    /// The 1359 law's reader half (the detail, ended edition): the silence
    /// above is the MACHINE's word, not a prefix grammar of our own — the
    /// parse trims, so a machine-legal spelling (`" ended:failed"`) keeps
    /// the corpse's silence. The store's write guard accepts the spelling
    /// (state_rank parses it), so manual surgery lands it legally and the
    /// detail must not wake a prophecy on a row `drover list` calls ended.
    #[test]
    fn an_ended_row_keeps_its_silence_in_any_machine_spelling() {
        let mut silent = crate::ui::direct_mode_tests::agent("gatekeeper");
        silent.accepts_commands = false;
        let mut w = confirm_wf();
        w.state = " ended:failed".into();
        w.dst_agent = "gatekeeper".into();
        let board = Board {
            agents: vec![silent],
            ..Default::default()
        };
        let text = wf_detail(&w, &board);
        assert!(
            text.lines
                .iter()
                .all(|l| !l.to_string().contains("send-only")),
            "the machine's ended is ended: {:#?}",
            text.lines
        );
    }

    /// The 1359 law's reader half (the detail, fired edition): the host's
    /// live task word rides on any machine-legal spelling of `fired` —
    /// the exact-byte compare dropped the word off a machine-fired row,
    /// and a serialized companion read as silently stuck (the 735 honesty
    /// this row exists for).
    #[test]
    fn the_fired_status_row_reads_the_machine() {
        let host = crate::ui::direct_mode_tests::agent("drover");
        let mut w = confirm_wf();
        w.state = "fired ".into();
        w.require_gate = false;
        w.fired_task_status = Some("running".into());
        let board = Board {
            agents: vec![host],
            ..Default::default()
        };
        let text = wf_detail(&w, &board);
        assert!(
            text.lines
                .iter()
                .any(|l| l.to_string().contains("task    running on local")),
            "the machine's fired shows the host word: {:#?}",
            text.lines
        );
    }

    /// The 1359 law's reader half (the detail, gate edition): a PARKED row
    /// in any machine-legal spelling still wears the red — the prefix
    /// grammar read `" needs_human:gate"` as released, the exact lie the
    /// 735 find stopped for the exact spelling.
    #[test]
    fn the_gate_word_reads_the_machine_too() {
        let host = crate::ui::direct_mode_tests::agent("drover");
        let mut w = confirm_wf();
        w.state = " needs_human:gate".into();
        let board = Board {
            agents: vec![host],
            ..Default::default()
        };
        let text = wf_detail(&w, &board);
        assert!(
            text.lines
                .iter()
                .any(|l| l.to_string().contains("gate    human approval required")),
            "the machine's parked is parked: {:#?}",
            text.lines
        );
    }

    /// Wave 1044 (the 735/1026 family): a GATED row holds past its
    /// deadline — the clock never fires it, the approval does (§5: the
    /// deadline escapes the join, never the human). The detail's old
    /// countdown ("wake fires in 2m" → "wake fires now") promised a
    /// firing the gate will not allow — the same lie the arm receipt
    /// stopped telling in 1026 ("the gate holds, never fires"). The
    /// gated pre-approval rows speak the held-words; the UNGATED timer
    /// keeps its honest countdown (there the wake IS the contract).
    #[test]
    fn the_gated_rows_wake_line_says_the_gate_holds_it() {
        let mut w = confirm_wf();
        // The REAL parked state carries the park reason after the colon
        // (the exact-equality check missed it and the lie survived the
        // first live frame — the pin rides the real shape).
        w.state = "needs_human:no sources — the join is vacuously met: approve to dispatch".into();
        w.require_gate = true;
        w.wake_at = Some(drover_core::now_ms() - 1_000); // deadline PASSED
        let board = Board::default();
        let text = wf_detail(&w, &board);
        let wake = text
            .lines
            .iter()
            .map(|l| l.to_string())
            .find(|l| l.starts_with("wake"))
            .expect("the wake line");
        assert!(
            wake.contains("the gate holds it: the approval fires, never the deadline"),
            "the held-words: {wake}"
        );
        assert!(
            wake.contains("now —"), // fmt_age_until on a past deadline
            "the deadline is here and the gate STILL holds it: {wake}"
        );
        assert!(
            !wake.starts_with("wake    fires"),
            "the clock's firing promise is gone: {wake}"
        );

        // The armed gated row (the transient before the park): same truth.
        w.state = "armed".into();
        let text = wf_detail(&w, &board);
        assert!(
            text.lines
                .iter()
                .any(|l| l.to_string().contains("the gate holds it")),
            "the gate holds the armed row too"
        );

        // The UNGATED timer keeps its honest countdown: there the wake
        // IS the contract (arm now, dispatch AT the deadline).
        let mut w = confirm_wf();
        w.state = "armed".into();
        w.require_gate = false;
        w.wake_at = Some(drover_core::now_ms() + 120_000);
        let text = wf_detail(&w, &board);
        let wake = text
            .lines
            .iter()
            .map(|l| l.to_string())
            .find(|l| l.starts_with("wake"))
            .expect("the wake line");
        assert!(
            wake.starts_with("wake    fires in"),
            "the countdown: {wake}"
        );
    }

    /// Wave 1045 (the 735 grammar, total): `approved`/`fired`/`verifying`
    /// rows NEVER read the deadline — no engine step consults wake_at past
    /// the gate, so the countdown there promised a firing that already
    /// happened (fired) or that the next tick decides by other means
    /// (approved/verifying). Silence is the honest absence, the same
    /// treatment 735 gave ended rows. The live contracts keep their words:
    /// the parked/armed gated rows speak the held-words (1044), the
    /// ungated timer keeps its countdown.
    #[test]
    fn the_spent_deadlines_say_nothing() {
        for state in ["approved", "fired", "verifying"] {
            let mut w = confirm_wf();
            w.state = state.into();
            w.wake_at = Some(drover_core::now_ms() + 120_000);
            let text = wf_detail(&w, &Board::default());
            assert!(
                text.lines
                    .iter()
                    .all(|l| !l.to_string().starts_with("wake")),
                "{state} carries no wake line: {:?}",
                text.lines.iter().map(|l| l.to_string()).collect::<Vec<_>>()
            );
        }
        // The parked row keeps the 1044 held-words (the decision surface).
        let mut parked = confirm_wf();
        parked.state = "needs_human:no sources — the join is vacuously met".into();
        parked.wake_at = Some(drover_core::now_ms() + 120_000);
        let text = wf_detail(&parked, &Board::default());
        assert!(
            text.lines
                .iter()
                .any(|l| l.to_string().contains("the gate holds it")),
            "the parked row's deadline context stays"
        );
        // The ungated timer keeps its countdown (the timer IS the contract).
        let mut timer = confirm_wf();
        timer.state = "armed".into();
        timer.require_gate = false;
        timer.wake_at = Some(drover_core::now_ms() + 120_000);
        let text = wf_detail(&timer, &Board::default());
        assert!(
            text.lines
                .iter()
                .any(|l| l.to_string().starts_with("wake    fires in")),
            "the live countdown stays: {:?}",
            text.lines.iter().map(|l| l.to_string()).collect::<Vec<_>>()
        );
    }

    /// The title words (the 773 rule): the scroll position only where it
    /// acts — a fitting contract keeps the quiet verb line; an overflowing
    /// one names the place FIRST (narrow terminals clip the verbs and keep
    /// the place, the 741 priority), and the horizontal marker borrows the
    /// transcript's own words (`x12+`).
    #[test]
    fn the_title_names_the_place_only_when_it_overflows() {
        let quiet = detail_title(false, false, 0, 10, 0);
        assert_eq!(
            quiet,
            " workflow · y approve · x cancel · t transcript · J journal · R re-arm · esc back "
        );
        assert!(
            quiet.contains("J journal"),
            "the door's verb rides the contract's title: {quiet}"
        );
        let tall = detail_title(true, false, 4, 42, 0);
        assert!(tall.contains("↑↓ scroll 5/42"), "the place: {tall}");
        assert!(tall.contains("y approve"), "the verbs stay: {tall}");
        let wide = detail_title(true, true, 0, 10, 12);
        assert!(
            wide.contains("x12+"),
            "the hscroll marker speaks the transcript's words: {wide}"
        );
        let h_only = detail_title(false, true, 0, 10, 0);
        assert!(
            h_only.contains("x0+"),
            "the cut is named even at the head (← reaches it): {h_only}"
        );
        assert!(
            !h_only.contains("↑↓ scroll"),
            "a vertical place on a fitting page is a lie about needing to scroll: {h_only}"
        );
        let h_moved = detail_title(false, true, 0, 10, 7);
        assert!(
            h_moved.contains("x7+"),
            "the window rides the marker: {h_moved}"
        );
    }

    fn wf() -> Workflow {
        Workflow {
            id: "d-1".into(),
            name: "detail proof".into(),
            sources: vec![drover_core::SourceRef {
                agent: "web-1".into(),
                task: "t1".into(),
            }],
            join: drover_core::Join::All,
            dst_agent: "local".into(),
            prompt: "bump and commit".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: "fired".into(),
            iterations: 0,
            fired_task: Some("t-9".into()),
            note: None,
            created_at: 0,
            state_changed_at: 0,
            wake_at: None,
            fired_task_status: None,
        }
    }

    #[test]
    fn wf_detail_carries_the_contract() {
        let board = drover_core::board::shared();
        let w = wf();
        let text = wf_detail(&w, &board.blocking_read());
        let s = text.to_string();
        assert!(s.contains("detail proof"), "the name: {s}");
        assert!(s.contains("d-1"), "the id: {s}");
        assert!(s.contains("bump and commit"), "the prompt: {s}");
        assert!(s.contains("local"), "the dst: {s}");
    }

    /// The cards speak the SHORT handle (id8) — a full 36-char uuid in a
    /// card title is machinery for eyes (the 811 rule, finished by the
    /// live probe of 814: the host card painted
    /// `kkk  (057b6cd4-0ca6-4dd2-81f8-04ad348b64f7)`). The handle keeps
    /// correlation with the journal rows and the relay words; the full id
    /// stays machine-facing (`drover list`).
    #[test]
    fn detail_cards_speak_the_short_handle_not_the_full_uuid() {
        let board = drover_core::board::shared();
        let mut w = wf();
        w.id = "1a2b3c4d-5e6f-7890-abcd-ef0123456789".into();
        let s = wf_detail(&w, &board.blocking_read()).to_string();
        assert!(s.contains("—  1a2b3c4d"), "the id8 handle: {s}");
        assert!(
            !s.contains("1a2b3c4d-5e6f"),
            "the full uuid leaked into the card: {s}"
        );
        let a = drover_core::AgentInfo {
            id: "057b6cd4-0ca6-4dd2-81f8-04ad348b64f7".into(),
            name: "kkk".into(),
            mode: drover_core::remote_agents_shared::AgentMode::Bypass,
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "h".into(),
            tags: Vec::new(),
            platform: Default::default(),
            version: "0.1.52".into(),
            autonomous: true,
            accepts_commands: true,
            connected_at: 0,
            connections: None,
            session_id: None,
            update_available: None,
        };
        let s = agent_detail_lines(&a, &board.blocking_read())
            .iter()
            .map(|l| l.to_string())
            .collect::<String>();
        assert!(s.contains("(057b6cd4)"), "the id8 handle: {s}");
        assert!(
            !s.contains("057b6cd4-0ca6"),
            "the full uuid leaked into the card: {s}"
        );
        // Wave 1293, the clean_id8 law: the card's handle is a DISPLAY
        // word — a non-drover peer's id passes no border of ours, so the
        // mouth cleans it itself (ANSI goes whole, clean before the cut).
        let mut hostile = a.clone();
        hostile.id = "\u{1b}[31mred-host-99".into();
        let s = agent_detail_lines(&hostile, &board.blocking_read())
            .iter()
            .map(|l| l.to_string())
            .collect::<String>();
        assert!(s.contains("(red-host)"), "the clean handle: {s}");
        assert!(
            !s.contains('\u{1b}'),
            "no escape rides the card's handle: {s:?}"
        );
    }

    #[test]
    fn a_multiline_note_becomes_aligned_rows_not_fused_words() {
        // The wave-716 live find: the detail pane printed the raw multi-line
        // note in ONE Line — the \n was swallowed and the words fused
        // (`…big-pickleError: …`). Each note line is its own row, continu-
        // ations aligned under the label.
        let board = drover_core::board::shared();
        let mut w = wf();
        w.note = Some("follow-up failed: \nError: Free usage limit reached.".into());
        let s = wf_detail(&w, &board.blocking_read()).to_string();
        assert!(
            s.contains("note    follow-up failed: \n"),
            "the marker row ends where the note's line ends: {s}"
        );
        assert!(
            s.contains("\n        Error: Free usage limit reached."),
            "the cause rides its own aligned row: {s}"
        );
        assert!(
            !s.contains("big-pickleError"),
            "no fused words (the 716 mangling): {s}"
        );
    }

    #[test]
    fn an_empty_note_keeps_the_bare_label() {
        let board = drover_core::board::shared();
        let mut w = wf();
        w.note = Some(String::new());
        let s = wf_detail(&w, &board.blocking_read()).to_string();
        assert!(
            s.contains("note    "),
            "the label survives an empty note: {s}"
        );
    }

    #[test]
    fn a_multiline_prompt_becomes_aligned_rows_not_fused_words() {
        // Note's sibling (the 716 class): the CLI takes --prompt 'line1
        // line2' — a raw \n inside one Line swallowed the break and fused
        // the words. Each prompt line is its own row, aligned under the
        // label — the same honest shape the note got.
        let board = drover_core::board::shared();
        let mut w = wf();
        w.prompt = "first line\nsecond line".into();
        let s = wf_detail(&w, &board.blocking_read()).to_string();
        assert!(
            s.contains("prompt  first line\n"),
            "the label row ends with the prompt's first line: {s}"
        );
        assert!(
            s.contains("\n        second line"),
            "the second line rides its own aligned row: {s}"
        );
        assert!(!s.contains("first linesecond"), "no fusion: {s}");
    }
}
