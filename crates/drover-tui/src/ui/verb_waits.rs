//! The swallowed-verb family lives here, by itself (the 0.12 file rule:
//! one family, one file — ui.rs was 108 lines from the 5000 ceiling while
//! the family grew through 1458–1464). The word at the swallow, the
//! per-chord classifiers and the two naming dictionaries moved VERBATIM;
//! the tests stay at `ui/verb_waits_tests.rs` — a ui child, reached
//! through ui's re-exports — and the swallow call site is unchanged.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::widgets::toast;
use super::{Modal, Ui, View};

/// The modal's word in a SENTENCE (the 914 dictionary, wave 1458): the
/// trace name above is the fact a LOG needs; the toast needs the word an
/// operator reads — "the dialogs picker", not "dialogs". No wildcard arm
/// (the same compile law): a future variant must name itself.
pub(crate) fn authored_surface_word(modal: &Modal) -> &'static str {
    match modal {
        Modal::PaneForm { .. } => "the pane form",
        Modal::ArmForm(_) | Modal::SrcPicker(_) | Modal::HostPicker(_) => "the arm form",
        Modal::SendForm { .. } => "the letter form",
        Modal::KeyForm { .. } => "the key form",
        Modal::ModelPicker(_) | Modal::ModelForm { .. } => "the model form",
        Modal::DialogPicker { .. } => "the dialogs picker",
        Modal::ResumeForm { .. } => "the resume form",
        Modal::SearchForm { .. } => "the search form",
        Modal::FleetSearchForm { .. } => "the fleet search",
        Modal::SearchHits { .. } | Modal::FleetHits { .. } => "the search hits",
        Modal::TaskTranscript { .. }
        | Modal::TranscriptView { .. }
        | Modal::FleetTranscript { .. } => "the transcript",
        Modal::Inbox { .. } | Modal::EnvelopeDetail { .. } => "the inbox",
        Modal::Palette { .. } => "the palette",
        Modal::Navigator { .. } => "the navigator",
        Modal::Confirm { .. } => "the question",
        // The reading family never reaches the toast (the verb pass-through
        // at `surface_verb_over_reading` answers first — the 1311 law); the
        // arm exists so the match stays total.
        Modal::Info { .. } | Modal::Settings | Modal::Journal { .. } | Modal::HostDiag { .. } => {
            "the reading surface"
        }
    }
}

/// Does THIS modal silently eat ctrl+k? (the 1459 classifier — the
/// 1458 leftover). The chord has two lives in the authored family: over
/// a TextEditor it is the kill-to-end chord (the README's form contract —
/// handled, never silent), over an editor-less reader or an idle `/`
/// filter list it fell into `_ => {}` and vanished. The fields OWN the
/// answer: a typing filter edits, an idle one ate. Confirm never counts
/// as silent — its frame ANSWERS any other key with "no". The reading
/// family never reaches the swallow (the 1311 pass-through); the arms
/// keep the match total (the modal_name compile law).
pub(crate) fn ctrl_k_silent(modal: &Modal) -> bool {
    match modal {
        // Editors: the chord is kill-to-end — handled, never silent.
        Modal::PaneForm { .. }
        | Modal::ArmForm(_)
        | Modal::SendForm { .. }
        | Modal::KeyForm { .. }
        | Modal::ModelForm { .. }
        | Modal::ResumeForm { .. }
        | Modal::SearchForm { .. }
        | Modal::FleetSearchForm { .. }
        | Modal::Palette { .. }
        | Modal::Navigator { .. } => false,
        // The / filter family: typing feeds the editor; the idle list ate.
        Modal::DialogPicker { typing, .. } | Modal::Inbox { typing, .. } => !*typing,
        Modal::SrcPicker(p) => !p.typing,
        Modal::HostPicker(p) => !p.typing,
        Modal::ModelPicker(p) => !p.typing,
        // The transcript's line: an open line edits, a closed line ate.
        Modal::TaskTranscript { filter, .. } => filter.is_none(),
        // Editor-less readers: the chord was silent meat.
        Modal::SearchHits { .. }
        | Modal::FleetHits { .. }
        | Modal::TranscriptView { .. }
        | Modal::FleetTranscript { .. }
        | Modal::EnvelopeDetail { .. } => true,
        // The question ANSWERS any other key ("any other key no").
        Modal::Confirm { .. } => false,
        // Reading family — passes through at surface_verb_over_reading.
        Modal::Info { .. } | Modal::Settings | Modal::Journal { .. } | Modal::HostDiag { .. } => {
            false
        }
    }
}

