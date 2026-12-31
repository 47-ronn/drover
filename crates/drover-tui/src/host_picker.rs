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
//!
//! Wave 809: the picker joins the 792–806 family — `/` is a type-to-filter
//! real editor (printable keys feed the query, the nav verbs gate on
//! `!typing`), the cursor walks and picks the SHOWN rows, a paste lands at
//! the caret, and the render speaks the filter honestly (the family
//! `filter_line`, the `N of M` against the full list, words on an empty
//! set). A fleet of many hosts is navigated by name, not by j-k count.
//!
//! Wave 810: the picker LIVES (the 802 class's last member — it was born
//! a snapshot in 807): the roster churns under an open arm form (a peer
//! reconnects, the companion dies), and the picker follows the board each
//! frame — a host that joined shows up, a host that left stops lying on
//! the list, the cursor rides its host's NAME, the query survives the
//! churn. A board-local read, zero wire.

use crate::ui::{toast, HostPickerState, Modal, Ui, PAL};
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};

/// Open the dst/receiver picker over the roster. A roster with no
/// command-capable peer is honest: no modal that can't mean anything —
/// a toast and the form stays (the row still accepts typed names, and
/// the submit's spine check refuses an empty one with words). The
/// target says which form comes back (807's arm or 953's send).
pub(crate) fn open_host_picker(ui: &mut Ui, target: crate::ui::PickerTarget) {
    let hosts = crate::src_picker::src_hosts(&ui.agents());
    if hosts.is_empty() {
        toast(
            ui,
            match &target {
                crate::ui::PickerTarget::Arm(_) => {
                    "no command-capable hosts — type the host in the dst row".into()
                }
                crate::ui::PickerTarget::Send { .. } => {
                    "no command-capable hosts — type the receiver in the to row".into()
                }
            },
            true,
        );
        // The refusal keeps the FORM, not just the words: the caller's `p`
        // arm handed the editors over, so the refusal puts the form back
        // itself (today the clone dispatch leaves the original intact —
        // this makes the contract hold under either dispatch, the 864
        // guard).
        ui.modal = Some(target.back());
        return;
    }
    ui.modal = Some(Modal::HostPicker(HostPickerState {
        target,
        hosts,
        cursor: 0,
        query: crate::text_editor::TextEditor::new("", true),
        typing: false,
        win: 0, // fresh open: the const applies until the first paint
    }));
}

/// Does a host match the query? Substring, case-insensitive, over the
/// name the row shows (the family matcher — the row's visible words only;
/// an empty query shows everything).
pub(crate) fn host_matches(host: &str, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    q.is_empty() || host.to_lowercase().contains(&q)
}

/// The shown rows under the query — indices into the full list, order
/// preserved (the family `shown_indices` walker; nav verbs and the pick
/// ride this set — a filtered list never hides a row from the cursor).
pub(crate) fn shown(hosts: &[String], query: &str) -> Vec<usize> {
    crate::wf_filter::shown_indices(hosts, query, |h: &String, q: &str| host_matches(h, q))
}

/// The open picker follows the fleet (wave 810): `live` is the board's
/// roster AS IT STANDS. A roster that did not change is no news — the
/// cursor and everything else stay put (this runs every frame). A change
/// lands in the still-open picker and the cursor rides its host's NAME,
/// not its row: a join above it must not move the selection onto a
/// stranger (the 802 rule). A host that left stops lying on the list;
/// the cursor on the leaver falls back to its clamped place. An empty
/// command-capable roster is the honest truth — the render says so in
/// words; the reading surface never closes itself.
pub(crate) fn refresh(
    live: &[drover_core::AgentInfo],
    hosts: &mut Vec<String>,
    cursor: &mut usize,
) {
    let fresh = crate::src_picker::src_hosts(live);
    if *hosts == fresh {
        return;
    }
    let under = hosts.get(*cursor).cloned();
    *hosts = fresh;
    let fell_back = (*cursor).min(hosts.len().saturating_sub(1));
    *cursor = under
        .and_then(|h| hosts.iter().position(|x| x == &h))
        .unwrap_or(fell_back);
}

