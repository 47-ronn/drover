//! Bracketed paste — a paste is ONE delivery (the herdr lesson:
//! `RawInputEvent::Paste` is a first-class event, routed to the popup input
//! or the focused pane; herdr without paste is a different product).
//!
//! With the mode off (drover before this), a paste arrived as a BURST of
//! key events: a `\n` inside the chunk fired the compose line or submitted
//! a form halfway through, a Tab switched views, digits jumped views (the
//! wave-726 class). With bracketed paste enabled the terminal wraps the
//! chunk in DCS 200/201 and crossterm delivers `Event::Paste(text)` — one
//! event, routed here to whatever surface typing would land on.
//!
//! Routing order mirrors `handle_key` exactly (copy mode → modal → detail →
//! direct → view), and a paste can only land where TYPING lands: everywhere
//! else it says so honestly (feedback is never invisible) and never
//! closes/recreates the surface it visited (the invisible-modal class).

use crate::text_editor::normalize_inline;
use crate::ui::{toast, Modal, Ui, View};
use anyhow::Result;

/// A paste bigger than this is refused AT THE BORDER, whole (the
/// spine-refusal class: refuse whole, refuse early, say so). 16 KiB is far
/// past any command, path or prompt — and nowhere near any wire limit.
pub(crate) const PASTE_MAX: usize = 16 * 1024;

/// Size in whole KiB, rounded UP — a paste one byte over the cap must read
/// "17 KiB", not "16 KiB — over the 16 KiB cap" (the display is honest).
fn kib_ceiling(bytes: usize) -> usize {
    bytes.div_ceil(1024)
}

/// Route one paste to the surface typing would land on. The chunk is NOT
/// key events — it carries no Enter/Tab/digit semantics of its own.
pub(crate) fn paste_text(ui: &mut Ui, raw: &str) -> Result<()> {
    if raw.len() > PASTE_MAX {
        toast(
            ui,
            format!(
                "paste dropped: {} KiB — over the {} KiB cap",
                kib_ceiling(raw.len()),
                PASTE_MAX / 1024
            ),
            true,
        );
        return Ok(());
    }
    // Copy mode: only its search prompt takes text (yank takes text OUT —
    // the screen itself is read-only here).
    if ui.copy.is_some() {
        if let Some(q) = ui.copy_search.as_mut() {
            // At the caret (wave 796): the prompt is a real editor; insert
            // does the same one-line fold the old push_str did.
            q.insert(raw);
        } else {
            paste_nowhere(ui);
        }
        return Ok(());
    }
    // A modal swallows the rest (its focused field, if it has one).
    if ui.modal.is_some() {
        return paste_modal(ui, raw);
    }
    // A detail screen is read-only.
    if ui.detail.is_some() {
        paste_nowhere(ui);
        return Ok(());
    }
    // Direct mode: the agent owns the keyboard — the paste belongs to it.
    if ui.direct && ui.view == View::Screen {
        ui.paste_direct(raw);
        return Ok(());
    }
    match ui.view {
        // The compose line: fold to ONE line, land whole, no early Enter.
        // While the history search owns the row the NEEDLE takes the
        // chunk — a paste is typing (the same one-line fold, the search
        // re-runs live); the line underneath stands untouched.
        View::Screen if ui.hist.searching() => {
            ui.hist.search_insert(&normalize_inline(raw));
        }
        View::Screen => ui.paste_compose(raw),
        // The board filter is a typing context (wave 726): pasted digits
        // must never jump views mid-filter. The paste lands AT the caret,
        // folded to one line (the editor's own insert).
        View::Workflows if ui.wf_filter.typing => {
            ui.wf_filter.edit.insert(raw);
        }
        _ => paste_nowhere(ui),
    }
    Ok(())
}

/// Honest feedback (feedback is never invisible): the paste landed nowhere.
fn paste_nowhere(ui: &mut Ui) {
    toast(ui, "nowhere to paste here".into(), true);
}