/// Does THIS modal silently eat Tab? (the 1460 classifier — the view
/// family's leftover after the F-family's 1458 and ctrl+k's 1459). Tab has
/// lives in the authored family: over the MULTI-FIELD forms (pane/arm/
/// send) it MOVES THE FIELD (handled, never silent), over an idle src
/// picker it CYCLES THE HOST (handled). The single-field forms' editors
/// pass it through and nothing owns it — eaten, like everywhere else with
/// no Tab handler: the header's own "tab views" hint dying in silence.
/// Confirm never counts as silent — its frame ANSWERS any other key with
/// "no". The match stays total (the modal_name compile law).
pub(crate) fn tab_silent(modal: &Modal) -> bool {
    match modal {
        // The multi-field forms: Tab moves the field — handled, never
        // silent.
        Modal::PaneForm { .. } | Modal::ArmForm(_) | Modal::SendForm { .. } => false,
        // The src picker: idle Tab cycles the host (handled); a typing
        // picker passes the editor's "no" and eats it.
        Modal::SrcPicker(p) => p.typing,
        // The question ANSWERS any other key ("any other key no"); the
        // settings and the diag ANSWER by closing ("any key (including
        // esc) closes" — the surface's own contract). An answered press
        // is never silence: a waits-word there would lie twice.
        Modal::Confirm { .. } | Modal::Settings | Modal::HostDiag { .. } => false,
        // Everywhere else no handler owns Tab: the swallow is real.
        Modal::DialogPicker { .. }
        | Modal::Inbox { .. }
        | Modal::HostPicker(_)
        | Modal::ModelPicker(_)
        | Modal::ModelForm { .. }
        | Modal::KeyForm { .. }
        | Modal::ResumeForm { .. }
        | Modal::SearchForm { .. }
        | Modal::FleetSearchForm { .. }
        | Modal::Palette { .. }
        | Modal::Navigator { .. }
        | Modal::TaskTranscript { .. }
        | Modal::SearchHits { .. }
        | Modal::FleetHits { .. }
        | Modal::TranscriptView { .. }
        | Modal::FleetTranscript { .. }
        | Modal::EnvelopeDetail { .. }
        | Modal::Info { .. }
        | Modal::Journal { .. } => true,
    }
}

/// Does THIS modal silently eat ctrl+g? (the 1461 classifier — the last
/// of the swallowed-verb family after the F-verbs' 1458, ctrl+k's 1459 and
/// the view family's 1460). The chord is modifier-blind in the vim
/// grammar: the bare-`g` arms match by CODE, so over an IDLE list ctrl+g
/// walks to the top (or back to the form) — an ACTION, never silence.
/// A typing list passes the editor's "no" and eats it. The navigator
/// toggles ITSELF closed on the chord (the 891 rule); the always-on
/// readers own it as vim-top; the forms' editors pass it through and the
/// `_ => {}` eats it. Confirm never counts as silent — its frame ANSWERS
/// any other key with "no". The match stays total (the modal_name law).
pub(crate) fn ctrl_g_silent(modal: &Modal) -> bool {
    match modal {
        // The vim-'g' lists: idle — the arm acts (no word); typing — the
        // editor passed the chord through and nothing took it.
        Modal::DialogPicker { typing, .. } | Modal::Inbox { typing, .. } => *typing,
        Modal::SrcPicker(p) => p.typing,
        Modal::HostPicker(p) => p.typing,
        // The transcript's line: an open line eats the chord, a closed
        // line's vim-`g` walks to the top.
        Modal::TaskTranscript { filter, .. } => filter.is_some(),
        // The navigator toggles ITSELF closed on the chord.
        Modal::Navigator { .. } => false,
        // Always-on readers: the chord is vim-top. The info popup is
        // field-owned: a CLOSED line's vim-`g` walks to the top, an OPEN
        // line's editor passes the chord through and it is eaten.
        Modal::EnvelopeDetail { .. } | Modal::SearchHits { .. } | Modal::FleetHits { .. } => false,
        Modal::Info { filter, .. } => filter.is_some(),
        // The question ANSWERS any other key ("any other key no"); the
        // settings and the diag ANSWER by closing ("any key (including
        // esc) closes" — the surface's own contract). An answered press
        // is never silence: a waits-word there would lie twice.
        Modal::Confirm { .. } | Modal::Settings | Modal::HostDiag { .. } => false,
        // Everywhere else nothing owns the chord: the forms' editors pass
        // it through, the palette/navigator filter editors likewise, the
        // reading family has no `g` arm — the `_ => {}` eats it while the
        // help promises the navigator "from any view".
        Modal::PaneForm { .. }
        | Modal::ArmForm(_)
        | Modal::SendForm { .. }
        | Modal::ModelForm { .. }
        | Modal::KeyForm { .. }
        | Modal::ResumeForm { .. }
        | Modal::SearchForm { .. }
        | Modal::FleetSearchForm { .. }
        | Modal::ModelPicker(_)
        | Modal::Palette { .. }
        | Modal::TranscriptView { .. }
        | Modal::FleetTranscript { .. }
        | Modal::Journal { .. } => true,
    }
}