/// The picker's keys — the interactive layer: Esc returns to the arm form
/// (VISIBLE — the picker can never eat keys), j/k move over the SHOWN
/// rows, PgUp/PgDn page a big fleet, Home/End jump to the shown ends, g/G
/// walk the same ends (the dialogs pattern — the letters are otherwise
/// dead here), ⏎ fills dst with the picked host and returns the form with
/// the focus ON the dst row (Tab continues to the prompt naturally).
///
/// The filter (the 792–806 family, here too — wave 809): `/` starts
/// typing, every printable key then feeds the query (the verbs gate on
/// `!typing` — nothing is lost, j moves once you are not), ⏎ keeps the
/// filter and drops the caret (no pick from the filter line — the 794
/// rule), esc closes the picker ALWAYS — mid-typing too (the modal
/// invariant). The cursor stays an index into the FULL list and names a
/// SHOWN row at every mutation point: an edit that filtered the current
/// row out reseats it onto the first shown one.
pub(crate) fn picker_key(ui: &mut Ui, mut p: HostPickerState, key: &KeyEvent) -> Result<()> {
    // The shown set under the query AS IT STANDS — the nav verbs ride it;
    // the edit arm recomputes it after feeding the editor (the inbox
    // lesson: the clamp reads the CURRENT query, not the stale one).
    let mut shown_idx = shown(&p.hosts, p.query.as_str());
    // Repair any stale state BEFORE the key runs (the 805 dialogs rule):
    // the cursor names a shown row at every key, so ⏎ never picks a
    // hidden host.
    p.cursor = crate::wf_filter::shown_reseat(&shown_idx, p.cursor);
    // Return path: the form ALWAYS comes back — picked or escaped. The
    // modal is replaced (not re-created after closing itself) — the guard
    // contract: esc closes the picker ALWAYS and the VISIBLE form returns.
    let mut picked: Option<String> = None;
    let mut back = false;
    match key.code {
        KeyCode::Esc => back = true,
        KeyCode::Char('/') if !p.typing => p.typing = true,
        KeyCode::Down | KeyCode::Char('j') if !p.typing => {
            p.cursor = crate::wf_filter::shown_step(&shown_idx, p.cursor, true);
        }
        KeyCode::Up | KeyCode::Char('k') if !p.typing => {
            p.cursor = crate::wf_filter::shown_step(&shown_idx, p.cursor, false);
        }
        KeyCode::PageDown | KeyCode::PageUp if !p.typing => {
            // The page rides what the renderer LAST painted (wave 869,
            // the 868 contract): the popup shrinks on a short terminal
            // and the const page would walk the cursor through rows
            // nobody sees. Unpainted (0) → the const applies.
            let page = if p.win > 0 {
                usize::from(p.win)
            } else {
                HOSTS_VISIBLE
            };
            p.cursor = crate::wf_filter::shown_page(
                &shown_idx,
                p.cursor,
                page,
                key.code == KeyCode::PageDown,
            );
        }
        KeyCode::Home if !p.typing => {
            p.cursor = shown_idx.first().copied().unwrap_or(0);
        }
        KeyCode::End if !p.typing => {
            p.cursor = shown_idx.last().copied().unwrap_or(0);
        }
        // The dialogs pattern (d3dd7a3's ends wave): the letters are
        // otherwise dead here, so g/G walk the shown ends like dialogs'
        // own pair — and the footer names them (the 841 rule: a verb the
        // footer advertises never swallows).
        KeyCode::Char('g') if !p.typing => {
            p.cursor = shown_idx.first().copied().unwrap_or(0);
        }
        KeyCode::Char('G') if !p.typing => {
            p.cursor = shown_idx.last().copied().unwrap_or(0);
        }
        KeyCode::Enter => {
            if p.typing {
                // Applied filter claims no focus (the 794 rule); Enter on
                // the filter line never picks a host.
                p.typing = false;
            } else {
                // The SHOWN row under the cursor — the rank in the shown
                // set maps back to the full-list index, so a filtered
                // view picks exactly the host the operator sees.
                let rank = crate::wf_filter::shown_rank(&shown_idx, p.cursor).unwrap_or(0);
                picked = shown_idx.get(rank).and_then(|&i| p.hosts.get(i)).cloned();
            }
        }
        // The editor owns the keyboard while typing (the 795 family):
        // printable, Backspace/Delete, ←/→ caret, the ctrl-chords, space.
        // An edit that filtered the cursor's row out reseats it onto the
        // first shown row — a cursor on an invisible row is a lie.
        _ if p.typing => {
            p.query.handle_key(key);
            shown_idx = shown(&p.hosts, p.query.as_str());
            p.cursor = crate::wf_filter::shown_reseat(&shown_idx, p.cursor);
        }
        _ => {}
    }
    if let Some(host) = picked {
        ui.modal = Some(p.target.filled(&host));
    } else if back {
        ui.modal = Some(p.target.back());
    } else {
        ui.modal = Some(Modal::HostPicker(p));
    }
    Ok(())
}

/// How many host rows the window shows — one PgUp/PgDn step moves the
/// cursor by exactly this page.
pub(crate) const HOSTS_VISIBLE: usize = 14;

/// How many host rows fit the popup on THIS terminal (wave 869, the 868
/// contract): the popup is content-sized, but a short terminal CLAMPS it
/// — and the header (~106 chars) wraps at a narrow width. The budget
/// subtracts that overhead WRAPPED at the narrowest plausible popup (the
/// elastic floor), never as a row constant: an uncounted wrap is a
/// clipped tail and a cursor walking rows nobody painted. The `borders`
/// term is honest about the CLAMP: a popup that hits the terminal's edge
/// (`form_height`'s `min`) keeps its own 2 border rows inside the same
/// area, so the true inner is `area_h − 4`, not `− 2`.
pub(crate) fn rows_budget(area_h: u16, area_w: u16) -> usize {
    let iw = usize::from(area_w * 60 / 100).max(20);
    let header = 106usize.div_ceil(iw); // `the fleet's command-capable hosts — …`
    let filter = 2; // the query line (grows while typing — pads wide)
    let counter = 1; // `… N of M`, when it appears
    let borders = 2; // the clamped popup's own border rows
    let overhead = header + filter + counter + borders;
    (usize::from(area_h).saturating_sub(2))
        .saturating_sub(overhead)
        .clamp(1, HOSTS_VISIBLE)
}

