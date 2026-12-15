//! The F1 help and the Info modal: the text (it is longer than the
//! popup — it scrolls) and the modal's key/render handling. The P5
//! second slice: a self-contained concern out of the ui.rs monolith.

use crate::ui::Modal;
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::text::Line;

pub(crate) const INFO_VISIBLE: usize = 18;

/// The F1 help text (an Info modal).
pub(crate) const HELP: &str = "\
drover — the console

[1] screen    the agent wrapper: live terminal, type + ⏎ sends into it
              ↑/↓ pick agent · ←/→ pick pane · ctrl+p start · ctrl+k
              kill
              panes = what the host's agent hosts — ctrl+p asks it to
                start one (drover's own companion hosts them in its
                private tmux; panes from your own terminal don't show)
              agents strip: ↻ autonomous (acts on its own) · · plain —
                capability, not state: ● ◐ ✓ ✝ are per-pane glyphs
              a same-named host carries (id8) on rows, titles and the
                board's dst word — two `local`s are two hosts; a unique
                name stays clean. The board's `local (ambiguous)` dst
                word = the name is not an address (dispatch refuses)
              agent state per pane (read off its screen, 1 Hz):
                ● working · ◐ waiting (asks you) · ✓ idle · ✝ dead
              a pane you are NOT watching announces itself — on ANY
                agent (the state reads walk the whole fleet, one pane
                per idle tick): a question (working→waiting) quiet, a
                DEATH loud (✝ … died — the aimed agent's panes) — a
                toast + the terminal notification (osc9/bell — the same
                [ui] notify as NEEDS YOU), the words carry the hand —
                `ctrl+n goes there` on a question, `[1] then ctrl+p
                starts a fresh pane` on a death; the pane on your screen
                stays silent — it is in front of you; the question is
                the program's word — the shell's echo of your typing
                never counts as one
              ctrl+n = the announce's last mile: the cursor jumps to the
                next ◐ pane of the aimed agent — and if none waits
                there, to the first question on any other agent (the
                screen lands on it; any view; nobody waits → honest
                words; in DIRECT the chord is the agent's)
              the input line is a text editor (herdr's): ←/→ Home/End
              move
                the cursor, ctrl+a/e line ends, ctrl+u/k kill to the
                start/end, ctrl+w kill word, ctrl+b/f word step, ctrl+d
                delete, Delete forward — WITH text in the line these
                edit
                it; ↑/↓ walk the sent-line history (readline: ↑ the
                older
                sent line, ↓ back, ↓ past the newest hands the draft
                back); an EMPTY line has nothing to edit: ↑/↓ pick the
                agent, ←/→ browse panes, ctrl+u/d/e/End scroll/snap as
                before; esc clears (browse
                again); a long line windows and keeps the cursor
                visible,
                → target and hints keep their columns; paste lands at
                the
                cursor
              PgUp/PgDn scroll back · ctrl+u / ctrl+d half page
              ctrl+e (or End) snap to live · typing while scrolled
              returns
              ctrl+t DIRECT: every key goes to the agent — Tab
              completion,
                arrows, ctrl+c, Esc (ctrl+t again to compose, ctrl+q
                quits)
              ctrl+y / F2 copy mode: hjkl move · w/b/e words · 0/$ line
                ends · v select · V whole lines · shift+arrows extend ·
                PgUp/PgDn · g/G · / ? search — a real editor (←/→ caret,
                ctrl+u/k/w/d mid-line; matches underline live, ⌕ n
                counts
                live; a lowercase query matches any case — smart-case,
                one uppercase char is literal; ⏎ jumps (⌕? = up, toward
                older output), n/N repeat the search's way, ⌕ i/n in
                the footer) ·
                y yank (OSC52) · o open the link under the cursor (the
                row it sits on; xdg-open) · esc exit

[2] workflows  the board (grouped NEEDS YOU / running / verifying /
              waiting / ended)
              j/k move · PgUp/PgDn page · n next NEEDS YOU (wraps; the
              walk rides the SHOWN rows — a narrowed board walks its
              own;
              landing is the feedback, y then approves) · y approve ·
              x cancel · a arm ·
              R re-arm an ENDED workflow (pre-fills the arm form;
              the prompt's rows ride verbatim, verify host included) ·
              s message — the form refuses an empty payload/to (an empty
              prompt would waste an agent run); the payload is a letter:
              ctrl+j breaks a line, a paste keeps its newlines ·
              o screen — the row's dst IS the agent running the
              follow-up: o jumps to [1] aimed at it (the roster answers
              the name; a ghost or an ambiguous twin speaks, the board
              stays) · the contract answers o from the reading place ·
              ⏎ details — the full-screen contract answers the row's
              verbs (y approve · x cancel · t transcript · J journal ·
              o screen · R re-arm), esc closes it
              t transcript of the fired task (full output, scroll,
                ←/→ hscroll long lines, esc) — a running task's
                transcript refetches itself every ~2 s: the
                completion lands in the open modal, and the
                verify journal follows the workflow live
              J journal — the F3 journal narrowed to THIS workflow's
                life: its parked/fired/ended lines under the cursor's
                filter (the newest on top); a fired row keeps T one
                press away; esc returns to your row. The full-screen
                contract answers J too — esc returns to the contract
              / live filter — a real editor (type to narrow by
              name/agent/
              note, ←/→ move the caret, ctrl+u/k/w/d edit mid-line,
              Enter
              keeps, esc clears) · N of M keeps its place in the header
              a → arm form: ctrl+n jumps to the gate row
              (after R re-arm: one press lands on the gate)
              the prompt is multi-line: ctrl+j breaks a line
              (a paste keeps its newlines; an R re-arm keeps the
              contract's rows verbatim — the form arms what it shows)
              a refused submit lands the caret on the row
              that refused (empty name/dst/prompt, bad max-iter/wake-in)
              dst row (p) = pick the host the workflow runs on —
              command-capable peers only (send-only runs nothing);
              / filters by name — a real editor, esc returns the form;
              the list follows the fleet live (a join/leave under the
              open picker lands in it, the cursor rides its host)
              to row (p) = pick the receiver from the fleet —
              the same command-capable rule (a send-only peer gets
              no letter); M → s opens the form, the caret leads
              src row (p) = pick LIVE tasks — starts on dst,
              Tab cycles all command-capable hosts
              / filter (a real editor — prompt/id) ·
              ⏎ toggle · g merge into the workflow · esc cancel ·
              or type agent:task pairs free — a short id (the one the
              console speaks) resolves against the host's list; the
              full id is always exact · malformed tokens (no ':') are
              dropped WITH a warning toast, never silently
              verify on = the host the verify command runs on
              (empty = dst — the CLI's --verify-on)
              wake in = seconds to the deadline (empty = no timer —
              the CLI's --wake-in)
              the deadline escapes the JOIN, never the HUMAN: a parked
              (gated) workflow holds past its wake deadline until you
              approve — and approving after the world moved re-checks
              the sources (changed ones re-park, never fire blind)

[3] hosts     the fleet as a tree — auto-scanned at startup:
              ▸ host → its CLIs → the panes running each CLI
              a pane running no known CLI lands in its own `other`
              (● working · ◐ waiting · ✓ idle · ✝ dead on pane rows)
              ◉ on a pane row = the pane your screen is watching
              j/k move · PgUp/PgDn page (the page is the tree's height)
              ←/→ or h/l (or space) fold/unfold · click opens a branch ·
              right-click aims a row + its palette (no unfold)
              g/G scroll the host card to its top/end (a tall card on a
              short frame)
              ⏎ on a host = dialogs (pick → resume · / filters the
              list by title/provider/cwd) · on a CLI = its model
              (the picker filters on / too — letters still jump)
              ⏎ on a pane = jump to it · m model · K key · d re-scan
              (m/K act on the ROW's own CLI — a pane row edits the CLI
              that runs it, a host row falls back to the first editable;
              shell rows refuse — bash has no model and no key slot)
              / search history · S search the whole fleet (every
              drivable host's index — the merged hits name the host;
              o on a hit opens that host's screen — ⏎ reads the
              context, o goes to watch)
              a CLI with many panes caps them (8) + … N more · ⏎ show
              all row

ctrl+k        command palette (workflows & hosts — the management
              views):
              type to filter — a real editor: ←/→ move the caret,
              Home/End jump, ctrl+a/e/u/k/w/d/y edit mid-line (before,
              an arrow CLOSED the palette mid-typo) · ↑↓ pick ·
              ⏎ run · esc close — ctrl+k again closes it too (the
              opener toggles). The agent's
              own terminal ([1] screen) keeps its keys — ctrl+k is still
              kill-pane there.

ctrl+g        fleet navigator (from any view): every agent and pane the
              console sees as rows — an agent row (`name · N panes`, or
              `send-only`, or `no panes seen yet` while its list is in
              flight), its live panes under it with their state icons
              (● working · ◐ waiting · ✓ idle). Type to filter — the
              tokens match independently and order-free (`kkk opencode`
              finds the opencode pane on kkk), a state word is an
              ordinary token (`waiting` narrows the fleet to the panes
              holding questions) · ↑↓ pick · ⏎ jump: a pane row lands
              the cursor on it (across hosts the screen moves first,
              the cursor drops when the pane's strip arrives), an agent
              row moves the aim · esc (or ctrl+g again) closes.

F3 event journal (from any view): what the engine/peer observed — the
              connection, hosts joining/leaving, task transitions,
              auto-scans,
              each workflow's lifecycle (fired → task on the host, ended
              <ending>, stalled), and each resumed dialog's autonomous
              task
              (resumed → task on the host, ended <status> — its end
              lands
              here). Live: follows events while the modal is open.
              Type to filter — a real editor: ←/→ move the caret (they
              hscroll only while the query is empty), ctrl+a/e ends,
              ctrl+u/k/w/d kill/delete · on an empty query j/k move,
              PgUp/PgDn page, g/G top/end — with text those letters
              type into it (case-insensitive; ↑↓/PgUp/PgDn keep moving
              the rows, X/T keep acting on the row) ·
              X stops the live resumed task
              the row speaks about (a confirm; the journal speaks its
              end) ·
              T reads a task in full — a resumed dialog's task or a
              fired
              workflow's task (the store's receipt answers when the host
              forgot the resume) · ⏎ opens what the row speaks of — a
              workflow's row lands the board cursor on it (a parked gate
              line is the NEEDS YOU row), a resumed dialog's row opens
              its
              host in the tree; a row that names neither speaks and
              stays ·
              esc close — F3 again closes it too (the opener toggles).

views:       Tab cycles from anywhere · 1/2/3 jump in the list views
             (in [1] screen digits type into the pane — it's a
             keyboard);
             esc from the management views ([2]/[3]) returns to the
             agent's screen — the wrapper is home
             F1 opens this help from anywhere · `?` opens it from the
             list views (on [1] screen `?` types into the pane — the
             agent's keyboard)
r            forces a tick on the list views ([2]/[3]): the engine
             wakes and re-judges now — after an arm from the CLI or
             any change the idle cadence hasn't caught; inert while a
             filter is typing (letters belong to it)
mouse:       click a host / a workflow / needs-you · wheel scrolls,
             on [3] the wheel walks the tree (focus follows)
             (copy mode: the wheel moves the cursor) · drag
             selects + copies · double-click a word (drag from
             it extends by whole words) · hold an edge to scroll ·
             right-click a workflow / tree row aims it + opens the
             view's palette (the tree is not reshaped — no unfold,
             no dive; the agent's screen keeps its keys)
notify:      NEEDS YOU also emits a terminal notification (OSC 9 + BEL
             fallback, once per transition); so does a mail FAILED —
             the answer you waited for died while you were elsewhere,
             and the words signpost the path ([2] then M then R —
             resend; M is a list-view verb: on [1] it types into the
             pane); delivered/replied stay in-band toasts —
             the pulse means the hand is required.
             [ui] notify = osc9|bell|off in <config-dir>/config.toml
title:       the terminal tab title carries your place (drover · agent
             or view) and the `!! N needs you` shout LEADS while parked
             (OSC 0, tmux-passthrough twin; writes only on change;
             quit restores a plain `drover`).
F4 ui settings (from any view): the resolved [ui] values — config file,
             the log file (engine diagnostics live there), notify /
             scrollback / poll rate, and the flags that override.
             [ui] keys: notify · scrollback · poll_ms; CLI:
             --scrollback-lines
             and --poll-ms win over the file.
             The file is re-read LIVE: an edit to config.toml applies
             without a restart (F4 re-opens with the new values).
M inbox (any list view): the envelopes `s` sent — state marks, reply
             previews, the selected envelope's payload + reply below.
             Live: an open inbox follows the board — new messages land
             and the marks flip while you watch (cursor rides your row).
             y yanks the reply (or payload) via OSC52.
             o opens the RECIPIENT's screen — the row names the agent
             the letter runs on (the bench door, the board's o); a
             ghost — a peer that left the roster — refuses in words
             and the mail stays with its cursor.
             x withdraws a QUEUED envelope (the delivery stops; a
             mistyped payload must not reach the agent) — a DELIVERED
             one is withdrawn harder: its running task is cancelled
             on the host.
             / filters (host/topic/reply text) — a real editor: ←/→
             move the caret, ctrl+a/e/u/k/w/d/y kill/delete mid-line;
             Enter keeps (the caret leaves an applied filter), esc
             closes.
  ⏎ in the inbox: the envelope full-screen — the detail LIVES like the
             list: a reply landing while you read shows up, y yanks what
             exists now; x withdraws the letter you are reading (the
             same hand the list's x is: queued stops, a delivered one
             cancels its task on the host); s composes a NEW letter to
             the same host, from where you read; o opens the
             recipient's screen — the same door the row's o is; esc
             returns to YOUR row (the filter and the place ride along).
  s in the inbox: the letter form opens where you read (the selected
             envelope's host prefills) — the submit and esc both return
             to YOUR row (the filter and the place ride along). The
             detail's `s` is the same verb: it prefills the host of the
             letter you are reading.
  R resend:  a SPENT letter (✗ failed / ✓ replied) re-opens the form
             prefilled — same to/topic/payload, a FRESH envelope (the
             old letter keeps its verdict); a letter still in flight
             refuses (x withdraws it first). The list's R and the
             detail's R are the same verb.
forms: real text inputs — ctrl+u clears left, ctrl+k clears right,
             ctrl+y yank, ctrl+a/ctrl+e home/end (handy after R re-arm).
             a prefilled field (ctrl+p, s, R re-arm) is typed OVER — the
             first keystroke replaces it; backspace commits to editing
             what is there. an empty contract row refuses the submit IN
             the form — words, the form stays, the caret lands on the
             row that refused (arm, send, ctrl+p's on agent, resume,
             both searches, model, key — nothing rides the wire empty).
ctrl+q quits from anywhere; esc backs out of anything.";

/// One key on an open Info modal: the scroll arms move (clamped to the
/// body), esc and any other key close for real — the close arms RETURN
/// (the invisible-modal class: a closed modal is never re-created).
pub(crate) fn info_key(
    modal_slot: &mut Option<Modal>,
    title: String,
    body: String,
    mut scroll: usize,
    key: &KeyEvent,
    visible: usize,
) -> Result<()> {
    // The window is what the POPUP actually shows (wave 868): on a short
    // terminal the popup shrinks below the INFO_VISIBLE const, and a max
    // computed from the constant left the help's tail painted off-view —
    // unreachable forever at exactly the geometry with the least space.
    let vis = INFO_VISIBLE.min(visible.max(1));
    let max = body.lines().count().saturating_sub(vis);
    match key.code {
        KeyCode::Esc => {
            *modal_slot = None;
            return Ok(());
        }
        KeyCode::Down | KeyCode::Char('j') => scroll = (scroll + 1).min(max),
        KeyCode::Up | KeyCode::Char('k') => scroll = scroll.saturating_sub(1),
        KeyCode::PageDown => scroll = (scroll + 10).min(max),
        KeyCode::PageUp => scroll = scroll.saturating_sub(10),
        KeyCode::Home | KeyCode::Char('g') => scroll = 0,
        KeyCode::End | KeyCode::Char('G') => scroll = max,
        _ => {
            *modal_slot = None;
            return Ok(());
        }
    }
    *modal_slot = Some(Modal::Info {
        title,
        body,
        scroll,
    });
    Ok(())
}

/// The Info modal's visible rows: the body windowed to what the popup
/// actually fits (`visible`, at most `INFO_VISIBLE`) logical lines at the
/// scroll offset (the hand-wrapped text needs no display re-wrap — the
/// popup is sized for its lines).
pub(crate) fn info_rows<'a>(
    title: &'a str,
    body: &'a str,
    scroll: usize,
    visible: usize,
) -> (&'a str, Vec<Line<'a>>) {
    let lines: Vec<Line> = body.lines().map(Line::from).collect();
    let vis = INFO_VISIBLE.min(visible.max(1));
    let s = scroll.min(lines.len().saturating_sub(vis));
    (title, lines.into_iter().skip(s).take(vis).collect())
}

/// The footer's share of the popup's inner height: the body budget is
/// what remains. The footer is ALWAYS painted — esc's promise is the
/// modal invariant — so the body gives up exactly one row.
pub(crate) fn body_budget(inner: usize) -> usize {
    inner.saturating_sub(1).max(1)
}

/// The reading position spoken in the title (` ▕ 1-18 of 255`): the
/// windowed rows' range. Honest zero (the 153 rule — counters without
/// clamps): a body that fits the window names no counter at all.
pub(crate) fn info_pos(total: usize, scroll: usize, vis: usize) -> String {
    if total <= vis {
        return String::new();
    }
    let top = scroll.min(total.saturating_sub(vis));
    format!(" ▕ {}-{} of {}", top + 1, top + vis, total)
}

/// The footer's words: only the hands that act (the 773/884 rule). The
/// scroll verbs live only where the body overflows the window — j/k MOVE
/// here (an info has no filter, the letters are not typing hands) — and
/// esc closes always (the modal invariant).
pub(crate) fn info_footer_segs(total: usize, vis: usize) -> Vec<String> {
    let mut segs: Vec<String> = Vec::new();
    if total > vis {
        segs.extend([
            "↑↓/j/k move".to_string(),
            "PgUp/PgDn page".to_string(),
            "g/G top/end".to_string(),
        ]);
    }
    segs.push("esc close".to_string());
    segs
}

#[cfg(test)]
mod info_tests {
    use super::*;

    fn body() -> String {
        (0..40)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn info_rows_window_the_body_to_info_visible_lines() {
        let b = body();
        let (title, lines) = info_rows(" help ", &b, 0, INFO_VISIBLE);
        assert_eq!(title, " help ");
        assert_eq!(lines.len(), INFO_VISIBLE, "the window is INFO_VISIBLE");
        assert!(
            lines[0].to_string().contains("line 0"),
            "the top starts at 0"
        );
        // Scroll 5: the window slides, the count stays.
        let (_, lines) = info_rows(" help ", &b, 5, INFO_VISIBLE);
        assert_eq!(lines.len(), INFO_VISIBLE);
        assert!(
            lines[0].to_string().contains("line 5"),
            "the window slid: {}",
            lines[0]
        );
    }

    #[test]
    fn info_scroll_clamps_to_the_last_full_window() {
        let body = body(); // 40 lines, INFO_VISIBLE = 18 → max scroll 22
        let max = body.lines().count().saturating_sub(INFO_VISIBLE);
        assert_eq!(max, 22);
        // A scroll past the end clamps to the last full window.
        let (_, lines) = info_rows(" help ", &body, 999, INFO_VISIBLE);
        assert!(
            lines.last().unwrap().to_string().contains("line 39"),
            "the tail visible"
        );
        // The key handler: PageDown jumps 10, Home clamps to 0, Esc —
        // and ANY other key — closes (the catch-all is the contract).
        let mut slot = Some(Modal::Info {
            title: " help ".into(),
            body: body.clone(),
            scroll: 0,
        });
        info_key(
            &mut slot,
            " help ".into(),
            body.clone(),
            0,
            &key(KeyCode::PageDown),
            INFO_VISIBLE,
        )
        .unwrap();
        let scroll = match &slot {
            Some(Modal::Info { scroll, .. }) => *scroll,
            other => panic!("PgDn keeps the info open, got {other:?}"),
        };
        assert_eq!(scroll, 10, "PageDown jumps 10");
        info_key(
            &mut slot,
            " help ".into(),
            body.clone(),
            scroll,
            &key(KeyCode::Home),
            INFO_VISIBLE,
        )
        .unwrap();
        let scroll = match &slot {
            Some(Modal::Info { scroll, .. }) => *scroll,
            other => panic!("still open, got {other:?}"),
        };
        assert_eq!(scroll, 0, "Home clamps to the top");
        info_key(
            &mut slot,
            " help ".into(),
            body.clone(),
            0,
            &key(KeyCode::Char('x')),
            INFO_VISIBLE,
        )
        .unwrap();
        assert!(slot.is_none(), "any other key closes the info");
    }

    #[test]
    fn help_speaks_the_real_board_groups_and_the_1026_wake_grammar() {
        // Wave 1046: two help drifts, both "the surface says what the
        // product does not". (1) The board's real sections are NEEDS YOU /
        // running / verifying / waiting / ended — verifying exists since
        // the verify step (the 1040 live frame painted `── verifying ──`
        // in the section rail); the help's groups line omitted it. (2) The
        // wake-in field line still sold "the fire deadline even unmet" —
        // the same words 1026 strangled on the form hint ("the hint sold
        // 'fire at the deadline even unmet' while the SAME form carries a
        // gate row"); the receipt, the form hint and the detail speak the
        // one grammar now, and the help line was the LAST survivor of that
        // sweep (the 1044 lesson: an invariant changed later leaves OLD
        // words on the surfaces that were not combed). The invariant
        // paragraph right below the field line already teaches the whole
        // law; the field line keeps the mechanics.
        // HELP hand-wraps at 72 columns — compare whitespace-normalized.
        let help_flat = HELP.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            help_flat.contains("grouped NEEDS YOU / running / verifying / waiting / ended"),
            "the groups line names every real section"
        );
        assert!(
            !HELP.contains("fire deadline even unmet"),
            "the fire promise is gone from the field line"
        );
        assert!(
            HELP.contains("wake in = seconds to the deadline"),
            "the field line keeps the mechanics"
        );
        assert!(
            HELP.contains("the deadline escapes the JOIN, never the HUMAN"),
            "the invariant paragraph keeps teaching the law"
        );
    }

    #[test]
    fn help_names_the_row_screen_verb() {
        // Wave 1030 shipped the bench door (`o` on the board and in the
        // contract): the dst agent runs the follow-up — the door jumps to
        // its screen. The verb must live where the operator reads keys,
        // with the resolver's honesty stated (a ghost or an ambiguous
        // twin speaks — the board stays). Either line dropped falls.
        assert!(
            HELP.contains("o screen — the row's dst IS the agent running the"),
            "the [2] section names the bench door"
        );
        assert!(
            HELP.contains("a ghost or an ambiguous twin speaks, the board"),
            "the refusal honesty rides the verb's words"
        );
        assert!(
            HELP.contains("the contract answers o from the reading place"),
            "the contract's own `o` is spoken"
        );
    }

    #[test]
    fn help_states_where_panes_come_from() {
        // Wave 224: the operator's own tmux panes never show in the
        // strip — HELP must say whose panes these are.
        assert!(
            HELP.contains("what the host's agent hosts"),
            "the pane-origin truth is in HELP"
        );
        assert!(
            HELP.contains("private tmux"),
            "the local companion's isolation is stated"
        );
    }

    #[test]
    fn help_speaks_the_bound_verbs_no_other_surface_advertises() {
        // The 0.14 sweep (the 853/997 family): keys BOUND on a view but
        // spoken nowhere in HELP are dead keys to the operator who reads
        // only the console — each of these lived bound and unspoken.
        assert!(
            HELP.contains("g/G scroll the host card"),
            "the [3] card scroll (g top / G end) is in HELP"
        );
        assert!(
            HELP.contains("h/l (or space) fold/unfold"),
            "the fold aliases h/l are in HELP (←/→ said alone before)"
        );
        assert!(
            HELP.contains("`?` opens it from the\n             list views"),
            "the ? help key (a palette hint; a README row; never in HELP) is spoken"
        );
        assert!(
            HELP.contains("contract answers the row's\n              verbs"),
            "the full-screen contract repeats the row verbs — spoken"
        );
    }

    #[test]
    fn help_speaks_the_opener_toggles_of_the_close_family() {
        // Waves 891/892: the opener keys toggle their modals — F3 again
        // closes the journal, ctrl+k again closes the palette (the
        // footers hint only esc; the full keys live in HELP). A regression
        // that drops a toggle hand must not orphan these words.
        assert!(
            HELP.contains("ctrl+k again closes it too"),
            "the palette's opener toggle is in HELP"
        );
        assert!(
            HELP.contains("F3 again closes it too"),
            "the journal's opener toggle is in HELP"
        );
    }

    #[test]
    fn help_names_the_tree_aim_marker() {
        // Wave 1108 (live find): the tree pane rows carried a trailing ●
        // that meant "your screen watches this pane" — the same glyph HELP
        // (and the strip, and the title) teach as the WORKING state. A row
        // read `✓ w08c:bash ●` — idle and working at once. The marker is ◉
        // now and the [3] section says so where the state glyphs are taught
        // (the 853 rule: a mark the operator sees must live where he reads).
        assert!(
            HELP.contains("◉ on a pane row = the pane your screen is watching"),
            "the aim marker is taught where the state glyphs are: {}",
            HELP.lines().find(|l| l.contains('◉')).unwrap_or("MISSING")
        );
        // The same sweep: the `other` bucket is a new word on the tree —
        // taught, or the map's own row reads as noise (the 853 rule).
        assert!(
            HELP.contains("a pane running no known CLI lands in its own `other`"),
            "the other bucket is taught: {}",
            HELP.lines()
                .find(|l| l.contains("`other`"))
                .unwrap_or("MISSING")
        );
    }

    #[test]
    fn help_names_the_right_click_palette_verb() {
        // Wave 928 shipped the mouse's right-click verb with a README
        // line only — its own plan item 6 said "README + help line".
        // The verb must live where the operator reads keys: the F1
        // mouse hub (both list views in one sentence) and the [3]
        // section (the aim-without-reshape difference from the left
        // click). Either line dropped falls.
        assert!(
            HELP.contains("right-click a workflow / tree row aims it"),
            "the mouse hub names the right-click palette verb"
        );
        assert!(
            HELP.contains("aims a row + its palette (no unfold)"),
            "the [3] section names the aim-without-reshape difference"
        );
    }

    /// The arm form's prompt speaks its contract (the 972 style, the
    /// 976 verb): ctrl+j breaks a line, a paste keeps its newlines, an
    /// R re-arm keeps the contract's rows verbatim — the form arms what
    /// it shows. Any word dropped and the operator re-arms a flattened
    /// prompt again (the 976 defect the words guard).
    #[test]
    fn help_names_the_arm_prompts_multiline_contract() {
        assert!(
            HELP.contains("the prompt is multi-line: ctrl+j breaks a line"),
            "the arm form's newline verb is in HELP"
        );
        assert!(
            HELP.contains("an R re-arm keeps the\n              contract's rows verbatim"),
            "the verbatim re-arm rule is in HELP"
        );
        assert!(
            HELP.contains("the prompt's rows ride verbatim"),
            "the R entry names what the prefill carries"
        );
    }

    #[test]
    fn help_names_the_resend_verb_and_its_spent_only_rule() {
        // Wave 972 shipped R (resend) on the mail carrier — the board's
        // R re-arm twin. The M-inbox section must say WHAT it resends
        // (a spent letter), what the prefill carries, and the in-flight
        // refusal (a live letter's verb is x). Any word dropped leaves
        // the operator hand-copying payloads again.
        assert!(HELP.contains("R resend:"), "the verb is in HELP");
        assert!(
            HELP.contains("SPENT letter (✗ failed / ✓ replied)"),
            "the resendable states are named"
        );
        assert!(
            HELP.contains("a FRESH envelope"),
            "the fresh-envelope truth (the old verdict stands)"
        );
        assert!(
            HELP.contains("x withdraws it first"),
            "the in-flight refusal names the live letter's verb"
        );
    }

    #[test]
    fn help_names_the_mail_failed_pulse_and_its_meaning() {
        // Wave 973: the out-of-band channel speaks one meaning — "the
        // hand is required". NEEDS YOU had it since P1.3; the mail's
        // FAILED joins (the answer died while the operator was
        // elsewhere). The help must name the pulse, the hand's path
        // (the 983 place — M is a list-view verb), and the quiet
        // forward-progress rule (the reader must know a silent
        // delivered/replied is the POLICY, not a defect).
        assert!(
            HELP.contains("so does a mail FAILED"),
            "the mail-failed pulse is in HELP"
        );
        assert!(
            HELP.contains("[2] then M then R"),
            "the pulse names the path that answers it (the place rides: {HELP:?})"
        );
        assert!(
            HELP.contains("the pulse means the hand is required"),
            "one meaning per signal is stated"
        );
    }

    #[test]
    fn help_states_the_esc_home_affordance() {
        // Wave 832 live find: bare esc on [2]/[3] returns to the agent's
        // screen — the footer says "esc screen", the closing line said
        // only "backs out of anything". The affordance is named where
        // the views are.
        assert!(
            HELP.contains("esc from the management views"),
            "the esc-home affordance is stated in HELP"
        );
        assert!(
            HELP.contains("returns to the\n             agent's screen"),
            "the home view is named"
        );
    }

    #[test]
    fn help_splits_capability_from_state_glyphs() {
        // Wave 703 (live find): the strip's `↻` must be documented as
        // capability, and the ● ◐ ✓ ✝ alphabet must stay per-pane state —
        // one glyph, one meaning (the strip wore ● as "autonomous" while
        // HELP taught ● = working).
        assert!(
            HELP.contains("agents strip: ↻ autonomous"),
            "the strip mark is documented where the states are"
        );
        assert!(
            HELP.contains("capability, not state"),
            "the line says ↻ is NOT part of the state language"
        );
    }

    /// THE hand-wrap contract (the geometry comment: "wide enough for its
    /// hand-wrapped 72-char lines"): every HELP line fits 72 DISPLAY
    /// columns — measured the way the info slicer measures
    /// (`UnicodeWidthStr::width`), so the STANDARD popup (slice 73) never
    /// crops the help and the 944 crop badge stays silent at the standard
    /// size. Wave 945 rewrapped the strays (lines up to 84 chars were
    /// over); a future wave adding a longer line falls HERE, not silently
    /// on an operator's screen.
    #[test]
    fn every_help_line_honors_the_hand_wrap_contract() {
        let over: Vec<(usize, usize, String)> = HELP
            .lines()
            .enumerate()
            .map(|(i, l)| {
                (
                    i + 1,
                    unicode_width::UnicodeWidthStr::width(l),
                    l.to_string(),
                )
            })
            .filter(|(_, w, _)| *w > 72)
            .collect();
        assert!(
            over.is_empty(),
            "HELP lines over the 72-column contract (rewrap them):\n{over:#?}"
        );
    }

    /// The 884 family sweep: HELP speaks the palette's hands the way the
    /// palette's own hint does — plain letters TYPE into the filter (live
    /// find, wave 1017: `j` printed `j▕ 2 of 11` under `↑↓/j/k pick`), so
    /// neither surface may sell `j/k pick`. The 945 wave fixed the
    /// journal's typed footer; the palette hint and this HELP row are the
    /// family's last members.
    #[test]
    fn help_sells_the_palettes_hands_the_way_they_act() {
        let lying: Vec<&str> = HELP.lines().filter(|l| l.contains("j/k pick")).collect();
        assert!(
            lying.is_empty(),
            "HELP advertises j/k pick — letters type, they do not pick: {lying:?}"
        );
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, crossterm::event::KeyModifiers::NONE)
    }

    /// The 884 family on the LAST silent surface: the info popup's own
    /// words. A fitting body gets ONLY the esc promise; a scrollable one
    /// sells every arm info_key binds — and no other.
    #[test]
    fn the_info_footer_sells_only_the_hands_that_act() {
        assert_eq!(info_footer_segs(5, 18), vec!["esc close".to_string()]);
        assert_eq!(
            info_footer_segs(40, 18),
            vec![
                "↑↓/j/k move".to_string(),
                "PgUp/PgDn page".to_string(),
                "g/G top/end".to_string(),
                "esc close".to_string(),
            ]
        );
    }

    /// The 153 honesty in the title word: a fitting body names no counter
    /// (no clamped 1-of-1); a scrollable one speaks the WINDOW's range,
    /// clamped exactly like the rows themselves.
    #[test]
    fn the_info_position_counts_the_window_honestly() {
        assert_eq!(info_pos(5, 0, 18), "", "a fitting body reads bare");
        assert_eq!(info_pos(40, 0, 18), " ▕ 1-18 of 40");
        assert_eq!(info_pos(40, 5, 18), " ▕ 6-23 of 40");
        assert_eq!(
            info_pos(40, 999, 18),
            " ▕ 23-40 of 40",
            "clamped like the window (info_rows' slice)"
        );
    }

    /// The footer row is reserved from the popup's inner height — the
    /// body never wraps under it, and a degenerate window keeps one body
    /// row instead of underflowing.
    #[test]
    fn body_budget_reserves_the_footer_row() {
        assert_eq!(body_budget(19), 18, "the standard inner: 18 body + footer");
        assert_eq!(body_budget(12), 11, "the short-terminal inner");
        assert_eq!(body_budget(0), 1, "no underflow: the window never vanishes");
    }
}