/// Does THIS modal silently eat ctrl+o? (the 1462 classifier — the last
/// "Everywhere" verb: the help promises "ctrl+o jump back" among the keys
/// that work everywhere, and over a modal it died in silence while the
/// family around it learned to speak). The bench `o` is modifier-blind
/// like the vim `g`: the arms match by CODE, so over the envelope detail
/// and the hits readers ctrl+o JUMPS TO THE SCREEN (an action, never
/// silence), over an IDLE inbox list it jumps too, over a TYPING one the
/// editor passes it through and it was eaten. Everywhere else nothing
/// owns it — eaten. Confirm never counts as silent — its frame ANSWERS
/// any other key with "no". The match stays total (the modal_name law).
pub(crate) fn ctrl_o_silent(modal: &Modal) -> bool {
    match modal {
        // The inbox list: idle — the `o` bench verb jumps to the mail's
        // screen (an action); typing — the editor passed the chord
        // through and nothing took it.
        Modal::Inbox { typing, .. } => *typing,
        // The always-on bench readers: the chord is the `o` door.
        Modal::EnvelopeDetail { .. } | Modal::SearchHits { .. } | Modal::FleetHits { .. } => false,
        // The question ANSWERS any other key ("any other key no").
        Modal::Confirm { .. } => false,
        // The settings and the diag ANSWER by closing ("any key
        // (including esc) closes" — the surface's own contract): the
        // press is answered, a waits-word there would lie twice.
        Modal::Settings | Modal::HostDiag { .. } => false,
        // Everywhere else no handler owns the chord — the pickers, the
        // forms' editors, the navigator, the palette, the reading family,
        // the transcript views: the `_ => {}` ate it while the help
        // promised the jump back "everywhere".
        Modal::PaneForm { .. }
        | Modal::ArmForm(_)
        | Modal::SendForm { .. }
        | Modal::ModelForm { .. }
        | Modal::KeyForm { .. }
        | Modal::ResumeForm { .. }
        | Modal::SearchForm { .. }
        | Modal::FleetSearchForm { .. }
        | Modal::DialogPicker { .. }
        | Modal::SrcPicker(_)
        | Modal::HostPicker(_)
        | Modal::ModelPicker(_)
        | Modal::Palette { .. }
        | Modal::Navigator { .. }
        | Modal::TaskTranscript { .. }
        | Modal::TranscriptView { .. }
        | Modal::FleetTranscript { .. }
        | Modal::Info { .. }
        | Modal::Journal { .. } => true,
    }
}