/// The picker's rows: the header (what this picker is for and the honest
/// fleet size), the filter line (the family renderer — the caret rides
/// its position while typing, an applied filter claims none, the counter
/// keeps its columns), the windowed SHOWN host rows (the cursor's mark,
/// the ✓ on the host the form already names, the SHOWN-rank numbers) and
/// the `… N of M` tail for a fleet the window can't show whole. `budget`
/// is how many HOST rows the popup on THIS terminal really shows
/// (`rows_budget`, the 868 contract): the standard geometry passes
/// `HOSTS_VISIBLE` and the paint is unchanged; a short terminal's shrunk
/// budget keeps the tail in frame.
pub(crate) fn picker_rows(
    p: &HostPickerState,
    budget: usize,
) -> (&'static str, Vec<Line<'static>>) {
    // The shown set under the query — every row, the counter and the tail
    // speak THIS set (the 792–806 family: the filter line carries the
    // N-of-M against the full list).
    let shown_idx = shown(&p.hosts, p.query.as_str());
    let n = shown_idx.len();
    let current = p.target.current().to_string();
    // The keys SPEAK THE STATE (the journal's typed footer grammar):
    // under the caret pick/move/page are dead (they gate on `!typing`).
    let keys = if p.typing {
        "letters filter · ←/→ caret · ⏎ keep · esc cancel"
    } else {
        "⏎ pick · j/k move · / filter · PgUp/PgDn page · g/G ends · esc cancel"
    };
    let mut rows: Vec<Line> = vec![Line::from(Span::styled(
        format!(" the fleet's command-capable hosts — {keys}"),
        Style::new().fg(PAL.subtext),
    ))];
    // The filter line (the family): the caret rides ITS position while
    // typing; an applied-but-idle filter claims no caret (the 794 rule);
    // the counter keeps its columns however long the query grows.
    let suffix = if p.query.as_str().is_empty() && !p.typing {
        "( / filters )".to_string()
    } else {
        format!("  ·  {} of {}", n, p.hosts.len())
    };
    rows.push(Line::from(crate::filter_line::filter_line_spans(
        "filter ▏ ",
        &p.query,
        &suffix,
        70,
        p.typing,
    )));
    if p.hosts.is_empty() {
        // Legally unreachable (the open path refuses an empty roster) —
        // the render still says the truth instead of drawing nothing.
        rows.push(Line::from(Span::styled(
            "(no command-capable hosts)",
            Style::new().fg(PAL.subtext),
        )));
        return (p.target.title(), rows);
    }
    if n == 0 {
        // Words, not rows (the wave-153 honesty class): a filter that
        // matches nothing says so and draws no host rows.
        rows.push(Line::from(Span::styled(
            format!("(no hosts match {:?})", p.query.as_str()),
            Style::new().fg(PAL.subtext),
        )));
        return (p.target.title(), rows);
    }
    let rank = crate::wf_filter::shown_rank(&shown_idx, p.cursor).unwrap_or(0);
    let height = budget.min(n);
    let start = rank.saturating_sub(height / 2);
    for (off, &i) in shown_idx.iter().skip(start).take(height).enumerate() {
        let h = &p.hosts[i];
        let sel = i == p.cursor;
        let style = if sel {
            Style::new().fg(PAL.accent).bold()
        } else {
            Style::new().fg(PAL.text)
        };
        let mark = if *h == current { "✓" } else { " " };
        rows.push(Line::from(vec![
            // Row numbers speak the SHOWN rank (the 805 model-picker
            // rule): the number is the position in what you see.
            Span::styled(
                format!("{:>2} {mark} ", start + off + 1),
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
    (p.target.title(), rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;
    use drover_core::remote_agents_shared::AgentInfo;

    fn key(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::NONE)
    }

    /// The pick chord (wave 1415): ctrl+p opens the pickers — plain `p`
    /// types (the 807 trade traded away typing; a `peach` host was
    /// untypable under the old steal).
    fn ctrl_key(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::CONTROL)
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

    fn arm_form() -> crate::ui::ArmFormData {
        crate::ui::ArmFormData {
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
        crate::ui::handle_key(&mut ui, &board, ctrl_key(KeyCode::Char('p'))).unwrap();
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
            target: crate::ui::PickerTarget::Arm(form.clone()),
            hosts: vec!["kkk".into(), "local".into()],
            cursor: 1, // "local"
            query: crate::text_editor::TextEditor::new("", true),
            typing: false,
            win: 0,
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
            target: crate::ui::PickerTarget::Arm(form),
            hosts: vec!["kkk".into(), "local".into()],
            cursor: 0,
            query: crate::text_editor::TextEditor::new("", true),
            typing: false,
            win: 0,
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
            target: crate::ui::PickerTarget::Arm(form),
            hosts: vec!["kkk".into(), "local".into(), "remote-1".into()],
            cursor: 0,
            query: crate::text_editor::TextEditor::new("", true),
            typing: false,
            win: 0,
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
            let (_t, rows) = picker_rows(p, HOSTS_VISIBLE);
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

    // --- wave 809: the filter is a real editor (the 792–806 family) ----

    /// `/` starts typing; printed letters feed the QUERY, not the verbs —
    /// `j` filters instead of moving, the shown set narrows and the
    /// cursor is NOT stranded on a hidden row. The old picker ate these
    /// keys in `_ => {}` — a letter typed here was lost silently.
    #[test]
    fn slash_starts_typing_and_letters_filter_not_move() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        ui.modal = Some(Modal::HostPicker(HostPickerState {
            target: crate::ui::PickerTarget::Arm(arm_form()),
            hosts: vec!["kkk".into(), "local".into(), "remote-1".into()],
            cursor: 0, // "kkk"
            query: crate::text_editor::TextEditor::new("", true),
            typing: false,
            win: 0,
        }));
        press(&mut ui, KeyCode::Char('/'));
        {
            let Some(Modal::HostPicker(p)) = &ui.modal else {
                panic!("the picker stays, got {:?}", ui.modal)
            };
            assert!(p.typing, "`/` opens the filter");
        }
        press(&mut ui, KeyCode::Char('l'));
        press(&mut ui, KeyCode::Char('o'));
        let Some(Modal::HostPicker(p)) = &ui.modal else {
            panic!("the picker stays, got {:?}", ui.modal)
        };
        assert_eq!(p.query.as_str(), "lo", "the letters feed the editor");
        assert!(p.typing, "still typing");
        let shown_idx = shown(&p.hosts, p.query.as_str());
        assert_eq!(shown_idx, vec![1], "only `local` matches");
        assert_eq!(p.cursor, 1, "the cursor reseated onto the shown row");
        // `j` while typing is a LETTER in the query, never a move.
        press(&mut ui, KeyCode::Char('j'));
        let Some(Modal::HostPicker(p)) = &ui.modal else {
            panic!("the picker stays, got {:?}", ui.modal)
        };
        assert_eq!(p.query.as_str(), "loj", "j fed the editor, not the walk");
        assert!(
            matches!(ui.modal, Some(Modal::HostPicker(_))),
            "no move, no form — the picker stays"
        );
    }

    /// ⏎ while typing APPLIES the filter (caret leaves, query kept) and
    /// never picks a host from the filter line (the 794 rule) — the
    /// picker stays open, the form does NOT come back.
    #[test]
    fn enter_applies_the_filter_and_never_picks_from_the_filter_line() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        ui.modal = Some(Modal::HostPicker(HostPickerState {
            target: crate::ui::PickerTarget::Arm(arm_form()),
            hosts: vec!["kkk".into(), "local".into()],
            cursor: 0,
            query: crate::text_editor::TextEditor::new("local", true),
            typing: true,
            win: 0,
        }));
        press(&mut ui, KeyCode::Enter);
        let Some(Modal::HostPicker(p)) = &ui.modal else {
            panic!("the picker stays, got {:?}", ui.modal)
        };
        assert!(!p.typing, "the caret left the filter");
        assert_eq!(p.query.as_str(), "local", "the filter is kept");
        assert_eq!(
            p.target.current(),
            "",
            "Enter on the filter line fills nothing"
        );
    }

    /// After the filter is applied, ⏎ picks the SHOWN row — the full
    /// list's row 0 stays untouched even though the cursor sits on a
    /// filtered list whose first visible row is not list row 0.
    #[test]
    fn picking_after_apply_takes_the_shown_row() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        ui.modal = Some(Modal::HostPicker(HostPickerState {
            target: crate::ui::PickerTarget::Arm(arm_form()),
            hosts: vec!["kkk".into(), "local".into(), "remote-1".into()],
            cursor: 1,
            query: crate::text_editor::TextEditor::new("local", true), // shown = [1]
            typing: false,
            win: 0,
        }));
        press(&mut ui, KeyCode::Enter);
        let Some(Modal::ArmForm(f)) = &ui.modal else {
            panic!("the form must come back, got {:?}", ui.modal)
        };
        assert_eq!(f.dst.trim(), "local", "the SHOWN row was picked");
        assert_eq!(f.field, 1, "the focus stays on the dst row");
    }

    /// Esc closes the picker ALWAYS — mid-typing too — and the VISIBLE
    /// arm form comes back (the invisible-modal invariant).
    #[test]
    fn esc_mid_typing_returns_to_the_arm_form() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        ui.modal = Some(Modal::HostPicker(HostPickerState {
            target: crate::ui::PickerTarget::Arm(arm_form()),
            hosts: vec!["local".into()],
            cursor: 0,
            query: crate::text_editor::TextEditor::new("lo", true),
            typing: true,
            win: 0,
        }));
        press(&mut ui, KeyCode::Esc);
        assert!(
            matches!(ui.modal, Some(Modal::ArmForm(_))),
            "esc mid-typing returns to the form, got {:?}",
            ui.modal
        );
    }

    /// The render speaks the filter honestly: the filter line carries the
    /// caret while typing and the honest `N of M` against the FULL list;
    /// a query matching nothing says so in words and draws no host rows.
    #[test]
    fn render_speaks_the_filter_honestly() {
        let state = |query: &str, typing: bool| HostPickerState {
            target: crate::ui::PickerTarget::Arm(arm_form()),
            hosts: vec!["kkk".into(), "local".into(), "remote-1".into()],
            cursor: 1,
            query: crate::text_editor::TextEditor::new(query, true),
            typing,
            win: 0,
        };
        // Typing: caret glyph on the filter line, honest counter.
        let (_t, rows) = picker_rows(&state("lo", true), HOSTS_VISIBLE);
        let filter = rows[1].to_string();
        assert!(filter.contains("filter ▏ "), "the filter line: {filter}");
        assert!(
            filter.contains('▕'),
            "the caret rides while typing: {filter}"
        );
        assert!(filter.contains("1 of 3"), "honest counter: {filter}");
        let host_row = rows[2].to_string();
        assert!(
            host_row.contains("local"),
            "the shown row rides: {host_row}"
        );
        // Applied: no caret claims the line, the counter stays.
        let (_t, rows) = picker_rows(&state("lo", false), HOSTS_VISIBLE);
        let filter = rows[1].to_string();
        assert!(!filter.contains('▕'), "an applied filter claims no caret");
        assert!(filter.contains("1 of 3"), "the counter stays: {filter}");
        // Idle on an empty query: the hint, no counter pretending.
        let (_t, rows) = picker_rows(&state("", false), HOSTS_VISIBLE);
        let filter = rows[1].to_string();
        assert!(filter.contains("( / filters )"), "the idle hint: {filter}");
        // Nothing matches: words, not rows (the 153 honesty class).
        let (_t, rows) = picker_rows(&state("zzz", false), HOSTS_VISIBLE);
        let joined: Vec<String> = rows.iter().map(|l| l.to_string()).collect();
        assert!(
            joined.iter().any(|l| l.contains("(no hosts match")),
            "honest empty: {joined:?}"
        );
        assert!(
            !joined.iter().any(|l| l.contains("local")),
            "no host rows under an empty shown set: {joined:?}"
        );
    }

    /// The title speaks the typing state, not the idle verbs (the 841
    /// grammar — the journal's typed footer): under the caret
    /// pick/move/page are DEAD (they gate on `!typing`); the words name
    /// what acts NOW and the idle words return when the caret leaves.
    #[test]
    fn the_title_speaks_the_typing_state_not_the_idle_verbs() {
        let state = |query: &str, typing: bool| HostPickerState {
            target: crate::ui::PickerTarget::Arm(arm_form()),
            hosts: vec!["kkk".into(), "local".into(), "remote-1".into()],
            cursor: 1,
            query: crate::text_editor::TextEditor::new(query, true),
            typing,
            win: 0,
        };
        let (_, rows) = picker_rows(&state("", true), HOSTS_VISIBLE);
        let title = rows[0].to_string();
        assert!(
            title.contains("letters filter · ←/→ caret · ⏎ keep"),
            "the typing words: {title}"
        );
        for dead in ["⏎ pick", "j/k move", "PgUp/PgDn page"] {
            assert!(!title.contains(dead), "idle verb under the caret: {title}");
        }
        let (_, rows) = picker_rows(&state("", false), HOSTS_VISIBLE);
        let title = rows[0].to_string();
        assert!(
            title.contains("⏎ pick") && title.contains("j/k move"),
            "the idle words survive the caret's leave: {title}"
        );
    }

    /// The ends dictionary (the dialogs pattern): the letters are otherwise
    /// dead here, so g/G walk the shown ends like dialogs' own pair — the
    /// footer names them, and under an applied filter the ends are the
    /// SHOWN ends. The other letters stay dead (no letter-jump here), and
    /// under the caret g/G feed the filter like every other letter.
    #[test]
    fn g_and_g_walk_the_shown_ends_like_dialogs() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        // Unfiltered: g is the head, G is the tail.
        press_key(&mut ui, host_state(fleet(5), 2), KeyCode::Char('g'));
        let Some(Modal::HostPicker(p)) = &ui.modal else {
            panic!("the picker stays, got {:?}", ui.modal)
        };
        assert_eq!(p.cursor, 0, "g is the head");
        press_key(&mut ui, host_state(fleet(5), 2), KeyCode::Char('G'));
        let Some(Modal::HostPicker(p)) = &ui.modal else {
            panic!("the picker stays, got {:?}", ui.modal)
        };
        assert_eq!(p.cursor, 4, "G is the tail");
        // Under an applied filter the ends are the SHOWN ends: "a" shows
        // alpha, gamma, delta, omega (full-list ranks 0, 2, 3, 4). The
        // cursor sits on alpha (rank 0); G lands on the shown tail — omega
        // (rank 4) — never on a hidden row, and never nowhere (red on the
        // old code: G was a dead letter and the cursor stayed on alpha).
        let filtered = |cursor| {
            let mut st = host_state(
                ["alpha", "beta", "gamma", "delta", "omega"]
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect(),
                cursor,
            );
            st.query = crate::text_editor::TextEditor::new("a", true);
            st
        };
        press_key(&mut ui, filtered(0), KeyCode::Char('G'));
        let Some(Modal::HostPicker(p)) = &ui.modal else {
            panic!("the picker stays, got {:?}", ui.modal)
        };
        assert_eq!(
            p.cursor, 4,
            "G is the tail of the SHOWN set (omega, not a hidden row)"
        );
        press_key(&mut ui, filtered(4), KeyCode::Char('g'));
        let Some(Modal::HostPicker(p)) = &ui.modal else {
            panic!("the picker stays, got {:?}", ui.modal)
        };
        assert_eq!(p.cursor, 0, "g is the head of the SHOWN set (alpha)");
        // The other letters stay dead — no letter-jump here (the dialogs
        // grammar): idle 'x' keeps the cursor where it was.
        press_key(&mut ui, host_state(fleet(5), 2), KeyCode::Char('x'));
        let Some(Modal::HostPicker(p)) = &ui.modal else {
            panic!("the picker stays, got {:?}", ui.modal)
        };
        assert_eq!(p.cursor, 2, "a dead letter never moves the cursor");
        // Under the caret g/G feed the filter like every letter (the 795
        // family): the ends verbs gate on !typing. "g" matches gamma — the
        // cursor stays on the row it named (the shown set still holds it).
        let mut typing = host_state(
            ["alpha", "beta", "gamma", "delta", "omega"]
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
            2,
        );
        typing.typing = true;
        press_key(&mut ui, typing, KeyCode::Char('g'));
        let Some(Modal::HostPicker(p)) = &ui.modal else {
            panic!("the picker stays, got {:?}", ui.modal)
        };
        assert_eq!(p.query.as_str(), "g", "the caret's g types, never jumps");
        assert!(p.typing, "the edit keeps the caret");
        assert_eq!(p.cursor, 2, "the cursor never moves while typing");
        // And the footer names the pair (the 841 rule — the word rides).
        let (_, rows) = picker_rows(&host_state(fleet(5), 0), HOSTS_VISIBLE);
        let title = rows[0].to_string();
        assert!(
            title.contains("g/G ends"),
            "the footer advertises the ends pair: {title}"
        );
    }

    // --- wave 810: the open picker follows the fleet (the 802 class) ----

    /// A host that JOINS lands in the still-open picker and the cursor
    /// rides its host's NAME: a join above it must not move the
    /// selection onto a stranger (the 802 rule).
    #[test]
    fn a_joining_host_lands_and_the_cursor_rides_its_name() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let kkk = agent("k1", "kkk", true);
        let local = agent("l1", "local", true);
        ui.modal = Some(Modal::HostPicker(HostPickerState {
            target: crate::ui::PickerTarget::Arm(arm_form()),
            hosts: crate::src_picker::src_hosts(&[kkk.clone(), local.clone()]),
            cursor: 1, // "local"
            query: crate::text_editor::TextEditor::new("", true),
            typing: false,
            win: 0,
        }));
        // "aaa" sorts ABOVE the cursor's host — a row cursor would land
        // the selection on the stranger.
        let aaa = agent("a1", "aaa", true);
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![aaa, kkk.clone(), local.clone()];
        }
        let live = ui.board.blocking_read().agents.clone();
        let Some(Modal::HostPicker(mut p)) = ui.modal.take() else {
            panic!("the picker stays open")
        };
        crate::host_picker::refresh(&live, &mut p.hosts, &mut p.cursor);
        assert_eq!(
            p.hosts,
            vec!["aaa", "kkk", "local"],
            "the joined host landed in the open picker"
        );
        assert_eq!(p.cursor, 2, "the cursor rode `local` past the join");
        assert_eq!(p.hosts[p.cursor], "local");
    }

    /// A host that LEFT stops lying on the list; the cursor riding the
    /// leaver falls back to its clamped place (never out of bounds).
    #[test]
    fn a_leaving_host_stops_lying_and_the_cursor_follows() {
        let kkk = agent("k1", "kkk", true);
        let local = agent("l1", "local", true);
        // The cursor rides a SURVIVOR: it follows the survivor's new row.
        let mut p = HostPickerState {
            target: crate::ui::PickerTarget::Arm(arm_form()),
            hosts: vec!["kkk".into(), "local".into()],
            cursor: 1, // "local"
            query: crate::text_editor::TextEditor::new("", true),
            typing: false,
            win: 0,
        };
        crate::host_picker::refresh(std::slice::from_ref(&kkk), &mut p.hosts, &mut p.cursor);
        assert_eq!(p.hosts, vec!["kkk"], "the leaver is gone");
        assert_eq!(p.cursor, 0, "the cursor followed its host to the new row");
        // The cursor rides the LEAVER itself: clamped in bounds.
        let mut p = HostPickerState {
            target: crate::ui::PickerTarget::Arm(arm_form()),
            hosts: vec!["kkk".into(), "local".into()],
            cursor: 0, // "kkk" — about to leave
            query: crate::text_editor::TextEditor::new("", true),
            typing: false,
            win: 0,
        };
        crate::host_picker::refresh(std::slice::from_ref(&local), &mut p.hosts, &mut p.cursor);
        assert_eq!(p.hosts, vec!["local"]);
        assert_eq!(p.cursor, 0, "the clamped fall-back stays in bounds");
        // An EMPTY command-capable roster is the honest truth, not a crash.
        crate::host_picker::refresh(&[], &mut p.hosts, &mut p.cursor);
        assert!(p.hosts.is_empty(), "the honest empty roster lands");
        assert_eq!(p.cursor, 0);
        let (_t, rows) = picker_rows(&p, HOSTS_VISIBLE);
        let joined: Vec<String> = rows.iter().map(|l| l.to_string()).collect();
        assert!(
            joined
                .iter()
                .any(|l| l.contains("(no command-capable hosts)")),
            "the empty roster speaks in words: {joined:?}"
        );
    }

    /// No news touches nothing: the same roster (every frame, the hot
    /// path) leaves the cursor, the list and the typing state alone.
    #[test]
    fn no_news_touches_nothing() {
        let kkk = agent("k1", "kkk", true);
        let local = agent("l1", "local", true);
        let mut p = HostPickerState {
            target: crate::ui::PickerTarget::Arm(arm_form()),
            hosts: vec!["kkk".into(), "local".into()],
            cursor: 1,
            query: crate::text_editor::TextEditor::new("loc", true),
            typing: true,
            win: 0,
        };
        crate::host_picker::refresh(&[kkk.clone(), local.clone()], &mut p.hosts, &mut p.cursor);
        assert_eq!(p.hosts, vec!["kkk", "local"], "the list untouched");
        assert_eq!(p.cursor, 1, "the cursor untouched");
        assert!(p.typing && p.query.as_str() == "loc", "typing untouched");
    }

    // --- wave 864: the refusal mouth keeps the form (the clone guard) ----

    /// `p` on the dst row over a fleet with NO command-capable peer speaks
    /// words AND every typed row survives. `handle_key` routes a CLONE of
    /// the modal, so the `mem::take`n editors live in the discarded clone
    /// and the real form is untouched — a refactor to a `&mut` dispatch
    /// would wipe the form, and this pin is what catches it.
    #[test]
    fn p_on_dst_over_a_send_only_fleet_speaks_and_keeps_the_form() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![agent("d1", "drover", false)]; // send-only only
        }
        let board = ui.board.blocking_read().clone();
        let mut form = arm_form();
        form.field = 1;
        form.name = crate::text_editor::TextEditor::new("w864keep", true);
        form.prompt = crate::text_editor::TextEditor::new("say ok", true);
        ui.modal = Some(Modal::ArmForm(form));
        crate::ui::handle_key(&mut ui, &board, ctrl_key(KeyCode::Char('p'))).unwrap();
        let Some(Modal::ArmForm(f)) = &ui.modal else {
            panic!("the form stays, got {:?}", ui.modal)
        };
        assert_eq!(
            f.name.trim(),
            "w864keep",
            "the typed name survives the refusal"
        );
        assert_eq!(f.prompt.trim(), "say ok", "the typed prompt survives");
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("no command-capable hosts")),
            "the refusal speaks: {:?}",
            ui.toasts.last().map(|t| t.text())
        );
    }

    /// The src mouth under the same dead fleet: the same words (the src
    /// row's own suffix — "type agent:task"), the same kept form.
    #[test]
    fn p_on_src_over_a_send_only_fleet_speaks_and_keeps_the_form() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![agent("d1", "drover", false)]; // send-only only
        }
        let board = ui.board.blocking_read().clone();
        let mut form = arm_form();
        form.field = 8;
        form.name = crate::text_editor::TextEditor::new("w864keep", true);
        form.src = crate::text_editor::TextEditor::new("kkk:t1", true);
        ui.modal = Some(Modal::ArmForm(form));
        crate::ui::handle_key(&mut ui, &board, ctrl_key(KeyCode::Char('p'))).unwrap();
        let Some(Modal::ArmForm(f)) = &ui.modal else {
            panic!("the form stays, got {:?}", ui.modal)
        };
        assert_eq!(f.name.trim(), "w864keep", "the typed name survives");
        assert_eq!(f.src.trim(), "kkk:t1", "the typed src survives the refusal");
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("no command-capable hosts")),
            "the refusal speaks: {:?}",
            ui.toasts.last().map(|t| t.text())
        );
    }

    // --- wave 869 (BACKLOG #40, the 868 contract): the window follows ---
    // --- the POPUP's fact, not the HOSTS_VISIBLE const.                ---

    fn fleet(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("host-{i:02}")).collect()
    }

    fn host_state(hosts: Vec<String>, cursor: usize) -> HostPickerState {
        HostPickerState {
            target: crate::ui::PickerTarget::Arm(arm_form()),
            hosts,
            cursor,
            query: crate::text_editor::TextEditor::new("", true),
            typing: false,
            win: 0,
        }
    }

    #[test]
    fn budget_keeps_the_const_at_the_standard_geometry_and_shrinks_low() {
        // 150×44: the popup fits whole — the const page everyone knows.
        assert_eq!(rows_budget(44, 150), HOSTS_VISIBLE);
        // 60×16: the popup clamps AND the ~106-char header wraps — the
        // honest budget is a fraction of the const, never 0.
        let short = rows_budget(16, 60);
        assert!(short < HOSTS_VISIBLE, "60×16 shrinks: {short}");
        assert!(short >= 1);
        assert_eq!(rows_budget(6, 40), 1, "one row is the floor");
    }

    #[test]
    fn the_page_rides_the_painted_window_not_the_const() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        // The renderer painted a 3-row window (a short terminal's fact):
        // one PgDn moves the cursor by 3, not by the const 14.
        let mut painted = host_state(fleet(40), 0);
        painted.win = 3;
        press_key(&mut ui, painted, KeyCode::PageDown);
        {
            let Some(Modal::HostPicker(p)) = &ui.modal else {
                panic!("the picker stays, got {:?}", ui.modal)
            };
            assert_eq!(p.cursor, 3, "one page = what the popup paints");
            assert_eq!(p.win, 3, "the painted window survives the key");
        }
        // Unpainted (win = 0, a fresh open before the first frame): the
        // const applies.
        press_key(&mut ui, host_state(fleet(40), 0), KeyCode::PageDown);
        let Some(Modal::HostPicker(p)) = &ui.modal else {
            panic!("the picker stays, got {:?}", ui.modal)
        };
        assert_eq!(p.cursor, HOSTS_VISIBLE, "unpainted → the const page");
        assert_eq!(p.win, 0, "no paint, no fact");
    }

    fn press_key(ui: &mut Ui, p: HostPickerState, c: KeyCode) {
        ui.modal = Some(Modal::HostPicker(p));
        if let Some(Modal::HostPicker(p)) = ui.modal.take() {
            picker_key(ui, p, &key(c)).unwrap();
        }
    }

    #[test]
    fn picker_rows_paint_exactly_the_budget_and_the_tail_is_honest() {
        let hosts = fleet(40);
        let host_rows = |rows: &[Line<'static>]| -> Vec<String> {
            rows.iter()
                .map(|l| l.to_string())
                .filter(|l| l.contains("host-"))
                .collect()
        };
        // A short terminal's budget: 4 host rows painted, the tail names
        // what the window covers.
        let (_, rows) = picker_rows(&host_state(hosts.clone(), 0), 4);
        let painted = host_rows(&rows);
        assert_eq!(painted.len(), 4, "the window IS the budget: {painted:?}");
        let tail = rows
            .iter()
            .map(|l| l.to_string())
            .find(|l| l.contains("…"))
            .expect("a tail");
        assert!(
            tail.contains("4 of 40"),
            "the tail counts the window: {tail}"
        );
        // The const budget: 14 rows, the familiar standard paint.
        let (_, rows) = picker_rows(&host_state(hosts, 0), HOSTS_VISIBLE);
        assert_eq!(
            host_rows(&rows).len(),
            HOSTS_VISIBLE,
            "the const keeps the standard"
        );
    }

    // --- the send target (wave 953): the letter's to row sees the fleet ---

    fn send_target() -> crate::ui::PickerTarget {
        crate::ui::PickerTarget::Send {
            to: crate::text_editor::TextEditor::new("", true),
            topic: crate::text_editor::TextEditor::from("status"),
            payload: crate::text_editor::TextEditor::from("say hi"),
            inbox_return: None,
        }
    }

    /// ⏎ fills the LETTER's to row: the picked receiver rides `to` (the
    /// family prefill), the caret stays on the to row, and the carried
    /// topic and payload survive — the letter continues where it was.
    #[test]
    fn the_send_target_picks_into_the_to_row_and_the_letter_survives() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        ui.modal = Some(Modal::HostPicker(HostPickerState {
            target: send_target(),
            hosts: vec!["kkk".into(), "local".into()],
            cursor: 1, // "local"
            query: crate::text_editor::TextEditor::new("", true),
            typing: false,
            win: 0,
        }));
        press(&mut ui, KeyCode::Enter);
        let Some(Modal::SendForm {
            field,
            to,
            topic,
            payload,
            ..
        }) = &ui.modal
        else {
            panic!("the letter form must come back, got {:?}", ui.modal)
        };
        assert_eq!(to.trim(), "local", "the picked receiver rides to");
        assert_eq!(*field, 0, "the caret stays on the to row");
        assert_eq!(topic.as_str(), "status", "the carried topic survives");
        assert_eq!(payload.as_str(), "say hi", "the carried payload survives");
    }

    /// Esc returns the VISIBLE letter form — typed fields ride unchanged
    /// (the key_close contract: the picker can never eat keys).
    #[test]
    fn esc_from_the_send_target_returns_the_letter_form_whole() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        ui.modal = Some(Modal::HostPicker(HostPickerState {
            target: crate::ui::PickerTarget::Send {
                to: crate::text_editor::TextEditor::from("typo-id"),
                topic: crate::text_editor::TextEditor::from("status"),
                payload: crate::text_editor::TextEditor::from("say hi"),
                inbox_return: None,
            },
            hosts: vec!["kkk".into()],
            cursor: 0,
            query: crate::text_editor::TextEditor::new("", true),
            typing: false,
            win: 0,
        }));
        press(&mut ui, KeyCode::Esc);
        let Some(Modal::SendForm {
            to, topic, payload, ..
        }) = &ui.modal
        else {
            panic!("the form must come back, got {:?}", ui.modal)
        };
        assert_eq!(to.as_str(), "typo-id", "the typed receiver rides");
        assert_eq!(topic.as_str(), "status", "the carried topic survives");
        assert_eq!(payload.as_str(), "say hi", "the carried payload survives");
    }

    /// The ✓ marker reads the TARGET's own editor — dst for the arm, `to`
    /// for the letter (the 807 render rule on both rows).
    #[test]
    fn the_mark_reads_the_targets_own_editor() {
        let arm = crate::ui::PickerTarget::Arm(arm_form());
        assert_eq!(arm.current(), "", "an empty dst marks nothing");
        let send = send_target();
        assert_eq!(send.current(), "", "an empty to marks nothing");
        assert_eq!(
            crate::ui::PickerTarget::Send {
                to: crate::text_editor::TextEditor::from("local"),
                topic: crate::text_editor::TextEditor::from(""),
                payload: crate::text_editor::TextEditor::from(""),
                inbox_return: None,
            }
            .current(),
            "local"
        );
    }

    /// The title names the row the picker fills: `pick the receiver` on
    /// the letter (the arm's `pick the dst host` word stays byte-stable —
    /// the live frame of 953 found the letter wearing the dst word).
    #[test]
    fn the_title_names_the_row_the_picker_fills() {
        assert_eq!(send_target().title(), " pick the receiver ");
        assert_eq!(
            crate::ui::PickerTarget::Arm(arm_form()).title(),
            " pick the dst host "
        );
    }

    /// `p` on the send form's to row opens the picker through the form's
    /// own key path; on the topic row `p` TYPED (the field owns the
    /// letter 'p' — the verb lives on its row only, the 890 rule).
    #[test]
    /// Wave 1415 (the 807 trade's correction): ctrl+p opens the receiver
    /// picker; plain `p` is a LETTER on every row of the mail form — the
    /// old steal made a receiver named `peach` untypable (the first `p`
    /// opened the picker, the name dropped, Enter picked the stale
    /// highlight — a silent wrong recipient).
    fn ctrl_p_opens_the_receiver_picker_and_plain_p_types_on_the_to_row() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![agent("l1", "local", true)];
        }
        // Plain `p` on the to-row: the letter lands (the trap killed).
        ui.modal = Some(Modal::SendForm {
            field: 0,
            to: crate::text_editor::TextEditor::new("", true),
            topic: crate::text_editor::TextEditor::new("", true),
            payload: crate::text_editor::TextEditor::new("", true),
            inbox_return: None,
        });
        if let Some(Modal::SendForm {
            field,
            to,
            topic,
            payload,
            inbox_return,
        }) = ui.modal.take()
        {
            crate::forms::send_form_key(
                &mut ui,
                field,
                to,
                topic,
                payload,
                inbox_return,
                &key(KeyCode::Char('p')),
            )
            .unwrap();
        }
        let Some(Modal::SendForm { to, .. }) = &ui.modal else {
            panic!("the form stays, got {:?}", ui.modal)
        };
        assert_eq!(to.as_str(), "p", "the letter 'p' types on the to row");
        assert!(
            !matches!(ui.modal, Some(Modal::HostPicker(_))),
            "no picker opens on a typed letter"
        );
        // The prefill case: typing replaces (the replace_on_type law
        // holds on the to-row too — the old world stole the first `p`).
        if let Some(Modal::SendForm {
            field,
            to,
            topic,
            payload,
            inbox_return,
        }) = ui.modal.take()
        {
            crate::forms::send_form_key(
                &mut ui,
                field,
                to,
                topic,
                payload,
                inbox_return,
                &key(KeyCode::Char('e')),
            )
            .unwrap();
        }
        let Some(Modal::SendForm { to, .. }) = &ui.modal else {
            panic!("the form stays, got {:?}", ui.modal)
        };
        assert_eq!(to.as_str(), "pe", "the name grows: {to:?}");
        // ctrl+p on the to-row: the picker opens over the live editors.
        if let Some(Modal::SendForm {
            field,
            to,
            topic,
            payload,
            inbox_return,
        }) = ui.modal.take()
        {
            crate::forms::send_form_key(
                &mut ui,
                field,
                to,
                topic,
                payload,
                inbox_return,
                &ctrl_key(KeyCode::Char('p')),
            )
            .unwrap();
        }
        let Some(Modal::HostPicker(p)) = &ui.modal else {
            panic!("the picker opens, got {:?}", ui.modal)
        };
        assert_eq!(p.hosts, vec!["local".to_string()], "the roster's receivers");
        // The topic row: `p` is a letter there too.
        ui.modal = Some(Modal::SendForm {
            field: 1,
            to: crate::text_editor::TextEditor::from("kkk"),
            topic: crate::text_editor::TextEditor::new("", true),
            payload: crate::text_editor::TextEditor::new("", true),
            inbox_return: None,
        });
        if let Some(Modal::SendForm {
            field,
            to,
            topic,
            payload,
            inbox_return,
        }) = ui.modal.take()
        {
            crate::forms::send_form_key(
                &mut ui,
                field,
                to,
                topic,
                payload,
                inbox_return,
                &key(KeyCode::Char('p')),
            )
            .unwrap();
        }
        let Some(Modal::SendForm { topic, .. }) = &ui.modal else {
            panic!("the form stays, got {:?}", ui.modal)
        };
        assert_eq!(topic.as_str(), "p", "the letter 'p' types on the topic row");
    }

    /// A roster with no receiver refuses the letter pick honestly and
    /// keeps the FORM (the 864 guard on the send target): no modal that
    /// can't mean anything, the words lead by the hand.
    #[test]
    fn an_empty_roster_refuses_the_letter_pick_and_keeps_the_form() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        {
            let mut b = ui.board.blocking_write();
            b.agents = vec![agent("d1", "drover", false)]; // send-only only
        }
        ui.modal = Some(Modal::SendForm {
            field: 0,
            to: crate::text_editor::TextEditor::new("", true),
            topic: crate::text_editor::TextEditor::new("", true),
            payload: crate::text_editor::TextEditor::new("", true),
            inbox_return: None,
        });
        if let Some(Modal::SendForm {
            field,
            to,
            topic,
            payload,
            inbox_return,
        }) = ui.modal.take()
        {
            crate::forms::send_form_key(
                &mut ui,
                field,
                to,
                topic,
                payload,
                inbox_return,
                &ctrl_key(KeyCode::Char('p')),
            )
            .unwrap();
        }
        let Some(Modal::SendForm { to, .. }) = &ui.modal else {
            panic!("the form stays, got {:?}", ui.modal)
        };
        assert!(to.as_str().is_empty(), "nothing was picked");
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("type the receiver in the to row")),
            "the honest words: {:?}",
            ui.toasts.iter().map(|t| t.text()).collect::<Vec<_>>()
        );
    }
}