/// Paste into the OPEN modal's focused text field, or say honestly that
/// this modal has none. The modal is put back EXACTLY as it was taken —
/// a paste may never close (let alone recreate) it.
fn paste_modal(ui: &mut Ui, raw: &str) -> Result<()> {
    let line = normalize_inline(raw);
    match ui.modal.take() {
        // arm form: name · dst · prompt · verify · verify-on · max-iter ·
        // wake-in · (join) · src · (gate) — rows 7 and 9 are toggles.
        Some(Modal::ArmForm(mut f)) => {
            let fld = f.field;
            if fld != 7 && fld != 9 {
                let ed = match fld {
                    0 => &mut f.name,
                    1 => &mut f.dst,
                    2 => &mut f.prompt,
                    3 => &mut f.verify,
                    4 => &mut f.verify_on,
                    5 => &mut f.max_iter,
                    6 => &mut f.wake_in,
                    _ => &mut f.src,
                };
                if fld == 2 {
                    // The prompt is the contract's multi-line field (the
                    // send form's payload shape): the paste rides VERBATIM
                    // — its newlines are the rows the form arms and the
                    // row-per-line render shows. The fold here was the
                    // wave-730 class live again (the wave-1106 find: a
                    // pasted chunk painted as one concatenated line
                    // against the advertised "a pasted chunk keeps its
                    // newlines"); to/topic/verify/max-iter stay one-line
                    // folds (their contracts are one line).
                    ed.insert_verbatim(raw);
                } else {
                    ed.insert(&line);
                }
            } else {
                paste_nowhere(ui);
            }
            ui.modal = Some(Modal::ArmForm(f));
        }
        // send form: to · topic · payload. The paste rides INSIDE the
        // form — the reader's place (inbox_return) rides with it: a
        // paste mid-letter must not drop the return address.
        Some(Modal::SendForm {
            field,
            mut to,
            mut topic,
            mut payload,
            inbox_return,
        }) => {
            let ed = match field {
                0 => &mut to,
                1 => &mut topic,
                _ => &mut payload,
            };
            if field == 2 {
                // The payload is a LETTER: the paste rides verbatim — its
                // newlines are the letter's rows (the spine carries them,
                // the inbox detail rows them; the wave-730 live find was
                // exactly this fold). `insert_verbatim` normalizes the
                // \r family. to/topic stay one-line folds (spine: one
                // line — the header and the inbox rows are theirs).
                ed.insert_verbatim(raw);
            } else {
                ed.insert(&line);
            }
            ui.modal = Some(Modal::SendForm {
                field,
                to,
                topic,
                payload,
                inbox_return,
            });
        }
        // pane form: agent · name · cwd · (cli picker row).
        Some(Modal::PaneForm {
            field,
            mut agent,
            mut name,
            mut cwd,
            cli_idx,
            clis,
            job,
        }) => {
            let ed = match field {
                0 => &mut agent,
                1 => &mut name,
                2 => &mut cwd,
                _ => {
                    paste_nowhere(ui);
                    ui.modal = Some(Modal::PaneForm {
                        field,
                        agent,
                        name,
                        cwd,
                        cli_idx,
                        clis,
                        job,
                    });
                    return Ok(());
                }
            };
            ed.insert(&line);
            ui.modal = Some(Modal::PaneForm {
                field,
                agent,
                name,
                cwd,
                cli_idx,
                clis,
                job,
            });
        }
        Some(Modal::KeyForm {
            agent,
            kind,
            provider,
            mut value,
            path,
        }) => {
            value.insert(&line);
            ui.modal = Some(Modal::KeyForm {
                agent,
                kind,
                provider,
                value,
                path,
            });
        }
        Some(Modal::ModelForm {
            agent,
            kind,
            mut value,
            path,
        }) => {
            value.insert(&line);
            ui.modal = Some(Modal::ModelForm {
                agent,
                kind,
                value,
                path,
            });
        }
        Some(Modal::ResumeForm {
            agent,
            agent_id,
            provider,
            id,
            title,
            mut prompt,
        }) => {
            prompt.insert(&line);
            ui.modal = Some(Modal::ResumeForm {
                agent,
                agent_id,
                provider,
                id,
                title,
                prompt,
            });
        }
        Some(Modal::SearchForm { agent, mut query }) => {
            query.insert(&line);
            ui.modal = Some(Modal::SearchForm { agent, query });
        }
        Some(Modal::FleetSearchForm { mut query }) => {
            query.insert(&line);
            ui.modal = Some(Modal::FleetSearchForm { query });
        }
        // Type-to-filter modals: the paste lands AT THE CARET (wave 795 —
        // the filters are real editors; the palette's caret too).
        Some(Modal::Palette {
            items,
            mut query,
            cursor,
        }) => {
            query.insert(&line);
            ui.modal = Some(Modal::Palette {
                items,
                query,
                cursor,
            });
        }
        Some(Modal::Journal {
            entries,
            mut query,
            cursor,
            can_stop: _,
            can_read: _,
            hx,
        }) => {
            query.insert(&line);
            // Wave 773: the paste changed the filter — the row under the
            // cursor (and its verb truth) moves with it. The paste lands
            // AT THE CARET now (wave 793): the filter is a real editor.
            let sel = crate::journal::visible(&entries, query.as_str())
                .get(cursor)
                .copied();
            let (s, r) = crate::journal::row_verbs(&ui.store, sel);
            ui.modal = Some(Modal::Journal {
                entries,
                query,
                cursor,
                can_stop: s,
                can_read: r,
                hx,
            });
        }
        Some(Modal::Inbox {
            mail,
            mut query,
            cursor,
            typing,
        }) => {
            if typing {
                // At the caret (wave 795): the filter is a real editor.
                query.insert(&line);
            } else {
                paste_nowhere(ui);
            }
            ui.modal = Some(Modal::Inbox {
                mail,
                query,
                cursor,
                typing,
            });
        }
        // The pickers' type-to-filter queries (waves 805/806): a paste
        // lands AT THE CARET while typing — the filters are real editors
        // everywhere. Not typing → nowhere, honestly (the surface is
        // never closed or recreated by a paste).
        Some(Modal::DialogPicker {
            agent,
            agent_id,
            sessions,
            active,
            mut cursor,
            mut query,
            typing,
            win,
        }) => {
            if typing {
                query.insert(&line);
                let shown = crate::dialogs::shown(&sessions, query.as_str());
                cursor = crate::wf_filter::shown_reseat(&shown, cursor);
            } else {
                paste_nowhere(ui);
            }
            ui.modal = Some(Modal::DialogPicker {
                agent,
                agent_id,
                sessions,
                active,
                cursor,
                query,
                typing,
                win,
            });
        }
        Some(Modal::ModelPicker(mut p)) => {
            if p.typing {
                p.query.insert(&line);
                let shown = crate::model_picker::shown_models(&p.models, p.query.as_str());
                p.cursor = crate::wf_filter::shown_reseat(&shown, p.cursor);
            } else {
                paste_nowhere(ui);
            }
            ui.modal = Some(Modal::ModelPicker(p));
        }
        Some(Modal::SrcPicker(mut p)) => {
            if p.typing {
                p.query.insert(&line);
                let shown = crate::src_picker::shown(&p.tasks, p.query.as_str());
                p.cursor = crate::wf_filter::shown_reseat(&shown, p.cursor);
            } else {
                paste_nowhere(ui);
            }
            ui.modal = Some(Modal::SrcPicker(p));
        }
        // Wave 809: the dst host picker joined the family — its filter is
        // a real editor too, a paste lands AT THE CARET while typing.
        Some(Modal::HostPicker(mut p)) => {
            if p.typing {
                p.query.insert(&line);
                let shown = crate::host_picker::shown(&p.hosts, p.query.as_str());
                p.cursor = crate::wf_filter::shown_reseat(&shown, p.cursor);
            } else {
                paste_nowhere(ui);
            }
            ui.modal = Some(Modal::HostPicker(p));
        }
        // No text surface here — the modal goes back untouched (a paste may
        // never close it).
        other => {
            ui.modal = other;
            paste_nowhere(ui);
        }
    }
    Ok(())
}

#[cfg(test)]
mod pure_tests {
    //! The pure layer of the paste router: the refusal message must name
    //! the size in WHOLE KiB (ceiling) — one byte over the cap reads
    //! "17 KiB", never "16 KiB — over the 16 KiB cap" (the display is
    //! honest). The cap itself is behaviorally pinned by the routing test
    //! `paste_over_the_cap_is_refused_whole` on the real router.

    use super::{kib_ceiling, PASTE_MAX};

    #[test]
    fn the_refusal_names_the_size_in_whole_kib() {
        let bytes: Vec<u8> = vec![0; PASTE_MAX + 1];
        let one_byte_over = bytes.len();
        assert_eq!(kib_ceiling(one_byte_over), PASTE_MAX / 1024 + 1);
        let under: Vec<u8> = vec![0; PASTE_MAX - 1];
        assert_eq!(kib_ceiling(under.len()), PASTE_MAX / 1024);
    }
}
