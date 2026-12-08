//! Wave 807: the arm form's dst row — pick the host the workflow RUNS on.
//!
//! The arm form had no way to see the fleet: a fresh `a` opens an empty dst
//! row and the operator typed the host blind (live friction twice in wave
//! 806 — `p` on the src row refused with "set dst first", and nothing on
//! the form said which hosts could even take the work). `p` on the dst row
//! opens THIS picker over the roster's command-capable hosts — the same
//! rule the src picker cycles by (`src_picker::src_hosts`): a send-only
//! peer runs nothing, so it is not a destination. ⏎ fills the dst row (the
//! editor carries the picked name with the family prefill semantics —
//! typing replaces it, BSpace edits), Esc returns unchanged. The form is
//! carried through both paths, so a closed picker can never eat keys (the
//! `esc_on_src_picker_returns_to_the_arm_form` contract).

use crate::ui::{toast, ArmFormData, HostPickerState, Modal, Ui, PAL};
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};

/// Open the dst host picker over the roster. A roster with no
/// command-capable peer is honest: no modal that can't mean anything —
/// a toast and the form stays (the dst row still accepts typed names,
/// and the submit's spine check refuses an empty dst with words).
pub(crate) fn open_host_picker(ui: &mut Ui, form: ArmFormData) {
    let hosts = crate::src_picker::src_hosts(&ui.agents());
    if hosts.is_empty() {
        toast(
            ui,
            "no command-capable hosts — type the host in the dst row".into(),
            true,
        );
        return;
    }
    ui.modal = Some(Modal::HostPicker(HostPickerState {
        form,
        hosts,
        cursor: 0,
    }));
}

/// The picker's keys — Esc returns to the arm form (VISIBLE — the picker
/// can never eat keys), j/k move over the roster, PgUp/PgDn page a big
/// fleet, Home/End jump to the ends, ⏎ fills dst with the picked host and
/// returns the form with the focus ON the dst row (Tab continues to the
/// prompt naturally).
pub(crate) fn picker_key(ui: &mut Ui, mut p: HostPickerState, key: &KeyEvent) -> Result<()> {
    let n = p.hosts.len();
    // Return path: the form ALWAYS comes back — picked or escaped. The
    // modal is replaced (not re-created after closing itself) — the guard
    // contract: esc closes the picker ALWAYS and the VISIBLE form returns.
    let mut picked: Option<String> = None;
    let mut back = false;
    match key.code {
        KeyCode::Esc => back = true,
        KeyCode::Down | KeyCode::Char('j') => {
            p.cursor = (p.cursor + 1).min(n.saturating_sub(1));
        }
        KeyCode::Up | KeyCode::Char('k') => p.cursor = p.cursor.saturating_sub(1),
        KeyCode::PageDown | KeyCode::PageUp => {
            p.cursor = crate::wf_filter::page_cursor(
                p.cursor,
                n,
                HOSTS_VISIBLE,
                key.code == KeyCode::PageDown,
            );
        }
        KeyCode::Home => p.cursor = 0,
        KeyCode::End => p.cursor = n.saturating_sub(1),
        KeyCode::Enter => {
            picked = p.hosts.get(p.cursor).cloned();
        }
        _ => {}
    }
    if let Some(host) = picked {
        let mut f = p.form.clone();
        f.dst = crate::text_editor::TextEditor::new(&host, true);
        f.field = 1; // the dst row — Tab continues to the prompt
        ui.modal = Some(Modal::ArmForm(f));
    } else if back {
        ui.modal = Some(Modal::ArmForm(p.form));
    } else {
        ui.modal = Some(Modal::HostPicker(p));
    }
    Ok(())
}

/// How many host rows the window shows — one PgUp/PgDn step moves the
/// cursor by exactly this page.
pub(crate) const HOSTS_VISIBLE: usize = 14;

