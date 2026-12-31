//! The modal painter (0.12 slice 4): one function, every overlay — the
//! honest refusals, the forms, the pickers, the transcript, the inbox.
//! Pure paint: keys route through `modal_key`, never through here.

use super::render::picker_popup;
use super::*;

/// P3 #11 settings modal (`F4`): the resolved `[ui]` values — the config
/// file they came from (or that there is none) and the effective notify /
/// scrollback / poll rate. Read-only: shows what you are actually running,
pub(super) fn render_modal(f: &mut ratatui::Frame, area: Rect, ui: &mut Ui, modal: &mut Modal) {
    let popup = match modal {
        Modal::TaskTranscript { .. } => centered(area, 92, 88),
        Modal::Inbox { .. } => centered(area, 92, 70),
        Modal::EnvelopeDetail { .. } => centered(area, 92, 88),
        // The palette: CONTENT-SIZED height (wave 644 — the 642 lesson
        // reaches its last straggler): percent left ~8 dead rows under the
        // hint at the standard size and could cursor onto folded items on a
        // short terminal. The height is what its rows need (`popup_height`
        // — one source with the render); the width keeps the elastic
        // percent as its floor but fits the hint (wave 645, `popup_width`).
        Modal::Palette { items, query, .. } => centered_abs(
            area,
            crate::palette::popup_width(area.width),
            crate::palette::popup_height(
                crate::palette::cmd_filter(items, query).len(),
                area.height,
            ),
        ),
        // The navigator: the palette's content-sized geometry (the 644/645
        // rule) over the fleet's LIVE rows — the height is what its
        // filtered rows need, recomputed every frame.
        Modal::Navigator { query, .. } => centered_abs(
            area,
            crate::navigator::popup_width(area.width),
            crate::navigator::popup_height(
                crate::navigator::nav_filter(&crate::navigator::fleet_rows(ui), query.as_str())
                    .len(),
                area.height,
            ),
        ),
        Modal::Journal { .. } => centered(area, 92, 70),
        // FIXED-CONTENT modals take ABSOLUTE geometry: their rows don't
        // scale, and percents silently overflow (wave-86 live find: the
        // settings at 18% of a 44-row pane = 8 rows for 11 content rows —
        // notify/scrollback/poll drew OUTSIDE the border; wave 13 shipped
        // it, wave 72 grew the content, nobody saw the spill until now).
        // The settings size from their OWN rows now (863: the height was
        // the help window's `INFO_VISIBLE + 5` — 23 rows for 11 content
        // rows — and the 62-column box clipped three row tails).
        Modal::Settings => crate::settings::settings_rect(
            area,
            &ui.cfg,
            &ui.log_path(),
            ui.store.store_word().as_deref(),
        ),
        // Host diag (wave 1157): fixed-content — the box is what its own
        // rows need (the settings contract).
        Modal::HostDiag { name, res, .. } => crate::diag::diag_rect(area, name, res.as_ref()),
        // The help: wide enough for its hand-wrapped 72-char lines (no
        // re-wrap — the scroll window counts LOGICAL lines, so display
        // wrapping would push the tail below the fold again). The height
        // is body rows + borders + ONE footer row: the footer is painted
        // always (esc's promise), the body budget gives up that row
        // (help::body_budget) so the window's own tail stays in frame.
        Modal::Info { .. } => centered_abs(
            area,
            78.min(area.width.saturating_sub(2)),
            ((crate::help::INFO_VISIBLE + 3) as u16).min(area.height.saturating_sub(2)),
        ),
        // The forms: CONTENT-SIZED geometry (the wave-86 lesson, completed
        // for the forms): the popup height comes from the rows' own wrap
        // math (`form_height`), so a form never starves its tail — a static
        // 14-row arm form hid the gate row of a gated re-arm at the
        // STANDARD 150×44 (live find, wave 640). The fold window (BACKLOG
        // #18) then only scrolls what a short terminal genuinely cannot fit.
        Modal::ArmForm(f) => {
            let (_, rows, _) =
                crate::forms::arm_form_rows(f, &ui.agents(), ui.src_pending.as_deref());
            let inner_w = 62usize.min(area.width as usize).saturating_sub(2);
            centered_abs(
                area,
                62,
                crate::forms::form_height(&rows, inner_w, area.height),
            )
        }
        Modal::KeyForm {
            agent,
            kind,
            provider,
            value,
            path,
        } => {
            let (_, rows, _) = crate::forms::key_form_rows(agent, kind, provider, value, path);
            let inner_w = 62usize.min(area.width as usize).saturating_sub(2);
            centered_abs(
                area,
                62,
                crate::forms::form_height(&rows, inner_w, area.height),
            )
        }
        Modal::ResumeForm {
            agent,
            agent_id,
            provider,
            title,
            prompt,
            ..
        } => {
            let note = crate::forms::resume_runner_note(&ui.companion_runner, agent_id, provider);
            let (_, rows, _) = crate::forms::resume_form_rows(agent, title, prompt, note.as_ref());
            let inner_w = 62usize.min(area.width as usize).saturating_sub(2);
            centered_abs(
                area,
                62,
                crate::forms::form_height(&rows, inner_w, area.height),
            )
        }
        Modal::PaneForm {
            field,
            agent,
            name,
            cwd,
            cli_idx,
            ..
        } => {
            let (_, rows, _) = crate::forms::pane_form_rows(*field, agent, name, cwd, *cli_idx);
            let inner_w = 62usize.min(area.width as usize).saturating_sub(2);
            centered_abs(
                area,
                62,
                crate::forms::form_height(&rows, inner_w, area.height),
            )
        }
        Modal::SendForm {
            field,
            to,
            topic,
            payload,
            ..
        } => {
            let (_, rows, _) = crate::forms::send_form_rows(*field, to, topic, payload);
            let inner_w = 62usize.min(area.width as usize).saturating_sub(2);
            centered_abs(
                area,
                62,
                crate::forms::form_height(&rows, inner_w, area.height),
            )
        }
        Modal::ModelForm {
            kind, value, path, ..
        } => {
            let (_, rows, _) = crate::forms::model_form_rows(kind, value, path);
            let inner_w = 62usize.min(area.width as usize).saturating_sub(2);
            centered_abs(
                area,
                62,
                crate::forms::form_height(&rows, inner_w, area.height),
            )
        }
        Modal::SearchForm { agent, query } => {
            let (_, rows, _) =
                crate::forms::search_form_rows(agent, query, ui.search_pending.as_ref());
            let inner_w = 62usize.min(area.width as usize).saturating_sub(2);
            centered_abs(
                area,
                62,
                crate::forms::form_height(&rows, inner_w, area.height),
            )
        }
        Modal::FleetSearchForm { query } => {
            let (_, rows, _) =
                crate::forms::fleet_search_form_rows(query, ui.fleet_search.as_ref());
            let inner_w = 62usize.min(area.width as usize).saturating_sub(2);
            centered_abs(
                area,
                62,
                crate::forms::form_height(&rows, inner_w, area.height),
            )
        }
        // The fixed-content PICKERS + confirm: content-sized heights (the
        // wave-86 lesson, third application). A percent height works by
        // coincidence at one terminal size and clips the modal's OWN rows
        // at another — the src picker's keys line sat below the fold at
        // the STANDARD 150×44 (live find, wave 641). Width stays the
        // elastic percent (picker rows are short); the height is the
        // rows' wrap math, clamped to the area. The elastic SCROLLERS
        // (SearchHits, TranscriptView) keep the percent bucket — their
        // height IS the scroll viewport.
        Modal::Confirm { question, .. } => {
            let (_, rows) = crate::confirm::confirm_rows(question);
            picker_popup(area, &rows)
        }
        Modal::DialogPicker {
            agent,
            sessions,
            active,
            cursor,
            query,
            typing,
            win,
            ..
        } => {
            // The renderer publishes the painted window (the screen_h
            // pattern, the 868/869 contract): the page rides what was
            // drawn.
            let budget = crate::dialogs::rows_budget(area.height, area.width, agent);
            let n = crate::dialogs::shown(sessions, query.as_str()).len();
            *win = (budget.min(n)) as u16;
            let (_, rows) = crate::dialogs::picker_rows(
                sessions, active, *cursor, query, *typing, budget, agent,
            );
            picker_popup(area, &rows)
        }
        Modal::SrcPicker(p) => {
            let (_, rows) = crate::src_picker::picker_rows_in(
                p,
                crate::src_picker::rows_budget(area.height, area.width),
            );
            picker_popup(area, &rows)
        }
        Modal::HostPicker(p) => {
            let (_, rows) = crate::host_picker::picker_rows(
                p,
                crate::host_picker::rows_budget(area.height, area.width),
            );
            picker_popup(area, &rows)
        }
        Modal::ModelPicker(p) => {
            let (_, rows) = crate::model_picker::picker_rows(
                p,
                crate::model_picker::rows_budget(area.height, area.width),
            );
            picker_popup(area, &rows)
        }
        // The hits: content-sized popups (the wave-86 lesson reaching the
        // hits — wave 870): the height fits the painted window and clamps
        // on a short terminal; the budget is the 868/869 contract and the
        // renderer publishes the painted window (the screen_h pattern).
        Modal::SearchHits {
            agent,
            hits,
            cursor,
            win,
            ..
        } => {
            let wait = ui.cited_pending.as_ref().is_some_and(|(a, s, q)| {
                *a == *agent
                    && hits
                        .get(*cursor)
                        .is_some_and(|h| h.session_id == *s && h.seq == *q)
            });
            let budget = crate::transcript::hits_rows_budget(
                area.height,
                area.width,
                hits.len(),
                crate::transcript::HITS_VISIBLE,
                wait,
            );
            *win = (budget.min(hits.len())) as u16;
            let (_, rows) = crate::transcript::hits_rows(
                hits,
                agent,
                ui.cited_pending.as_ref(),
                *cursor,
                budget,
            );
            picker_popup(area, &rows)
        }
        Modal::FleetHits {
            rows,
            cursor,
            notes,
            win,
            ..
        } => {
            // Same publication; the failed hosts' notes ride as extra
            // chrome below the list — the budget reserves their wrapped
            // rows — and the fetching word its own row (wave 1315).
            let wait = ui.cited_pending.as_ref().is_some_and(|(a, s, q)| {
                rows.get(*cursor)
                    .is_some_and(|r| *a == r.agent && r.hit.session_id == *s && r.hit.seq == *q)
            });
            let budget = crate::fleet_search::fleet_hits_budget(
                area.height,
                area.width,
                rows.len(),
                notes,
                crate::fleet_search::FLEET_HITS_VISIBLE,
                wait,
            );
            *win = (budget.min(rows.len())) as u16;
            let (_, l) = crate::fleet_search::fleet_hits_rows(
                rows,
                *cursor,
                notes,
                budget,
                ui.cited_pending.as_ref(),
            );
            picker_popup(area, &l)
        }
        _ => centered(area, 60, 50),
    };
    f.render_widget(Clear, popup);
    // The ghost's geometry eye (wave 1101's hunt): WHICH modal and the
    // rect it paints into, per frame — a degenerate/absent rect in the
    // trace means the paint, not the state, is where the ghost lives.
    // The SHORT name (wave 1104): a per-frame `?modal` Debug printed
    // whole payloads (the help body — 6.9MB a minute during the 1103
    // hunt) and trim_log evicted the hunt's own evidence. The Confirm's
    // question stays its own short field — the 1101 reading lived on it.
    let question = match &*modal {
        Modal::Confirm { question, .. } => Some(question.as_str()),
        _ => None,
    };
    tracing::trace!(target: "paint", variant = modal_name(modal), question, popup = ?popup, "render_modal");
    // The screen_h pattern for modals (wave 868): the keys page by what
    // is actually VISIBLE — a popup shrunk by a short terminal must not
    // leave the paging math living at a constant.
    ui.modal_h = popup.height.saturating_sub(2);
    // P1.4 transcript: its own scrollable renderer (manual windowing,
    // no re-wrap — scroll math needs exact line counts). BACKLOG #15:
    // `task: None` = the loading job is still in flight — a loading row,
    // not a frozen empty frame.
    // The live query: the open line's text wins, the applied narrowing
    // holds while the line is closed (the 1142 law). Owned clones — the
    // match below borrows the modal's scroll/hx mutably.
    let (tq, tf) = if let Modal::TaskTranscript {
        filter, applied, ..
    } = modal
    {
        let live = match filter.as_ref().map(|f| f.as_str()) {
            Some(t) if !t.is_empty() => t.to_string(),
            _ => applied.clone(),
        };
        (live, filter.clone())
    } else {
        (String::new(), None)
    };
    let tf = tf.as_ref();
    if let Modal::TaskTranscript {
        verify,
        wf_name,
        agent,
        task,
        scroll,
        hx,
        at_tail,
        receipt,
        history,
        hcur,
        ..
    } = modal
    {
        let hcur = *hcur;
        crate::transcript::render_task_transcript(
            f,
            popup,
            wf_name,
            agent,
            task.as_ref(),
            scroll,
            hx,
            at_tail,
            verify,
            receipt.as_deref(),
            &tq,
            tf,
            history,
            hcur,
        );
        return;
    }
    // P2 #5 palette: its own renderer (query line + highlighted rows).
    if let Modal::Palette {
        items,
        query,
        cursor,
    } = modal
    {
        crate::palette::render_palette(f, popup, items, query, cursor);
        return;
    }
    // The fleet navigator: its own renderer (query line + state-icon rows).
    if let Modal::Navigator { query, cursor } = modal {
        crate::navigator::render_navigator(f, popup, ui, query, cursor);
        return;
    }
    // P2 #9 journal: its own renderer (query line + windowed rows).
    if let Modal::Journal {
        entries,
        query,
        cursor,
        hx,
        can_stop,
        can_read,
    } = modal
    {
        let sel_row = crate::journal::visible(entries, query.as_str())
            .get(*cursor)
            .copied();
        let can_open = crate::journal::row_can_open(&ui.store, sel_row);
        crate::journal::render_journal(
            f, popup, entries, query, cursor, hx, *can_stop, *can_read, can_open,
        );
        return;
    }
    // P3 #11 settings: its own renderer (a key → value → origin table).
    // The values come from ui.cfg — the RUNNING config — every frame: the
    // live reload (apply_ui_config) reaches an OPEN modal, the modal never
    // shows a stale open-time snapshot (the 1021 live find).
    if matches!(modal, Modal::Settings) {
        crate::settings::render_settings(
            f,
            popup,
            &ui.cfg,
            &ui.log_path(),
            ui.store.store_word().as_deref(),
        );
        return;
    }
    // Host diag (wave 1157): its own renderer — the report's rows, the
    // honest reading words while the probe is on the wire.
    if let Modal::HostDiag { name, res, .. } = modal {
        crate::diag::render_diag(f, popup, name, res.as_ref());
        return;
    }
    // The envelope detail: its own full-screen scrollable renderer.
    if let Modal::EnvelopeDetail {
        env, scroll, hx, ..
    } = modal
    {
        crate::inbox::render_envelope_detail(f, popup, env, scroll, hx);
        return;
    }
    // The inbox: its own renderer (rows + the selected envelope's detail).
    if let Modal::Inbox {
        mail,
        cursor,
        query,
        typing,
    } = modal
    {
        crate::inbox::render_inbox(f, popup, mail, *cursor, query, *typing);
        return;
    }
    // The third element: the FOCUSED LINE index (forms only) — the
    // renderer windows the rows around it on a short terminal (BACKLOG #18).
    // The info chrome (the modal's own words — the 884 family reaching its
    // last silent surface): the reading position ` ▕ 1-18 of 255` (a body
    // that fits reads bare — the 153 honesty) and the crop word (wave 944
    // — the screen's x-word reaching the info reader): the hand-wrapped
    // lines SLICE at narrow widths (no re-wrap), and an unstated cut hides
    // the tails forever — the help has no horizontal reader. When any info
    // row exceeds the slice width, the title names the cut (` x{N}+`).
    let mut info_vis = crate::help::INFO_VISIBLE;
    let mut info_pos = String::new();
    // Owned clones: the match below needs `modal` whole — a borrowed
    // filter field would hold it across the match arm (E0503). The editor
    // is one short line; the clone is free.
    let (mut modal_filter, mut modal_applied) =
        (None::<crate::text_editor::TextEditor>, String::new());
    let info_crop: String = if let Modal::Info {
        body,
        scroll,
        filter,
        applied,
        ..
    } = modal
    {
        modal_filter = filter.clone();
        modal_applied = applied.clone();
        // The window this frame's popup actually shows (modal_h was
        // published above): the footer row is reserved (body_budget),
        // the clamp mirrors info_rows'.
        info_vis = crate::help::INFO_VISIBLE
            .min(crate::help::body_budget(usize::from(ui.modal_h)).max(1))
            .saturating_sub(usize::from(filter.is_some()));
        let live = match filter.as_ref().map(|f| f.as_str()) {
            Some(t) if !t.is_empty() => t.to_string(),
            _ => applied.clone(),
        };
        let narrowed_rows = crate::help::info_matches(body, &live).len();
        info_pos = if narrowed_rows != body.lines().count() {
            crate::help::info_counter(narrowed_rows, body.lines().count(), true)
        } else {
            crate::help::info_pos(narrowed_rows, *scroll, info_vis)
        };
        let iw = (78usize.min(area.width as usize).saturating_sub(2)).saturating_sub(3);
        let widest = body
            .lines()
            .map(unicode_width::UnicodeWidthStr::width)
            .max()
            .unwrap_or(0);
        crate::detail::cut_word(widest, iw)
            .map(|w| format!(" {w}"))
            .unwrap_or_default()
    } else {
        String::new()
    };
    let (title, lines, scroll_to): (&str, Vec<Line>, Option<usize>) = match modal {
        Modal::Settings => unreachable!("broken out above — settings has its own renderer"),
        Modal::HostDiag { .. } => unreachable!("broken out above — host diag has its own renderer"),
        Modal::Confirm { question, .. } => {
            let (t, l) = crate::confirm::confirm_rows(question);
            (t, l, None)
        }
        Modal::Info {
            title,
            body,
            scroll,
            ..
        } => {
            let live = match &modal_filter {
                Some(f) if !f.as_str().is_empty() => f.as_str().to_string(),
                _ => modal_applied.clone(),
            };
            let narrowed = !live.is_empty();
            let (t, l) = crate::help::info_rows(
                title,
                body,
                *scroll,
                // The filter line eats one body row while it is open (the
                // footer is chrome and never a body row — the 868 contract
                // extends to the line).
                crate::help::body_budget(usize::from(ui.modal_h))
                    .saturating_sub(usize::from(modal_filter.is_some())),
                &live,
            );
            // The hand-wrapped lines are wider than a narrow popup: CROP,
            // never re-wrap — a wrapped line eats display rows and pushes
            // the window's own tail below the fold (the reading family:
            // exact rows demand no wrap). The width is the POPUP's inner
            // (borders off) with a margin below ratatui's wrap boundary —
            // a crop exactly AT the boundary still wraps the tail word.
            let iw = (78usize.min(area.width as usize).saturating_sub(2)).saturating_sub(3);
            let mut l = l
                .into_iter()
                .map(|ln| crate::detail::hslice_line(&ln, 0, iw))
                .collect::<Vec<_>>();
            // The filter line (herdr #1825) rides as the LAST body row —
            // the one honest typed-line renderer of the 793/794 family,
            // the caret drawn only while the line is actually open.
            if let Some(f) = modal_filter.as_ref() {
                let suffix = if narrowed {
                    format!(
                        "  {}",
                        crate::help::info_counter(
                            crate::help::info_matches(body, &live).len(),
                            body.lines().count(),
                            true,
                        )
                        .trim_start()
                    )
                } else {
                    String::new()
                };
                l.push(Line::from(crate::filter_line::filter_line_spans(
                    " / ▏ ", f, &suffix, iw as u16, true,
                )));
            }
            // The footer: the modal's own words (the hands exist in
            // info_key — the 884 family sells them here; on a fitting body
            // only esc's promise). The LAST inner row — the body budget
            // already gave up this row (help::body_budget), so the
            // window's own tail stays in frame.
            let segs = crate::help::info_footer_segs(
                body.lines().count(),
                info_vis,
                modal_filter.is_some(),
                narrowed,
            );
            let footer = crate::ui::verbs_line(area.width.saturating_sub(2) as usize, &segs, 1);
            l.push(Line::from(Span::styled(
                footer,
                Style::new().fg(PAL.subtext),
            )));
            (t, l, None)
        }
        Modal::PaneForm {
            field,
            agent,
            name,
            cwd,
            cli_idx,
            ..
        } => {
            let (t, l, f) = crate::forms::pane_form_rows(*field, agent, name, cwd, *cli_idx);
            (t, l, Some(f))
        }
        Modal::ArmForm(f) => {
            let (t, l, focus) =
                crate::forms::arm_form_rows(f, &ui.agents(), ui.src_pending.as_deref());
            (t, l, Some(focus))
        }
        Modal::SrcPicker(p) => {
            // The renderer publishes the painted window (the screen_h
            // pattern, modal edition): the page rides what was drawn.
            let budget = crate::src_picker::rows_budget(area.height, area.width);
            let n = crate::src_picker::shown(&p.tasks, p.query.as_str()).len();
            p.win = (budget.min(n)) as u16;
            let (t, l) = crate::src_picker::picker_rows_in(p, budget);
            (t, l, None)
        }
        Modal::HostPicker(p) => {
            // The renderer publishes the painted window (the screen_h
            // pattern, the 868 contract): the page rides what was drawn.
            let budget = crate::host_picker::rows_budget(area.height, area.width);
            let n = crate::host_picker::shown(&p.hosts, p.query.as_str()).len();
            p.win = (budget.min(n)) as u16;
            let (t, l) = crate::host_picker::picker_rows(p, budget);
            (t, l, None)
        }
        Modal::SendForm {
            field,
            to,
            topic,
            payload,
            ..
        } => {
            let (t, l, f) = crate::forms::send_form_rows(*field, to, topic, payload);
            (t, l, Some(f))
        }
        Modal::ModelForm {
            kind, value, path, ..
        } => {
            let (t, l, f) = crate::forms::model_form_rows(kind, value, path);
            (t, l, Some(f))
        }
        Modal::ModelPicker(p) => {
            // The renderer publishes the painted window (the screen_h
            // pattern, the 868 contract): the page rides what was drawn.
            let budget = crate::model_picker::rows_budget(area.height, area.width);
            let n = crate::model_picker::shown_models(&p.models, p.query.as_str()).len();
            p.win = (budget.min(n)) as u16;
            let (t, l) = crate::model_picker::picker_rows(p, budget);
            (t, l, None)
        }
        Modal::KeyForm {
            agent,
            kind,
            provider,
            value,
            path,
        } => {
            let (t, l, f) = crate::forms::key_form_rows(agent, kind, provider, value, path);
            (t, l, Some(f))
        }
        Modal::DialogPicker {
            agent,
            sessions,
            active,
            cursor,
            query,
            typing,
            ..
        } => {
            // The geometry arm already published `win` — the budget is
            // the same fact (same area, same frame).
            let budget = crate::dialogs::rows_budget(area.height, area.width, agent);
            let (t, l) = crate::dialogs::picker_rows(
                sessions, active, *cursor, query, *typing, budget, agent,
            );
            (t, l, None)
        }
        Modal::ResumeForm {
            agent,
            agent_id,
            provider,
            title,
            prompt,
            ..
        } => {
            let note = crate::forms::resume_runner_note(&ui.companion_runner, agent_id, provider);
            let (t, l, f) = crate::forms::resume_form_rows(agent, title, prompt, note.as_ref());
            (t, l, Some(f))
        }
        Modal::SearchForm { agent, query } => {
            let (t, l, f) =
                crate::forms::search_form_rows(agent, query, ui.search_pending.as_ref());
            (t, l, Some(f))
        }
        Modal::FleetSearchForm { query } => {
            let (t, l, f) = crate::forms::fleet_search_form_rows(query, ui.fleet_search.as_ref());
            (t, l, Some(f))
        }
        // The hits: content-sized popups now (the wave-86 lesson reaching
        // the hits — wave 870): the height fits the painted window and
        // clamps on a short terminal; the budget is the 868/869 contract
        // (the geometry arm already published `win` — same area, same
        // frame).
        Modal::SearchHits {
            agent,
            hits,
            cursor,
            ..
        } => {
            let wait = ui.cited_pending.as_ref().is_some_and(|(a, s, q)| {
                *a == *agent
                    && hits
                        .get(*cursor)
                        .is_some_and(|h| h.session_id == *s && h.seq == *q)
            });
            let budget = crate::transcript::hits_rows_budget(
                area.height,
                area.width,
                hits.len(),
                crate::transcript::HITS_VISIBLE,
                wait,
            );
            let (t, l) = crate::transcript::hits_rows(
                hits,
                agent,
                ui.cited_pending.as_ref(),
                *cursor,
                budget,
            );
            (t, l, None)
        }
        Modal::FleetHits {
            rows,
            cursor,
            notes,
            ..
        } => {
            // Same budget; the failed hosts' notes ride as extra chrome
            // below the list — the budget reserves their wrapped rows —
            // and the fetching word its own row (wave 1315).
            let wait = ui.cited_pending.as_ref().is_some_and(|(a, s, q)| {
                rows.get(*cursor)
                    .is_some_and(|r| *a == r.agent && r.hit.session_id == *s && r.hit.seq == *q)
            });
            let budget = crate::fleet_search::fleet_hits_budget(
                area.height,
                area.width,
                rows.len(),
                notes,
                crate::fleet_search::FLEET_HITS_VISIBLE,
                wait,
            );
            let (t, l) = crate::fleet_search::fleet_hits_rows(
                rows,
                *cursor,
                notes,
                budget,
                ui.cited_pending.as_ref(),
            );
            (t, l, None)
        }
        Modal::FleetTranscript {
            rows,
            cursor,
            notes: _,
            messages,
        } => {
            // The context of the fleet hit: the hit's own host speaks in the
            // header (`fleet_view_rows`); the notes ride along (esc returns
            // them to the hits) but stay out of the peek itself. No hit
            // under the cursor = nothing to draw (the per-host None shape).
            let Some(r) = rows.get(*cursor) else { return };
            let l = crate::fleet_search::fleet_view_rows(r, messages);
            (" cited context ", l, None)
        }
        Modal::TranscriptView {
            hits,
            cursor,
            messages,
            ..
        } => match crate::transcript::view_rows(hits, *cursor, messages) {
            Some((t, l)) => (t, l, None),
            None => return,
        },
        // handled above (own renderer, early return)
        Modal::TaskTranscript { .. } => unreachable!(),
        // handled above (own renderer, early return)
        Modal::EnvelopeDetail { .. } => unreachable!(),
        // handled above (own renderer, early return)
        Modal::Inbox { .. } => unreachable!(),
        // handled above (own renderer, early return)
        Modal::Palette { .. } => unreachable!(),
        // handled above (own renderer, early return)
        Modal::Navigator { .. } => unreachable!(),
        // handled above (own renderer, early return)
        Modal::Journal { .. } => unreachable!(),
    };
    // BACKLOG #18: the forms window their rows around the FOCUSED line —
    // on a short terminal the focus stays visible instead of sinking
    // below the fold (the arm form's ctrl+n → gate was blind there).
    // The window counts LOGICAL lines; a hint wrapping at narrow widths
    // may eat a display row, the label column still rides the focus.
    let avail_rows = popup.height.saturating_sub(2) as usize;
    let inner_w = popup.width.saturating_sub(2) as usize;
    let lines = crate::forms::windowed_with_verbs(lines, scroll_to, avail_rows, inner_w);
    let p = Paragraph::new(lines).wrap(Wrap { trim: false }).block(
        Block::new()
            .borders(Borders::ALL)
            .border_style(Style::new().fg(PAL.accent))
            .title(format!("{title}{info_pos}{info_crop}")),
    );
    f.render_widget(p, popup);
}
