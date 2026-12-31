//! The place's capture and restore, on the live console (wave 1153).
//! The capture reads the standing fields — the view, the aimed agent
//! (id + name), the pane pin, the board row, the compose draft and the
//! sent-line ring — and is PURE over `&Ui`: the [`crate::place::PlaceKeep`]
//! flush compares captures to decide a write, so no mutation site has to
//! remember to mark anything dirty. The restore is the boot's apply:
//! aim fields land only when the file names an agent (the wave-912 id —
//! the roster seats the index on its first tick), the memory fields
//! (ring, draft) land regardless.

use super::*;

impl Ui {
    /// Where the console stands right now, as the file speaks it.
    pub(crate) fn capture_place(&self) -> crate::place::Place {
        crate::place::Place {
            view: self.view.title().to_string(),
            agent_id: self.sel_id.clone(),
            agent_name: self.sel_name.clone(),
            // The pin speaks while the strip has not landed (the boot
            // window, wave 1420): the cursor's pane reads empty before the
            // roster seats the agent, and a flush in that window would
            // rewrite the file's pin to nothing — the saved pane lost
            // before the strip ever had its say. In the steady state the
            // pin and the cursor agree (or the pin is gone — the unpin is
            // the honest word), so the fallback only fires in the window.
            pane: self
                .pane()
                .map(|p| p.target.clone())
                .or_else(|| self.pane_sel.clone()),
            wf_id: self.wf_sel_id.clone(),
            draft: self.input.as_str().to_string(),
            lines: self.hist.lines(),
        }
    }

    /// Land the boot on a restored place's AIM: the view, the aimed
    /// agent, its pane pin, the board row. The aim rides the same
    /// machinery a live move does: `sel_id` is the address
    /// ([`Ui::retarget_agent`] seats the index when the roster arrives),
    /// `pane_sel` is the pin ([`Ui::apply_pane_list`] lands the cursor
    /// when the strip arrives), `wf_sel_id` is the board pin
    /// ([`Ui::retarget_workflow`]). A BARE place (no agent id — the
    /// console was never aimed) refuses whole: the caller keeps today's
    /// boot (`record_sel(0)`).
    pub(crate) fn apply_restored(&mut self, p: &crate::place::Place) {
        if p.agent_id.is_empty() {
            return;
        }
        if let Some(v) = view_of(&p.view) {
            self.view = v;
        }
        self.sel_id = p.agent_id.clone();
        self.sel_name = p.agent_name.clone();
        self.pane_sel = p.pane.clone();
        self.wf_sel_id = p.wf_id.clone();
    }

    /// The place's MEMORY half — the sent-line ring and the unsent
    /// draft. Rides regardless of the aim: even a console that never
    /// moved keeps what it typed.
    pub(crate) fn apply_restored_memory(&mut self, p: &crate::place::Place) {
        self.hist.extend(p.lines.iter().cloned());
        if !p.draft.is_empty() {
            self.input = crate::text_editor::TextEditor::new(&p.draft, false);
        }
    }
}

/// The view word → the view. Unknown word (an older or hand-edited
/// file): `None` keeps the boot default (the screen view).
fn view_of(word: &str) -> Option<View> {
    match word {
        "screen" => Some(View::Screen),
        "workflows" => Some(View::Workflows),
        "hosts" => Some(View::Hosts),
        _ => None,
    }
}