/// The picker's rows: the header (what this picker is for and the honest
/// fleet size), the windowed host rows (the cursor's mark, the ✓ on the
/// host the form already names) and the `… N of M` tail for a fleet the
/// window can't show whole.
pub(crate) fn picker_rows(p: &HostPickerState) -> (&'static str, Vec<Line<'static>>) {
    let n = p.hosts.len();
    let current = p.form.dst.trim().to_string();
    let mut rows: Vec<Line> = vec![Line::from(Span::styled(
        " the fleet's command-capable hosts — ⏎ pick · j/k move · PgUp/PgDn page · esc cancel",
        Style::new().fg(PAL.subtext),
    ))];
    if n == 0 {
        // Legally unreachable (the open path refuses an empty roster) —
        // the render still says the truth instead of drawing nothing.
        rows.push(Line::from(Span::styled(
            "(no command-capable hosts)",
            Style::new().fg(PAL.subtext),
        )));
        return (" pick the dst host ", rows);
    }
    let height = HOSTS_VISIBLE.min(n);
    let start = p.cursor.saturating_sub(height / 2);
    for (i, h) in p.hosts.iter().enumerate().skip(start).take(height) {
        let sel = i == p.cursor;
        let style = if sel {
            Style::new().fg(PAL.accent).bold()
        } else {
            Style::new().fg(PAL.text)
        };
        let mark = if *h == current { "✓" } else { " " };
        rows.push(Line::from(vec![
            Span::styled(
                format!("{:>2} {mark} ", i + 1),
                Style::new().fg(PAL.subtext),
            ),
            Span::styled(h.clone(), style),
        ]));
    }
    if n > start + height {
        let seen = (start + height).min(n);
        rows.push(Line::from(Span::styled(
            format!("… {seen} of {n}"),
            Style::new().fg(PAL.subtext),
        )));
    }
    (" pick the dst host ", rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;
    use drover_core::remote_agents_shared::AgentInfo;

    fn key(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::NONE)
    }

    fn agent(id: &str, name: &str, cmds: bool) -> AgentInfo {
        AgentInfo {
            id: id.into(),
            name: name.into(),
            mode: drover_core::remote_agents_shared::AgentMode::Bypass,
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "h".into(),
            tags: Vec::new(),
            platform: Default::default(),
            version: "0.3.1".into(),
            autonomous: false,
            accepts_commands: cmds,
            connected_at: 0,
            connections: None,
            session_id: None,
            update_available: None,
        }
    }

    fn arm_form() -> ArmFormData {
        ArmFormData {
            field: 1,
            name: crate::text_editor::TextEditor::new("", true),
            dst: crate::text_editor::TextEditor::new("", true),
            prompt: crate::text_editor::TextEditor::new("", true),
            verify: crate::text_editor::TextEditor::new("", true),
            verify_on: crate::text_editor::TextEditor::new("", true),
            max_iter: crate::text_editor::TextEditor::new("", true),
            wake_in: crate::text_editor::TextEditor::new("", true),
            join_any: false,
            gate: false,
            src: crate::text_editor::TextEditor::new("", true),
        }
    }

    fn press(ui: &mut Ui, c: KeyCode) {
        if let Some(Modal::HostPicker(p)) = ui.modal.take() {
            picker_key(ui, p, &key(c)).unwrap();
        } else {
            panic!("the picker must still be open, got {:?}", ui.modal);
        }
    }

    /// The REAL path: `p` on the dst row opens the picker over the roster's
    /// command-capable hosts — the send-only peer is NOT a destination.
    #[test]
    fn p_on_the_dst_row_opens_the_fleet_and_send_only_is_out() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![
                agent("d1", "drover", false), // send-only: not a destination
                agent("k1", "kkk", true),
                agent("l1", "local", true),
            ];
        }
        let board = ui.board.blocking_read().clone();
        let mut form = arm_form();
        form.field = 1; // the dst row
        ui.modal = Some(Modal::ArmForm(form));
        crate::ui::handle_key(&mut ui, &board, key(KeyCode::Char('p'))).unwrap();
        let Some(Modal::HostPicker(p)) = &ui.modal else {
            panic!("expected HostPicker, got {:?}", ui.modal)
        };
        assert_eq!(
            p.hosts,
            vec!["kkk", "local"],
            "command-capable only, sorted; send-only drover is out"
        );
        assert_eq!(p.cursor, 0, "the picker starts on the first host");
    }

    /// ⏎ fills dst with the picked host and hands the VISIBLE form back,
    /// focus on the dst row; Esc returns the form unchanged. Both paths —
    /// the closed picker can never eat keys.
    #[test]
    fn enter_fills_dst_and_esc_returns_the_form_unchanged() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![agent("l1", "local", true)];
        }
        let mut form = arm_form();
        form.name = crate::text_editor::TextEditor::new("w807", true);
        ui.modal = Some(Modal::HostPicker(HostPickerState {
            form: form.clone(),
            hosts: vec!["kkk".into(), "local".into()],
            cursor: 1, // "local"
        }));
        press(&mut ui, KeyCode::Enter);
        let Some(Modal::ArmForm(f)) = &ui.modal else {
            panic!("the form must come back, got {:?}", ui.modal)
        };
        assert_eq!(f.dst.trim(), "local", "the picked host rides dst");
        assert_eq!(f.field, 1, "the focus stays on the dst row");
        assert_eq!(f.name.trim(), "w807", "the carried form's fields survive");
        // Esc from a fresh picker: the form comes back untouched.
        ui.modal = Some(Modal::HostPicker(HostPickerState {
            form,
            hosts: vec!["kkk".into(), "local".into()],
            cursor: 0,
        }));
        press(&mut ui, KeyCode::Esc);
        let Some(Modal::ArmForm(f)) = &ui.modal else {
            panic!("esc must return the form, got {:?}", ui.modal)
        };
        assert_eq!(f.dst.trim(), "", "esc fills nothing");
        assert_eq!(f.field, 1, "esc leaves the focus where it was");
    }

    /// The walks stay in bounds: End lands on the last host, Home on the
    /// first; the render's ✓ marks the host the form already names.
    #[test]
    fn the_walks_clamp_and_the_current_host_is_marked() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let mut form = arm_form();
        form.dst = crate::text_editor::TextEditor::new("local", true);
        ui.modal = Some(Modal::HostPicker(HostPickerState {
            form,
            hosts: vec!["kkk".into(), "local".into(), "remote-1".into()],
            cursor: 0,
        }));
        press(&mut ui, KeyCode::End);
        {
            let Some(Modal::HostPicker(p)) = &ui.modal else {
                panic!("the picker stays, got {:?}", ui.modal)
            };
            assert_eq!(p.cursor, 2, "End = the last host");
        }
        press(&mut ui, KeyCode::Home);
        {
            let Some(Modal::HostPicker(p)) = &ui.modal else {
                panic!("the picker stays, got {:?}", ui.modal)
            };
            assert_eq!(p.cursor, 0, "Home = the first host");
        }
        if let Some(Modal::HostPicker(p)) = &ui.modal {
            let (_t, rows) = picker_rows(p);
            let joined: Vec<String> = rows.iter().map(|l| l.to_string()).collect();
            let local = joined
                .iter()
                .find(|l| l.contains("local"))
                .expect("local rides a row");
            assert!(
                local.contains('✓'),
                "the form's current host is marked: {local}"
            );
            let kkk = joined
                .iter()
                .find(|l| l.contains("kkk"))
                .expect("kkk rides a row");
            assert!(!kkk.contains('✓'), "the others are not: {kkk}");
        } else {
            panic!("the picker stays, got {:?}", ui.modal);
        }
    }
}
