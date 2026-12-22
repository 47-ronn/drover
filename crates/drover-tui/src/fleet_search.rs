//! The fleet history search's pure layer (wave 786): one query, every
//! drivable host's own BM25 index. The per-host `/` speaks to ONE host —
//! the dialogs live on the hosts and an operator does not remember which
//! machine holds the conversation. This module merges the per-host answers
//! honestly: rows are grouped BY HOST in roster order (a BM25 score belongs
//! to its host's index and is never compared across hosts), and a failed
//! host becomes a note — never a silent drop.

use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};

use crate::ui::{shorten, PAL};

/// One merged hit: the host that answered it plus the hit itself. The host
/// rides ON the row — a fleet result names where the dialog lives, and the
/// cited-context ask goes to THAT host.
#[derive(Clone, Debug)]
pub(crate) struct FleetRow {
    pub(crate) agent: String,
    pub(crate) hit: drover_core::remote_agents_shared::SessionSearchHit,
}

/// Merge per-host answers into (rows, notes). The caller passes the pieces
/// in roster order (the ask order); a host that answered keeps its hits'
/// own rank, a host that failed speaks one note line.
pub(crate) fn fleet_merge(
    pieces: &[(
        String,
        Result<Vec<drover_core::remote_agents_shared::SessionSearchHit>, String>,
    )],
) -> (Vec<FleetRow>, Vec<String>) {
    let mut rows = Vec::new();
    let mut notes = Vec::new();
    for (agent, outcome) in pieces {
        match outcome {
            Ok(hits) => rows.extend(hits.iter().map(|h| FleetRow {
                agent: agent.clone(),
                hit: h.clone(),
            })),
            Err(e) => notes.push(format!("{agent}: {e}")),
        }
    }
    (rows, notes)
}

/// How many hit rows the fleet window shows — the per-host list's page
/// (`transcript::hits_rows` windows by the same number, one PgUp/PgDn step).
pub(crate) const FLEET_HITS_VISIBLE: usize = crate::transcript::HITS_VISIBLE;

/// The painted fleet hit-row's width (host 9 + provider 9 + title 18 +
/// role 8 + snippet 30) — keep in sync with `fleet_hits_rows`.
pub(crate) const FLEET_ROW_W: usize = 74;

/// The fleet hint header's width (" fleet hits — j/k move · PgUp/PgDn
/// page · g/G ends · ⏎ context · o screen · esc close ") — the fleet's
/// OWN chrome, wider than the shared per-host header (wave 1033: the
/// budget wraps the header the popup really paints, not a shared const).
pub(crate) const FLEET_HEADER_W: usize = 86;

/// The fleet hits budget (the 868/869 contract): the shared core with the
/// fleet's own row width and the failed hosts' notes as honest extra
/// chrome (each note wraps at the popup's inner width like any row).
pub(crate) fn fleet_hits_budget(
    area_h: u16,
    area_w: u16,
    total: usize,
    notes: &[String],
    ceil: usize,
    wait: bool,
) -> usize {
    // The popup's inner width, the same math the shared core uses — the
    // notes wrap at it too.
    let aw = usize::from(area_w);
    let elastic = (aw * 60 / 100).max(6);
    let header_w = crate::transcript::HITS_HEADER_W.max(FLEET_HEADER_W);
    let content = (FLEET_ROW_W.max(header_w) + 2).min(aw);
    let iw = elastic.max(content).saturating_sub(2).max(1);
    let extra: usize = notes
        .iter()
        .map(|n| (unicode_width::UnicodeWidthStr::width(n.as_str()) + 3).div_ceil(iw))
        .sum::<usize>()
        + usize::from(wait); // the fetching word's row (wave 1315)
    crate::transcript::hits_core_budget(area_h, area_w, total, header_w, FLEET_ROW_W, extra, ceil)
}

