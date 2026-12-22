//! The frame painter (0.12 slice 4): the console's chrome and the three
//! views' orchestration — footer tiers (648), the tiered header (741), the
//! view dispatch, and the pickers' popup geometry. The screen/board/hosts
//! views live in their own crate modules; this file arranges the stage.

use super::render_modal::render_modal;
use super::*;

// === workflows board rows =================================================

/// (workflow, group label) in board order: NEEDS YOU first, then running/
/// verifying, then waiting, then ended (compozy's board as a flat grouped
/// list; the labels are the help's own words — the 1046 pin cross-checks).
pub(crate) fn board_rows(board: &Board) -> Vec<(Workflow, &'static str)> {
    let label = |s: &str| match WfState::parse(s) {
        Some(WfState::NeedsHuman { .. }) => "NEEDS YOU",
        Some(WfState::Fired) => "running",
        Some(WfState::Verifying) => "verifying",
        Some(WfState::Armed | WfState::Approved) => "waiting",
        Some(WfState::Ended { .. }) => "ended",
        None => "?",
    };
    let mut out: Vec<(Workflow, &'static str)> = board
        .workflows
        .iter()
        .map(|w| (w.clone(), label(&w.state)))
        .collect();
    let rank = |l: &str| match l {
        "NEEDS YOU" => 0,
        "verifying" | "running" => 1,
        "waiting" => 2,
        _ => 3,
    };
    out.sort_by_key(|(_, l)| rank(l));
    out
}

// === rendering ===========================================================

/// The bottom footer's (keys, exit), sized to the width it paints on —
/// the wave-647 tier lesson (the copy footer) reaching the bottom footers.
/// Wave 648 (live find at the stand's real ~92×42): the FULL lists clipped
/// their tails and the exit contracts (`ctrl+q quit` on the screen,
/// `esc screen` on the board and fleet) were invisible. Every tier ends
/// with its view's way out; tiers drop verbs (the middle filler glosses
/// go first), never the exit. The full keys live in HELP (F1).
///
/// `detail` = the full-screen contract holds the keyboard (wave 946, live
/// find at 60×16): the footer paints under the detail at EVERY width, and
/// while the contract swallows esc the view's `esc screen` was the only
/// exit word on screen — a lie (esc returns to the board), and the
/// contract's own `esc back` rode the title tail, which the 741 priority
/// lets clip. The 941 lesson (a surface's exit words must survive its own
/// fold) spoken where the detail has none: the footer becomes the
/// contract's footer for the moment — its real verbs, exit `esc back`.
pub(super) fn footer_keys(
    view: View,
    direct: bool,
    budget: usize,
    detail: bool,
    typing: bool,
) -> (&'static str, &'static str) {
    const SEP: usize = 3; // the "   " between keys and exit
                          // The board's filter OWNS the keyboard while it is being typed (the
                          // 794 freeze): every board verb the idle footer promises — j/k (they
                          // TYPE), n/y/x/a/R/s/⏎/t/J — is frozen until ⏎ (keep) or Esc (clear).
                          // The footer becomes the FILTER's footer for the moment (the 946
                          // precedent: a surface's words speak its momentary owner), with its
                          // own exit — Esc here clears, it does not leave the view.
    if typing && view == View::Workflows {
        const TYPED: &str = "letters type · ↑↓ move · PgUp/PgDn page · ⏎ keep";
        const TYPED_MIN: &str = "letters type · ⏎ keep";
        let exit = "esc clear";
        let fits = |s: &str| s.chars().count() + SEP + exit.chars().count() <= budget;
        if fits(TYPED) {
            (TYPED, exit)
        } else {
            (TYPED_MIN, exit)
        }
    } else {
        let (full, compact, min, exit): (&str, &str, &str, &str) = match (view, direct) {
            // Wave 1343 (the 946 law over the direct tier): the DIRECT
            // footer sold compose verbs (type + ⏎ send · PgUp/PgDn scroll ·
            // ctrl+p start · ctrl+k kill) — keys that went to the AGENT the
            // whole time (direct_key forwards everything but ctrl+t; 1333's
            // live round-trip proved the bytes, the words kept promising).
            // A hint naming a key whose action is not there lies twice
            // (648). The tier speaks direct mode's own mouth — the same
            // words the input row's direct_hint rides (screen.rs).
            (View::Screen, true) => (
                "DIRECT · keys+mouse go to the agent · ctrl+t compose",
                "DIRECT · ctrl+t compose",
                "DIRECT · ctrl+t compose",
                "ctrl+q quit",
            ),
            (View::Screen, false) => (
                "↑↓ agent · ←→ pane · ctrl+t direct   type + ⏎ → send into the pane   PgUp/PgDn scroll · ctrl+p start · ctrl+k kill",
                "↑↓ agent · ←→ pane · ctrl+t direct · ⏎ send · PgUp/PgDn · ctrl+p · ctrl+k",
                "⏎ send · ctrl+t direct",
                "ctrl+q quit",
            ),
            (View::Workflows, _) if detail => (
                "j/k · PgUp/PgDn · g/G ends · ←/→ slice   y approve · x cancel · t transcript · J journal · R re-arm",
                "j/k · PgUp/PgDn · y approve · x cancel · t transcript · J journal",
                "y approve · x cancel",
                "esc back",
            ),
            (View::Workflows, _) => (
                "j/k · PgUp/PgDn · n needs-you · y approve · x cancel · / filter   a arm · R re-arm · s msg · ⏎ details · t transcript · J journal",
                "j/k · PgUp/PgDn · n needs-you · y approve · x cancel · a arm · s msg · ⏎ details",
                "y approve · a arm",
                "esc screen",
            ),
            (View::Hosts, _) => (
                "j/k move · PgUp/PgDn page · ←/→ fold · d re-scan · D diag   ⏎ open · / search · S fleet · m model · K key · g/G card",
                "j/k · ←/→ fold · ⏎ open · m model · K key · d re-scan · D diag",
                "j/k · ⏎ open",
                "esc screen",
            ),
        };
        let fits = |s: &str| s.chars().count() + SEP + exit.chars().count() <= budget;
        if fits(full) {
            (full, exit)
        } else if fits(compact) {
            (compact, exit)
        } else {
            (min, exit)
        }
    }
}

/// The header's words, tiered by width. Priority — what survives when the
/// terminal narrows (BACKLOG #23: the flat header clipped from the RIGHT,
/// so at 60 columns the static session identity survived while `[view]`
/// and the `!! N needs you` alarm — the loudest words in the product —
/// died first):
///   1. identity (brand · room/session · link · counts) yields FIRST, in
///      whole segments — title, then counts, then the link;
///   2. `[view]` — the operator's place;
///   3. `!! N needs you` — outlives the view marker itself at sliver
///      widths (the alarm outranks the place name);
///   4. hints — the elastic tail (the wave-648 tiers), never a fragment.
///
/// The alarm keeps the FIXED phrase (`!! {n} needs you`) — the same words
/// the toasts, the OSC9 notification and the screen-view box use (a
/// pluralization once broke every "needs you" match).
pub(crate) fn header_spans(board: &Board, view: View, width: usize) -> Vec<Span<'static>> {
    let needs = board
        .workflows
        .iter()
        .filter(|w| w.is_needs_human())
        .count();
    let running = board
        .workflows
        .iter()
        .filter(|w| w.is_active() && !w.is_needs_human())
        .count();

    // The critical tail: the place and the alarm.
    let alarm = |needs: usize| -> Span<'static> {
        Span::styled(
            format!(" !! {needs} needs you "),
            Style::new().bg(PAL.red).fg(PAL.on_accent).bold(),
        )
    };
    let mut tail: Vec<Span<'static>> = vec![
        Span::raw("   "),
        Span::styled(
            format!("[{}] ", view.title()),
            Style::new().fg(PAL.accent).bold(),
        ),
    ];
    if needs > 0 {
        tail.push(alarm(needs));
        tail.push(Span::raw(" "));
    }
    // The foreign alarm speaks AFTER ours and QUIETER — red words, no
    // filled ground (wave 1287): the workflows park over there, the y
    // lives on that console, the count and the peer are the whole story.
    // Two peers max — more peers make the header a report, not a shout.
    for f in board.foreign_needs.iter().take(2) {
        let who: String = f.peer.chars().take(20).collect();
        let words = match f.parked.first() {
            Some((id8, _)) => format!(" !! {} on {who} ({id8}…) ", f.count),
            None => format!(" !! {} on {who} ", f.count),
        };
        tail.push(Span::styled(words, Style::new().fg(PAL.red)));
        tail.push(Span::raw(" "));
    }
    let tail_w: usize = tail.iter().map(Span::width).sum();

    // The identity cluster yields whole segments, tail first.
    let brand = || Span::styled("drover", Style::new().bold().fg(PAL.accent));
    let link = || {
        if board.connected {
            Span::styled("●", Style::new().fg(PAL.green))
        } else {
            Span::styled("○ offline", Style::new().fg(PAL.red))
        }
    };
    let counts = || {
        Span::styled(
            format!("  {} hosts · {} active", board.agents.len(), running),
            Style::new().fg(PAL.subtext),
        )
    };
    let tier_width = |tier: &[Span]| tier.iter().map(Span::width).sum::<usize>();
    let tiers: [Vec<Span<'static>>; 4] = [
        vec![
            brand(),
            Span::raw("  "),
            Span::styled(board.title(), Style::new().fg(PAL.subtext)),
            Span::raw("  "),
            link(),
            counts(),
        ],
        vec![brand(), Span::raw("  "), link(), counts()],
        vec![brand(), Span::raw("  "), link()],
        vec![brand()],
    ];
    for tier in &tiers {
        let w = tier_width(tier);
        if w + tail_w <= width {
            let mut spans = tier.clone();
            spans.extend(tail);
            // The hints are the ELASTIC tail: tier by what still fits, and
            // never paint a fragment (a half-cut hint lies twice — the key
            // is named, the action is not there; wave 648).
            let used = w + tail_w;
            let hint = header_hints(view, used, width);
            if !hint.is_empty() {
                spans.push(Span::styled(hint, Style::new().fg(PAL.subtext)));
            }
            return spans;
        }
    }
    // Sliver widths: the alarm outranks the view marker's name (with no
    // alarm, the place name is the loudest state there is).
    let mut spans = vec![brand(), Span::raw("  ")];
    if needs > 0 {
        spans.push(alarm(needs));
    } else {
        spans.push(Span::styled(
            format!("[{}] ", view.title()),
            Style::new().fg(PAL.accent).bold(),
        ));
    }
    spans
}