/// Does THIS modal silently eat `?`? (the 1464 classifier — the family's
/// last gap after the F-verbs' 1458, ctrl+k's 1459, the view family's
/// 1460, `M`+ctrl+g's 1461, ctrl+o's 1462 and the 1463 answering law).
/// The list views' help verb ("`?` opens it from the list views") is a
/// LETTER: every open line types it — the forms' editors, the `/`
/// filters, the journal's type-to-filter (from the first keystroke) —
/// and the answering faces ANSWER it (the info's idle tail closes the
/// popup, the settings and the diag close on any key, the confirm says
/// "any other key no"). The word fires only where the press fell into
/// `_ => {}` meat. The gate lives in [`verb_waits_word`]: the verb's own
/// home is the list views — on \[1\] `?` types into the pane (the help's
/// own words), a word there would lie. The match stays total (the
/// modal_name compile law).
pub(crate) fn qmark_silent(modal: &Modal) -> bool {
    match modal {
        // Editors own letters: the `?` types into the line.
        Modal::PaneForm { .. }
        | Modal::ArmForm(_)
        | Modal::SendForm { .. }
        | Modal::KeyForm { .. }
        | Modal::ModelForm { .. }
        | Modal::ResumeForm { .. }
        | Modal::SearchForm { .. }
        | Modal::FleetSearchForm { .. }
        | Modal::Palette { .. }
        | Modal::Navigator { .. } => false,
        // The / filter family: typing feeds the editor (a letter is
        // meat); the idle list ate it (only `/` starts the line).
        Modal::DialogPicker { typing, .. } | Modal::Inbox { typing, .. } => !*typing,
        Modal::SrcPicker(p) => !p.typing,
        Modal::HostPicker(p) => !p.typing,
        Modal::ModelPicker(p) => !p.typing,
        // The transcript's line: an open line edits, a closed line ate.
        Modal::TaskTranscript { filter, .. } => filter.is_none(),
        // The journal's type-to-filter owns letters FROM THE FIRST
        // KEYSTROKE — idle browse types too, never silent.
        Modal::Journal { .. } => false,
        // The help popup ANSWERS with both faces: an open line edits, a
        // closed line's idle tail CLOSES the popup (any non-arm key
        // does). An answered press is never silence (the 1463 law).
        Modal::Info { .. } => false,
        // Editor-less readers: the letter was silent meat.
        Modal::SearchHits { .. }
        | Modal::FleetHits { .. }
        | Modal::TranscriptView { .. }
        | Modal::FleetTranscript { .. }
        | Modal::EnvelopeDetail { .. } => true,
        // The question ANSWERS any other key ("any other key no"); the
        // settings and the diag ANSWER by closing ("any key (including
        // esc) closes"). An answered press is never silence.
        Modal::Confirm { .. } | Modal::Settings | Modal::HostDiag { .. } => false,
    }
}

/// The digit's target view in a sentence. The pattern bounds the char to
/// '1'..='3'; a fourth view names itself here to compile.
pub(crate) fn view_waits_word(d: char) -> &'static str {
    match d {
        '1' => "view 1 waits",
        '2' => "view 2 waits",
        _ => "view 3 waits",
    }
}