/// The fleet hits' rows: the hint header, the windowed host-tagged rows
/// (the host in the label column, then provider/title/\[role\]/snippet like
/// the per-host list), the `… N of M` tail, and the failed hosts' notes.
/// `window` is the painted fact (`transcript::window_fact` with the
/// notes' own count as the extra chrome — the 868/869 contract); the
/// const stays the ceiling on roomy terminals.
pub(crate) fn fleet_hits_rows(
    rows: &[FleetRow],
    cursor: usize,
    notes: &[String],
    window: usize,
    cited: Option<&(String, String, u32)>,
) -> (&'static str, Vec<Line<'static>>) {
    // The fetching word (wave 1315, the fleet door of the cited jump):
    // only while THIS view's cursor row's transcript is on the wire.
    let waiting = cited.is_some_and(|(a, s, q)| {
        *a == rows.get(cursor).map(|r| r.agent.as_str()).unwrap_or("")
            && rows
                .get(cursor)
                .is_some_and(|r| r.hit.session_id == *s && r.hit.seq == *q)
    });
    let height = window.min(rows.len());
    let start = cursor.saturating_sub(height / 2);
    let mut lines: Vec<Line> = vec![Line::from(Span::styled(
        " fleet hits — j/k move · PgUp/PgDn page · g/G ends · ⏎ context · o screen · esc close ",
        Style::new().fg(PAL.subtext),
    ))];
    if waiting {
        lines.push(Line::from(Span::styled(
            "fetching the transcript · the view replaces this list",
            Style::new().fg(PAL.accent),
        )));
    }
    for (i, r) in rows.iter().enumerate().skip(start).take(height) {
        let sel = i == cursor;
        let style = if sel {
            Style::new().fg(PAL.accent).bold()
        } else {
            Style::new().fg(PAL.text)
        };
        lines.push(Line::from(vec![
            Span::styled(
                format!("{:<9}", shorten(&r.agent, 9)),
                Style::new().fg(PAL.subtext),
            ),
            Span::styled(
                format!("{:<9}", r.hit.provider),
                Style::new().fg(PAL.subtext),
            ),
            Span::styled(
                shorten(crate::dialogs::display_title(&r.hit.title), 18),
                Style::new().fg(PAL.subtext),
            ),
            Span::styled(
                format!("  [{}] ", r.hit.role),
                Style::new().fg(if r.hit.role == "user" {
                    PAL.peach
                } else {
                    PAL.accent
                }),
            ),
            Span::styled(shorten(&r.hit.snippet, 30), style),
        ]));
    }
    if rows.len() > height {
        // The tail counts what the window actually covers — clamped to the
        // list (the wave-153 honesty class, as in the per-host list).
        let seen = (start + height).min(rows.len());
        lines.push(Line::from(Span::styled(
            format!("… {seen} of {}", rows.len()),
            Style::new().fg(PAL.subtext),
        )));
    }
    for n in notes {
        lines.push(Line::from(Span::styled(
            format!("⚠ {n}"),
            Style::new().fg(PAL.peach),
        )));
    }
    (" fleet history search ", lines)
}