/// The header's hint tail, tiered to what still fits after the state
/// (wave 648: at ~92 cols the fixed 32–49-col hint clipped mid-word —
/// `…F1 help ·` — a fragment that names a key whose action is not there).
/// Tiers drop hints, never paint a fragment; an empty string paints
/// nothing.
pub(super) fn header_hints(view: View, used: usize, budget: usize) -> &'static str {
    let tiers: &[&str] = if view == View::Screen {
        &[
            "tab views · F1 help · F3 journal",
            "F1 help · F3 journal",
            "F1 help",
        ]
    } else {
        &[
            "ctrl+k palette · tab views · F1 help · F3 journal",
            "tab views · F1 help · F3 journal",
            "F1 help · F3 journal",
            "F1 help",
        ]
    };
    tiers
        .iter()
        .find(|s| used + 1 + s.chars().count() <= budget)
        .copied()
        .unwrap_or("")
}

pub(super) fn render(f: &mut ratatui::Frame, board: &Board, ui: &mut Ui) {
    let [header, body, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(4),
        Constraint::Length(1),
    ])
    .areas(f.area());

    // Header: brand · room · link · counts · view · NEEDS YOU (the one loud
    // thing on screen, compozy's rule) — tiered by width so the loud words
    // survive first (BACKLOG #23: at 60 columns the static session identity
    // survived while the view marker and the alarm clipped).
    {
        let spans = header_spans(board, ui.view, header.width as usize);
        f.render_widget(Line::from(spans), header);
    }

    match ui.view {
        View::Screen => crate::screen::render_screen(f, board, ui, body),
        View::Workflows => crate::workflows::render_workflows(f, board, ui, body),
        View::Hosts => crate::hosts::render_hosts(f, board, ui, body),
    }

    // Footer: keys of the moment.
    {
        // The key list sizes to the width it paints on (wave 648, the
        // wave-647 tier lesson reaching the bottom footers): at the stand's
        // real ~92×42 the FULL lists clipped their tails — the exit
        // contracts (`ctrl+q quit`, `esc screen`) were invisible. The exit
        // rides last and is styled to stand out; a tier drops verbs, never
        // the way out (the full list lives in HELP, F1).
        let (keys, exit) = footer_keys(
            ui.view,
            ui.direct,
            footer.width as usize,
            ui.detail.is_some(),
            ui.view == View::Workflows && ui.wf_filter.typing,
        );
        let spans = vec![
            Span::styled(keys, Style::new().fg(PAL.subtext)),
            Span::raw("   "),
            Span::styled(exit, Style::new().fg(PAL.peach)),
        ];
        f.render_widget(Line::from(spans), footer);
    }

    // The DETAIL paints BEFORE modals: a modal must never live under the
    // detail overlay. Wave 646 (live find): `t` on the full-screen contract
    // opened the task transcript with the detail still up — the detail
    // repainted the whole body OVER the modal, so the transcript was
    // invisible while its key handler ate every key (t/R/Esc all dead: the
    // historic "invisible modal eats keys" class, by paint order). The
    // layering is views → detail → modal → toasts: whatever holds the
    // keyboard is what you see (toasts stay last, wave 134).
    if let Some(detail) = ui.detail.clone() {
        crate::detail::render_detail(
            f,
            board,
            body,
            &detail,
            &mut ui.detail_scroll,
            &mut ui.detail_hx,
            &mut ui.detail_h,
        );
    }
    if ui.modal.is_some() {
        // The ghost's OTHER eye (wave 1101's hunt): the keys trace names
        // what holds the keyboard at key time; this names what the FRAME
        // sees at draw time. A divergence between the two streams — keys
        // say Confirm, frames say none — means the state was cleared
        // between the key and the draw.
        tracing::trace!(target: "paint", view = ?ui.view, modal = ui.modal.is_some(), "frame");
        // render needs &mut to write back a clamped scroll offset.
        let mut modal = ui.modal.take().expect("checked");
        // P2 #9 dobór: the journal modal rereads the live board every frame —
        // it follows the engine/peer as events arrive instead of a frozen
        // open-time snapshot (a cursor pinned at the newest end auto-follows).
        if let Modal::Journal {
            entries,
            query,
            cursor,
            can_stop,
            can_read,
            ..
        } = &mut modal
        {
            crate::journal::refresh(entries, &board.journal, cursor);
            // Wave 773: the row under the cursor may have changed (new
            // events push rows) — the footer's X/T hints re-ask the store.
            let sel = crate::journal::visible(entries, query.as_str())
                .get(*cursor)
                .copied();
            let (s, r) = crate::journal::row_verbs(&ui.store, sel);
            *can_stop = s;
            *can_read = r;
        }
        // The inbox lives the same way (wave 639): an open inbox re-reads
        // the truth each frame — replies land and marks flip while you
        // watch, no Esc+M reopen. The truth is the STORE (the 963 rule on
        // the read side, the wave-979 live race): the board's mirror is a
        // tick old, the store read is not. Cursor rides the selected
        // envelope's id.
        if let Modal::Inbox {
            mail,
            cursor,
            query,
            ..
        } = &mut modal
        {
            let live = crate::inbox::store_mail(ui.store.envelopes(), &board.envelopes);
            crate::inbox::refresh(
                mail,
                cursor,
                query.as_str(),
                &live,
                &board.envelopes,
                &mut ui.locally_failed_mail,
            );
        }
        // The envelope DETAIL lives too (wave 797 — the list's sibling):
        // the reply you opened it for shows up when it lands, and `y`
        // yanks what exists now. Gone from the store → the last known
        // snapshot stays (a reading surface never closes itself).
        if let Modal::EnvelopeDetail { env, .. } = &mut modal {
            let live = crate::inbox::store_mail(ui.store.envelopes(), &board.envelopes);
            crate::inbox::refresh_detail(env, &live);
        }
        // The dialogs PICKER lives too (wave 802 — the class's last
        // snapshot surface): the board's dialog cache is scan-refreshed
        // behind the open modal, so a dialog created while you browse
        // shows up without an esc+reopen — and the cursor rides its
        // session id, not its row (a fresh dialog lands at index 0 on a
        // newest-first list; a row cursor would move onto the stranger).
        // A board-local read, zero wire; an unknown agent keeps the
        // snapshot (no news, reading surface never closes itself).
        if let Modal::DialogPicker {
            agent_id,
            sessions,
            active,
            cursor,
            query,
            ..
        } = &mut modal
        {
            crate::dialogs::refresh(board.sessions.get(agent_id), sessions, active, cursor);
            // The 802 cursor rides its session over the FULL list; under an
            // active filter the session it named may no longer be shown —
            // reseat onto a shown row (a cursor on an invisible row is a
            // lie). A local read, zero wire.
            let shown = crate::dialogs::shown(sessions, query.as_str());
            *cursor = crate::wf_filter::shown_reseat(&shown, *cursor);
        }
        // The dst HOST picker lives too (wave 810 — the 802 class's last
        // member, born a snapshot in 807): the roster churns under an open
        // arm form (a peer reconnects, the companion dies) and the picker
        // follows the board each frame — a joined host shows up, a left
        // host stops lying on the list, the cursor rides its host's NAME.
        // A board-local read, zero wire; the query survives the churn.
        if let Modal::HostPicker(p) = &mut modal {
            crate::host_picker::refresh(&board.agents, &mut p.hosts, &mut p.cursor);
            // The churn may have moved (or hidden) the row the cursor
            // rode to — reseat onto a SHOWN host (a cursor on an
            // invisible row is a lie; the 802 rule, the 809 shape).
            let shown = crate::host_picker::shown(&p.hosts, p.query.as_str());
            p.cursor = crate::wf_filter::shown_reseat(&shown, p.cursor);
        }
        // The transcript's verify journal rides the workflow's board
        // heartbeat (wave 799 — the task body went live in 798, the WHY
        // behind the verdict follows): the engine records the verify pass
        // BEFORE the board sees the workflow ended, so a row newer than
        // our timestamp guarantees fresh evidence. A local store read,
        // no wire; the resume path (wf_id: None) never re-reads.
        if let Modal::TaskTranscript {
            wf_id: Some(id),
            verify_ts,
            verify,
            ..
        } = &mut modal
        {
            let wf = board.workflows.iter().find(|w| &w.id == id);
            if crate::transcript::verify_stale(wf, *verify_ts) {
                if let Some(w) = wf {
                    *verify = drover_core::tasks::verify_journal(&ui.store, &w.id);
                    *verify_ts = w.state_changed_at;
                }
            }
        }
        render_modal(f, body, ui, &mut modal);
        ui.modal = Some(modal);
    }

    // Toasts: bottom-right of the body, stacked. Height counts WRAPPED
    // lines — an error toast used to be clipped after its first row (the
    // actual error text lived on the invisible second line).
    {
        let w = 60u16.min(body.width.saturating_sub(4));
        let shown: Vec<&Toast> = ui.toasts.iter().rev().take(3).collect();
        let rows: Vec<Line> = shown
            .iter()
            .map(|t| {
                let style = Style::new().fg(if t.err { PAL.peach } else { PAL.subtext });
                Line::from(Span::styled(t.text.clone(), style))
            })
            .collect();
        // The wrapped height — EXACT, by the same math the paint uses:
        // `wrapped_rows` ports ratatui's WordWrapper in widths only, so the
        // box fits what will actually be painted (the wave-873 live find:
        // the div-ceil estimate said 3 rows for `!! <111-col name> …`,
        // greedy wrap painted 4, and the fourth row — the operator's next
        // action — clipped below the box).
        let est: usize = shown
            .iter()
            .map(|t| wrapped_rows(&t.text, w as usize))
            .sum();
        let h = (est as u16).min(body.height.saturating_sub(1));
        if h > 0 {
            // The Screen view's LAST body row is the operator's own line —
            // the compose text, the direct keys, the copy `/` prompt. The
            // box RESERVES it (the 941 family: a surface's own row yields to
            // no overlay) and lands one row higher: live at 60×16 (wave 955)
            // a needs-you toast painted over `input ▏ …ast▍` and the
            // operator typed blind for the toast's whole 5 s. Other views
            // have no input row — feedback keeps the bottom corner there.
            let reserve: u16 = if ui.view == View::Screen { 1 } else { 0 };
            let area = Rect {
                x: body.x + body.width.saturating_sub(w + 1),
                y: body.y + body.height.saturating_sub(h + reserve),
                width: w,
                height: h,
            };
            // The stack CLEARS its rect before painting — every other
            // overlay does (modal popup, detail, settings), and the toast is
            // the LAST layer: without the clear its words painted glyph-by-
            // glyph over whatever sat underneath, and a second toast alive
            // reached a live board ROW — the frame read `▸ not parked at a
            // gate/1  → cancelled` (wave 954, live find: x refused an ended
            // row, y refused too, both toasts alive for 5 s). Feedback must
            // be readable, not spliced into the row it covers.
            f.render_widget(Clear, area);
            f.render_widget(Paragraph::new(rows).wrap(Wrap { trim: true }), area);
        }
    }
}

// --- screen view ---------------------------------------------------------

// --- modal rendering ======================================================

/// The pickers' popup: the width fits the popup's OWN rows — the elastic
/// percent (60%) is only the floor. Wave 645 (live find at 100×26): on a
/// narrow terminal the percent width cut the pickers' header hints
/// mid-phrase — the dialogs hint wrapped (`…g/G ends ·` / `⏎ resume · esc
/// cancel`), the palette's lost its `close` — the wave-642 lesson on the
/// WIDTH axis. The height comes from the rows' own wrap math
/// (`form_height`), the wave-86 content-sized lesson applied to the
/// percent bucket.
pub(super) fn picker_popup(area: Rect, rows: &[Line<'_>]) -> Rect {
    let elastic = (u32::from(area.width) * 60 / 100).max(6) as u16;
    let content = (rows.iter().map(|r| r.width()).max().unwrap_or(0) as u16)
        .saturating_add(2) // + the border
        .min(area.width);
    let w = elastic.max(content);
    let inner_w = usize::from(w.saturating_sub(2));
    centered_abs(
        area,
        w,
        crate::forms::form_height(rows, inner_w, area.height),
    )
}