/// The F-family's word at the swallow (the live find, wave 1458): over an
/// AUTHORED modal F1/F3/F4 died in TOTAL silence — the operator pressed a
/// header-hinted verb ("F1 help · F3 journal" rides every view) and the
/// screen answered nothing; the live hunt spent minutes learning a centered
/// picker held the keys. The swallow law STANDS (a verb never destroys
/// authored input — esc is the way out, key_close_tests); the SILENCE goes:
/// the toast names the surface and the key that leaves it (the 841 grammar
/// — the words name what acts NOW). ctrl+k joined in 1459 with a classifier
/// ([`ctrl_k_silent`]) and a view gate: the word fires only where the chord
/// IS the palette verb (on \[1\] screen ctrl+k is the pane's kill chord —
/// naming the palette there would be a lie; the chord world differs). The
/// view family joined in 1460: Tab (the header's own "tab views" hint,
/// behind [`tab_silent`] and the direct handover — there the agent owns
/// every key, Tab included) and the view digits (their word borrows the
/// global arms' OWN gate: off \[1\] — there digits type into the compose
/// line — and outside a typing board filter, the 726 find). The last two
/// joined in 1461: `M` (the gate is the global arm's OWN condition
/// verbatim — the list views, outside a typing board filter; no modal
/// handler owns the letter) and ctrl+g (behind [`ctrl_g_silent`] — the
/// vim grammar matches the chord by code, so idle lists ACT on it and
/// must not speak). ctrl+o closed the family in 1462 ([`ctrl_o_silent`] —
/// the bench `o` is modifier-blind the same way). `?` joined in 1464
/// ([`qmark_silent`], F1's word — the same verb): behind the verb's own
/// home gate (the list views; on \[1\] the letter types into the pane) and
/// only over eaten meat — every open line types the letter, the info's
/// idle tail answers by closing, the confirm answers "no", the settings
/// and the diag answer by closing.
pub(crate) fn verb_waits_word(ui: &mut Ui, modal: &Modal, key: &KeyEvent) {
    let list_view_verbs_live = ui.view != View::Screen && !ui.wf_filter.typing;
    let waits = match key.code {
        KeyCode::F(1) => "help waits",
        KeyCode::F(3) => "the journal waits",
        KeyCode::F(4) => "settings wait",
        // The list views' own help verb speaks F1's word (the same verb,
        // the 1464 arm): only where the press was eaten meat — a letter
        // types into every open line, the answered faces answer.
        KeyCode::Char('?') if list_view_verbs_live && qmark_silent(modal) => "help waits",
        KeyCode::Char('k')
            if key.modifiers.contains(KeyModifiers::CONTROL)
                && ui.view != View::Screen
                && !ui.direct
                && ctrl_k_silent(modal) =>
        {
            "the palette waits"
        }
        KeyCode::Tab if !ui.direct && tab_silent(modal) => "the views wait",
        KeyCode::Char(d @ '1'..='3') if list_view_verbs_live => view_waits_word(d),
        KeyCode::Char('M') if list_view_verbs_live => "the inbox waits",
        KeyCode::Char('g')
            if key.modifiers.contains(KeyModifiers::CONTROL)
                && !(ui.direct && ui.view == View::Screen)
                && ctrl_g_silent(modal) =>
        {
            "the navigator waits"
        }
        KeyCode::Char('o')
            if key.modifiers.contains(KeyModifiers::CONTROL)
                && !(ui.direct && ui.view == View::Screen)
                && ctrl_o_silent(modal) =>
        {
            "the jump back waits"
        }
        _ => return,
    };
    toast(
        ui,
        format!(
            "{waits} — esc leaves {} first",
            authored_surface_word(modal)
        ),
        false,
    );
}

/// The trace's short word for the modal (wave 1104): the eyes' traces
/// fired `?modal` Debug PER FRAME and PER SWALLOWED KEY, printing whole
/// payloads — the help body, transcripts, picker rows. The wave-1103 F1
/// hunt alone flooded the log 6.9MB a minute and `trim_log` evicted the
/// hunt's own evidence mid-hunt. The name is the fact a trace needs
/// (WHICH modal); the payload lives in the capture and the flush eye's
/// needle. No wildcard arm: a future variant must name itself to compile.
pub(crate) fn modal_name(modal: &Modal) -> &'static str {
    match modal {
        Modal::PaneForm { .. } => "pane_form",
        Modal::SendForm { .. } => "send_form",
        Modal::KeyForm { .. } => "key_form",
        Modal::ModelForm { .. } => "model_form",
        Modal::DialogPicker { .. } => "dialogs",
        Modal::ResumeForm { .. } => "resume_form",
        Modal::SearchForm { .. } => "search_form",
        Modal::FleetSearchForm { .. } => "fleet_search_form",
        Modal::SearchHits { .. } => "search_hits",
        Modal::FleetHits { .. } => "fleet_hits",
        Modal::TranscriptView { .. } => "transcript_view",
        Modal::FleetTranscript { .. } => "fleet_transcript",
        Modal::Confirm { .. } => "confirm",
        Modal::Info { .. } => "info",
        Modal::TaskTranscript { .. } => "task_transcript",
        Modal::Inbox { .. } => "inbox",
        Modal::EnvelopeDetail { .. } => "envelope_detail",
        Modal::Palette { .. } => "palette",
        Modal::Navigator { .. } => "navigator",
        Modal::Journal { .. } => "journal",
        Modal::ArmForm(_) => "arm_form",
        Modal::SrcPicker(_) => "src_picker",
        Modal::HostPicker(_) => "host_picker",
        Modal::ModelPicker(_) => "model_picker",
        Modal::HostDiag { .. } => "host_diag",
        Modal::Settings => "settings",
    }
}