/// The cited-context rows around one fleet hit: names the HOST in the
/// header (the context lives on that machine), then the messages like the
/// per-host view.
pub(crate) fn fleet_view_rows(
    row: &FleetRow,
    messages: &[drover_core::remote_agents_shared::SessionMessage],
) -> Vec<Line<'static>> {
    let h = &row.hit;
    let mut lines: Vec<Line> = vec![
        Line::from(vec![
            Span::styled("context of ", Style::new().fg(PAL.subtext)),
            Span::styled(
                shorten(crate::dialogs::display_title(&h.title), 40),
                Style::new().fg(PAL.text),
            ),
            Span::styled(format!(" · on {}", row.agent), Style::new().fg(PAL.subtext)),
        ]),
        Line::from(Span::styled(
            format!("{} · message {} of this session", h.provider, h.seq),
            Style::new().fg(PAL.subtext),
        )),
        Line::from(""),
    ];
    for m in messages {
        let role_style = match m.role.as_str() {
            "user" => Style::new().fg(PAL.peach),
            "assistant" => Style::new().fg(PAL.accent),
            _ => Style::new().fg(PAL.subtext),
        };
        lines.push(Line::from(Span::styled(
            format!("{} ▸", m.role),
            role_style,
        )));
        for line in m.text.lines().take(4) {
            lines.push(Line::from(Span::styled(
                format!("  {line}"),
                Style::new().fg(PAL.text),
            )));
        }
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "esc/⏎ back to the fleet hits",
        Style::new().fg(PAL.subtext),
    )));
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use drover_core::remote_agents_shared::SessionSearchHit;

    fn hit(i: usize) -> SessionSearchHit {
        SessionSearchHit {
            provider: "opencode".into(),
            session_id: format!("s{i}"),
            title: format!("dialog {i}"),
            role: "user".into(),
            snippet: format!("match {i}"),
            ts: None,
            seq: i as u32,
            score: 1.0,
            match_count: 1,
            cwd: None,
        }
    }

    #[test]
    fn the_merge_groups_by_host_in_roster_order_and_keeps_per_host_rank() {
        // Two hosts in roster order (a first, b second); each host's hits
        // keep their own rank. Cross-host score resorting never happens: a
        // BM25 score belongs to one host's index.
        let mut h_b = hit(3);
        h_b.score = 99.0; // a higher score on the later host changes nothing
        let pieces = vec![
            ("a".to_string(), Ok(vec![hit(1), hit(2)])),
            ("b".to_string(), Ok(vec![h_b])),
        ];
        let (rows, notes) = fleet_merge(&pieces);
        assert_eq!(notes.len(), 0, "no failures — no notes");
        let hosts: Vec<&str> = rows.iter().map(|r| r.agent.as_str()).collect();
        assert_eq!(hosts, vec!["a", "a", "b"], "roster order wins, not score");
        let seqs: Vec<u32> = rows.iter().map(|r| r.hit.seq).collect();
        assert_eq!(seqs, vec![1, 2, 3], "per-host rank preserved");
    }

    #[test]
    fn a_failed_host_speaks_a_note_and_never_drops_the_others() {
        let pieces = vec![
            (
                "a".to_string(),
                Err("no reply within the bound".to_string()),
            ),
            ("b".to_string(), Ok(vec![hit(7)])),
        ];
        let (rows, notes) = fleet_merge(&pieces);
        assert_eq!(rows.len(), 1, "b's hits survive a's failure");
        assert_eq!(rows[0].agent, "b");
        assert_eq!(notes, vec!["a: no reply within the bound".to_string()]);
    }

    /// The wrap budget counts DISPLAY columns, not chars (the wave-872
    /// discipline): the note's CJK twin has the same char count but twice
    /// the columns — it wraps into more rows and the budget must say so,
    /// or the tail/notes land under the fold (the 870 contract's own
    /// material).
    #[test]
    fn a_wide_glyph_note_counts_its_display_rows() {
        let ascii = "n".repeat(80);
        let wide = "中".repeat(80); // same 80 chars, 160 columns
        let a = fleet_hits_budget(24, 100, 30, &[ascii], 30, false);
        let b = fleet_hits_budget(24, 100, 30, &[wide], 30, false);
        assert!(b < a, "the wide note eats more rows: ascii={a} wide={b}");
    }

    #[test]
    fn the_fleet_hit_rows_carry_the_host_and_the_notes_speak() {
        let pieces = [
            ("a".to_string(), Ok(vec![hit(1)])),
            ("z".to_string(), Err("the host is slow".to_string())),
        ];
        let (rows, notes) = fleet_merge(&pieces);
        let (title, lines) = fleet_hits_rows(&rows, 0, &notes, FLEET_HITS_VISIBLE, None);
        assert_eq!(title, " fleet history search ");
        let text: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
        assert!(
            text.iter().any(|l| l.contains("dialog 1")),
            "the hit is on the list: {text:?}"
        );
        assert!(
            text.iter().any(|l| l.contains("⚠ z: the host is slow")),
            "the failed host speaks in the frame: {text:?}"
        );
    }
}
