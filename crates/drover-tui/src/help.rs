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
                private tmux; panes from your own terminal don't show);
                the form takes on agent · name · in dir · cli — in dir
                is OPTIONAL: an absolute path on the host starts the
                pane THERE (tmux -c), empty lands wherever the host's
                agent defaults
              agents strip: ↻ autonomous (acts on its own) · · plain —
                capability, not state: ● ◐ ✓ ✝ are per-pane glyphs;
                an agent row adds its panes' aggregate glyph (◐ a held
                question first) when any pane has been seen
              a same-named host carries (id8) on rows, titles and the
                board's dst word — two `local`s are two hosts; a unique
                name stays clean. The board's `local (ambiguous)` dst
                word = the name is not an address (dispatch refuses)
              agent state per pane (read off its screen, 1 Hz):
                ● working · ◐ waiting (asks you) · ✓ idle · ✝ dead —
                the agent CLIs speak their own dialogs (opencode,
                claude, codex, gemini, qwen, amp, aider, grok, droid,
                cursor-agent, kimi, kiro, kilo, cline, copilot, crush,
                goose and the rest of the herdr manifest family): their
                menus and composers are evidence, never mistaken for a
                fresh shell prompt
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
                back); ctrl+r reverse-searches that history (readline's
                other verb): the needle types into the row and narrows
                live, another ctrl+r walks older matches, ⏎ recalls
                the match into the line, esc aborts with the draft
                intact; an EMPTY line has nothing to edit: ↑/↓ pick the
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
              the scrolled read pins its place: new output slides under
                the window — the rows you read stay put while the agent
                prints (herdr's stays-pinned-when-you-navigate-into-
                history law); the distance badge grows instead of the
                text moving; when the reading spot leaves the pane's
                memory the view lands on the oldest rows the pane keeps
              ctrl+t DIRECT: every key goes to the agent — Tab
              completion,
                arrows, ctrl+c, Esc (ctrl+t again to compose, ctrl+q
                quits). The pane gets the pane's own bytes: C-/S-/M-
                arrows,
                C-Home/S-End, C-PPage, S-IC/C-DC, C-F5 forward as the
                real chords (C-Left = word-jump); keys whose modifiers
                fold
                into the same byte stay folded when the chord arrives
                (ctrl+Enter = Enter — through tmux a modified Enter
                never arrives: the bare newline is dropped, the press
                sends nothing); chords that never arrive as an event
                (super/meta/hyper) send nothing (no junk, no
                lying letter); a Russian layout's ctrl+letter arrives
                as the physical Latin key (с is ctrl+c). The mouse
                hands over too: over the pane's surface a click is the
                pane's own SGR bytes (press/release, drag, wheel;
                ctrl/alt/shift ride the button byte) — a mouse TUI is
                clickable; the borders, the strip and copy mode stay
                drover's
              ctrl+y / F2 copy mode: hjkl move · w/b/e SMALL words (a
                word is a run of one class — letters/digits or
                punctuation — so foo/bar hops token by token) · W/B/E
                BIG words (a run of non-whitespace — paths, flags and
                urls ride whole) · {/} paragraph tops · 0/$ line
                ends · v/Space select · V whole lines · shift+arrows
                extend · PgUp/PgDn · ctrl+b/f page · ctrl+u/d half
                page · g/G · / ? search — a real editor (←/→ caret,
                ctrl+u/k/w/d mid-line; matches underline live, ⌕ n
                counts
                live; a lowercase query matches any case — smart-case,
                one uppercase char is literal; ⏎ jumps (⌕? = up, toward
                older output), n/N repeat the search's way, ⌕ i/n in
                the footer) ·
                y or ⏎ yank (OSC52) · o open the link under the
                cursor (a pane-wrapped link opens WHOLE — the pane's
                capture joins the wraps; xdg-open) · esc or q exit —
                every yank holds the text inside the console: ctrl+v
                in the compose line pastes it (see the compose row)

[2] workflows  the board (grouped NEEDS YOU / running / verifying /
              waiting / ended)
              j/k move · PgUp/PgDn page · Home/End ends · n next NEEDS
              YOU (wraps; the walk and the ends ride the SHOWN rows —
              a narrowed board walks its own;
              landing is the feedback, y then approves) · y approve ·
              x cancel · a arm ·
              Space marks a row; A marks the SHOWN rows, again it
              clears all; X cancels the selection (one confirm,
              the summary names the counts); esc clears the marks ·
              c sweeps the ENDED rows off the board (one confirm;
              active rows are never touched; the trails stop
              resolving in `drover log` — names and handles die
              with the row, the recent lines stay in the F3 feed
              until they roll off) ·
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
                completion lands in the open modal, the tail
                follows a reader who sits on it (scrolling up
                pins the place), and the verify journal
                follows the workflow live
              p/n walk the workflow's ITERATIONS in the transcript:
                every fired task of the loop (the 826 book) opens
                by the same door — the head names iteration N of M,
                the footer sells only the neighbours that exist,
                and a search needle (/ then Enter) rides the walk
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
              other consoles' parks ride here too: a peer console that
              parks announces its word and the board grows a red
              `── needs you elsewhere · N ──` section under your rows —
              display-only: the cursor and the mouse cannot aim them
              (the y lives on that console), and n walks YOUR rows —
              with parks on the board it says where they live instead
              of a bare nothing-waits line
              a → arm form: ctrl+n jumps to the gate row
              (after R re-arm: one press lands on the gate)
              the prompt is multi-line: ctrl+j breaks a line
              (a paste keeps its newlines; an R re-arm keeps the
              contract's rows verbatim — the form arms what it shows)
              a refused submit lands the caret on the row
              that refused (empty name/dst/prompt, bad max-iter/wake-in)
              dst row (ctrl+p) = pick the host the workflow runs on —
              command-capable peers only (send-only runs nothing);
              plain p types (the pick chord never collides with a name);
              / filters by name — a real editor, esc returns the form;
              the list follows the fleet live (a join/leave under the
              open picker lands in it, the cursor rides its host)
              to row (ctrl+p) = pick the receiver from the fleet —
              the same command-capable rule (a send-only peer gets
              no letter); plain p types; M → s opens the form,
              the caret leads
              src row (ctrl+p) = pick LIVE tasks — starts on dst,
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
              your own console is one of the rows — it says `self`
              a send-only row saying `identity ×N` marks a shared
                agent-id — N connections answer to it; twin consoles
                blind each other, each needs its own --id/--name
              a host row carries its panes' aggregate glyph — the
                word its panes say, folded or not (question first)
              ◉ on a pane row = the pane your screen is watching
              j/k move · PgUp/PgDn page (the page is the tree's height)
              · Home/End ends (the first/last visible row)
              the tree's shape follows the focus: a host's pane rows
              render only while the cursor is inside that host, and a
              step across hosts lands on the neighbor's host row
              the row the cursor holds glows its caret — a dim ▸/▾ is
              only the fold (a glowing caret is the cursor, everywhere)
              ←/h folds (on a child row they climb to the parent) ·
              →/l/space unfold — on an already-open row they step
              into the first child · click opens a branch ·
              right-click aims a row + its palette (no unfold)
              g/G scroll the host card to its top/end (a tall card on a
              short frame) — the ROWS' ends are Home/End; g/G is the
              card's scroll, never the walk
              ⏎ on a host = dialogs (pick → resume · / filters the
              list by title/provider/cwd · g/G its ends) · on a CLI =
              its model (the picker filters on / too — letters still
              jump, within the SHOWN set; Home/End are the ends)
              a resume runs the dialog's own CLI on its host — a
              --local-runner override covers dispatched tasks only
              (the form says so at the door)
              ⏎ on a pane = jump to it · m model · K key · d re-scan ·
              D diagnostics (one read-only probe — uptime, memory,
              disk, the fleet's own tmux panes — with the wire's
              round-trip time leading; a send-only host refuses: it
              runs nothing)
              (m/K act on the ROW's own CLI — a pane row edits the CLI
              that runs it, a host row falls back to the first editable;
              shell rows refuse — bash has no model and no key slot)
              / search history · S search the whole fleet (every
              drivable host's index — the merged hits name the host;
              the hits walk like every list: j/k · PgUp/PgDn · g/G ·
              Home/End;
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
              holding questions), and the row's own painted words are
              needles too — `send-only`, `no panes seen yet` and the
              pane count find the rows that say them (the word you see
              is the word you search) ·
              ↑↓ pick · ⏎ jump: a pane row lands the cursor on it
              (across hosts the screen moves first, the cursor drops
              when the pane's strip arrives), an agent row moves the
              aim · esc (or ctrl+g again) closes.

ctrl+o        jump back — the previous place (agent + pane) you came
              from, from any view: every move records where the console
              stood, this chord returns to it and flips again (the
              ping-pong between two screens is one key, not a
              re-search).
              Nothing recorded → it says so · already there → words, no
              move · the recorded host left the roster → the way back
              holds until it returns · a recorded pane that died speaks
              its honest `gone` when the strip arrives.

F3 event journal (from any view): what the engine/peer observed — the
              connection, hosts joining/leaving, task transitions,
              auto-scans,
              each workflow's lifecycle (armed → dst, fired → task on
              the host, ended <ending>, stalled), and each resumed
              dialog's autonomous task (resumed → task on the host,
              ended <status> — its end lands here). Live: follows events
              while the modal is open.
              Type to filter — a real editor: ←/→ move the caret (they
              hscroll only while the query is empty), ctrl+a/e ends,
              ctrl+u/k/w/d kill/delete · the letters type from the first
              keystroke (a query that begins with j/k/g/G is typeable),
              ↑↓/PgUp/PgDn keep moving the rows, Home/End jump the ends,
              X/T keep acting on the row ·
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
              a surface verb never vanishes: F1/F3/F4/ctrl+k pressed
              over the reading modals (help, journal, settings, diag,
              the contract) open their own surface; over an authored
              surface (forms, pickers, the inbox, the transcript) the
              verb waits and says so — `help waits — esc leaves the
              dialogs picker first` — and ctrl+k over the editor-less
              ones (idle filters, hits, the inbox list) says `the
              palette waits — … first`, while a form's ctrl+k still
              kills to its end; a form keeps its typed text, esc is
              the way out of those. The view verbs ride the same law:
              under a surface Tab (where no handler owns it) says
              `the views wait — … first` and a digit says `view 2
              waits — … first`; over the pane/arm/send forms Tab
              still moves the field. `M`, ctrl+g and ctrl+o close
              the family — `the inbox waits — … first`, `the
              navigator waits — … first` and `the jump back waits
              — … first`; an idle list's vim `g` still walks to
              the top and the hits'/mail's bench `o` still jumps
              to the screen (actions, not silence); the settings
              and the diag answer every key by closing. the list
              views' `?` help verb says `help waits — … first`
              over an eaten press too: a letter types into every
              open line (the journal's type-to-filter from the
              first keystroke) and the help popup itself answers
              it by closing.

views:       Tab cycles from anywhere · 1/2/3 jump in the list views
             (in [1] screen digits type into the pane — it's a
             keyboard);
             esc from the management views ([2]/[3]) returns to the
             agent's screen — the wrapper is home
             F1 opens this help from anywhere · `?` opens it from the
             list views (on [1] screen `?` types into the pane — the
             agent's keyboard) · over an eaten press it says `help
             waits — … first`
r            forces a tick on the list views ([2]/[3]): the engine
             wakes and re-judges now — after an arm from the CLI or
             any change the idle cadence hasn't caught; inert while a
             filter is typing (letters belong to it)
mouse:       click a host / a workflow / needs-you · wheel scrolls,
             on [3] the wheel walks the tree (focus follows)
             (copy mode: the wheel moves the cursor) · over a
             modal the wheel works too: readers scroll in place,
             lists walk their cursor — a form never moves · drag
             selects + copies · double-click a word (drag from
             it extends by whole words) · hold an edge to scroll ·
             the scrollbar thumb drags — press the track to park the
             reading place there, drag to scrub (the border column is
             drover's in every mode; copy mode keeps its own) ·
             right-click a workflow / tree row aims it + opens the
             view's palette (the tree is not reshaped — no unfold,
             no dive; the agent's screen keeps its keys) · on [1]
             ctrl+hover underlines the link under the pointer and
             ctrl+click opens it whole — copy mode's `o` without
             the mode (a ctrl-click off a link keeps the old path)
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
/ finds:      the help, any info popup and the task transcript carry a
             live filter — / opens the line, the body narrows as you
             type (case insensitive); the letters type from the first
             keystroke (a needle that begins with j/k/g/G lands whole),
             the row navigation (arrows, PgUp/PgDn, Home/End) always
             moves the body; ⏎ keeps the narrowing and closes
             the line, / reopens it, esc clears the text, then the
             line, then closes (the transcript's narrowing survives
             its live refetch — reading a running task stays narrowed).
ctrl+q quits from anywhere; esc backs out of anything. Control chords
             answer the Russian ЙЦУКЕН layout by the physical key — с
             is ctrl+c, л is ctrl+k — so the chords you know work
             while you type Russian; the letters themselves are never
             rewritten (typing stays Russian). The console holds what
             it copies: ctrl+v in the compose line pastes the last
             yank (copy-mode y, a mouse drag, an inbox y) at the
             caret — the way from an agent's output into the next
             prompt is one chord, no outer-clipboard dance. A restart
             keeps the place: the aimed agent and pane, the view, the
             board row, the sent-line history (↑ recalls across
             restarts) and the unsent draft survive in
             <config-dir>/place.json — you sit back down where the
             last console stood.";

use crate::text_editor::TextEditor;

/// The narrowing (herdr #1825, the journal's `matches` shape): case-
/// insensitive substring per logical line; an empty query is the honest
/// passthrough (the whole body).
pub fn info_matches<'a>(body: &'a str, query: &str) -> Vec<&'a str> {
    let q = query.to_ascii_lowercase();
    body.lines()
        .filter(|l| q.is_empty() || l.to_ascii_lowercase().contains(&q))
        .collect()
}

/// The reading position while narrowed: ` ▕ {shown} of {total}` — the one
/// honest shape for a narrowed body (the window range inside the matches
/// is secondary; the counts are the news). Unnarrowed speaks nothing here
/// (`info_pos` owns the scroll range).
pub fn info_counter(shown: usize, total: usize, narrowed: bool) -> String {
    if !narrowed || total == 0 {
        return String::new();
    }
    format!(" ▕ {shown} of {total}")
}

/// The applied narrowing out of the modal's two states: the open line's
/// LIVE text wins (the narrowing follows the typing — the copy-mode law),
/// the applied query holds only while the line is closed.
fn live_query(filter: Option<&TextEditor>, applied: &str) -> String {
    match filter {
        Some(f) if !f.as_str().is_empty() => f.as_str().to_string(),
        _ => applied.to_string(),
    }
}

/// One key on an open Info modal: esc closes for real at every level
/// (text → line → modal — the invariant holds at each: a closed modal is
/// never re-created). `/` opens the filter line; while it is open the
/// printable keys TYPE into it FROM THE FIRST KEYSTROKE (wave 1176 — the
/// 795 law family-wide: a query that begins with `j` was untypeable from
/// an empty line, "jump" landed as "ump"); the row navigation (↑↓
/// PgUp/PgDn Home/End) moves the body ALWAYS; `⏎` applies the narrowing
/// and closes the line; the scroll arms clamp to the NARROWED body (a
/// query that moved the list must not leave the window past its tail).
#[allow(clippy::too_many_arguments)]
pub(crate) fn info_key(
    modal_slot: &mut Option<Modal>,
    title: String,
    body: String,
    mut scroll: usize,
    filter: Option<TextEditor>,
    mut applied: String,
    key: &KeyEvent,
    visible: usize,
) -> Result<()> {
    // The window is what the POPUP actually shows (wave 868): on a short
    // terminal the popup shrinks below the INFO_VISIBLE const, and a max
    // computed from the constant left the help's tail painted off-view —
    // unreachable forever at exactly the geometry with the least space.
    let vis = INFO_VISIBLE.min(visible.max(1));
    // The narrowing follows the line's live text while it is open —
    // computed per key: the scroll clamp must never run against a stale
    // list (the class of the selection/row index drift).
    let mut filter = filter;
    let narrowed = info_matches(&body, &live_query(filter.as_ref(), &applied));
    let max = narrowed.len().saturating_sub(vis);
    match key.code {
        KeyCode::Esc => {
            match filter.as_ref().map(TextEditor::as_str) {
                // Text in the line: the first esc clears it (the board
                // muscle — the narrowing lifts with the text).
                Some(t) if !t.is_empty() => {
                    if let Some(f) = filter.as_mut() {
                        f.clear();
                    }
                    scroll = 0;
                }
                // An open empty line: esc hands the line back (the applied
                // narrowing survives — reading continues).
                Some(_) => {
                    filter = None;
                }
                // No line: the modal closes (the invariant).
                None => {
                    *modal_slot = None;
                    return Ok(());
                }
            }
        }
        KeyCode::Char('/') if filter.is_none() => {
            // Fresh line: re-editing starts from scratch (the palette's
            // muscle); the applied narrowing lifts while typing — the live
            // query is the line's own text.
            filter = Some(TextEditor::new("", false));
            scroll = 0;
        }
        KeyCode::Enter if filter.is_some() => {
            // ⏎ keeps: the applied narrowing holds, the line closes, the
            // caret is back to reading. An unchanged list keeps the scroll
            // (nothing moved under the window); a changed one resets.
            if let Some(f) = filter.take() {
                if f.as_str() != applied {
                    scroll = 0;
                }
                applied = f.as_str().to_string();
            }
        }
        // The line owns its letters FROM THE FIRST KEYSTROKE (wave 1176 —
        // the 795 law family-wide; the old empty-query browse arms ate the
        // first `j` of "jump"). The row navigation lives on the keys that
        // never collide with text: ↑↓ move, PgUp/PgDn page, Home/End jump
        // the ends — ALWAYS (the journal's own law; ctrl+a/e stay the
        // line's ends).
        _ if filter.is_some() => match key.code {
            KeyCode::Down => scroll = (scroll + 1).min(max),
            KeyCode::Up => scroll = scroll.saturating_sub(1),
            KeyCode::PageDown => scroll = (scroll + 10).min(max),
            KeyCode::PageUp => scroll = scroll.saturating_sub(10),
            KeyCode::Home => scroll = 0,
            KeyCode::End => scroll = max,
            _ => {
                if let Some(f) = filter.as_mut() {
                    // TRUE = an edit — the list moved under the window,
                    // the view restarts at the top; FALSE = a foreign key
                    // (an F-chord) — the reader's place stands.
                    if f.handle_key(key) {
                        scroll = 0;
                    }
                }
            }
        },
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
        filter,
        applied,
    });
    Ok(())
}

/// The Info modal's visible rows: the body NARROWED to the query's
/// matching lines (herdr #1825; empty query = the whole body), then
/// windowed to what the popup actually fits (`visible`, at most
/// `INFO_VISIBLE`) logical lines at the scroll offset (the hand-wrapped
/// text needs no display re-wrap — the popup is sized for its lines). An
/// empty narrowed body speaks its honest row (`no rows match the filter`
/// — the journal's words).
pub(crate) fn info_rows<'a>(
    title: &'a str,
    body: &'a str,
    scroll: usize,
    visible: usize,
    query: &str,
) -> (&'a str, Vec<Line<'a>>) {
    let narrowed = info_matches(body, query);
    let lines: Vec<Line> = if narrowed.is_empty() {
        vec![Line::from("no rows match the filter")]
    } else {
        narrowed.iter().map(|l| Line::from(*l)).collect()
    };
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
/// here (with no filter line open the letters are not typing hands; with
/// an open line holding TEXT the letters type — the footer says so) — and
/// esc closes always (the modal invariant).
pub(crate) fn info_footer_segs(
    total: usize,
    vis: usize,
    filter_open: bool,
    narrowed: bool,
) -> Vec<String> {
    let mut segs: Vec<String> = Vec::new();
    if filter_open {
        // The line is open: its hands are the news (the browse grammar on
        // an empty line still moves — the journal 362 rule).
        segs.extend([
            "type narrows".to_string(),
            "⏎ keep".to_string(),
            "esc clear".to_string(),
        ]);
        return segs;
    }
    if narrowed {
        segs.extend(["/ refine".to_string(), "esc close".to_string()]);
        return segs;
    }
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

    /// A finder body with repeating + mixed-case rows for the narrowing
    /// pins.
    fn finder_body() -> String {
        [
            "alpha One",
            "beta two",
            "ALPHA three",
            "gamma four",
            "delta five",
        ]
        .join("\n")
    }

    fn press(code: KeyCode) -> KeyEvent {
        key(code)
    }

    /// One press through the REAL handler with the modal's CURRENT
    /// filter/applied snapshotted first (the args borrow `slot` twice
    /// otherwise — the two-phase borrow does not cover this order).
    fn press_on(slot: &mut Option<Modal>, body: &str, scroll: usize, code: KeyCode) {
        let f = slot_filter_clone(slot);
        let a = slot_applied_clone(slot);
        info_key(
            slot,
            " help ".into(),
            body.to_string(),
            scroll,
            f,
            a,
            &press(code),
            INFO_VISIBLE,
        )
        .unwrap();
    }

    // === the narrowing (herdr #1825) ===

    #[test]
    fn info_matches_is_case_insensitive_and_empty_is_passthrough() {
        let b = finder_body();
        let hits = info_matches(&b, "alpha");
        assert_eq!(hits.len(), 2, "lowercase catches any case: {hits:?}");
        assert_eq!(info_matches(&b, "ALPHA").len(), 2, "uppercase too");
        assert_eq!(
            info_matches(&b, "").len(),
            b.lines().count(),
            "empty = the whole body"
        );
        assert!(
            info_matches(&b, "zeta").is_empty(),
            "a miss narrows to none"
        );
    }

    #[test]
    fn info_rows_narrow_and_speak_the_honest_empty_row() {
        let b = finder_body();
        let (_, lines) = info_rows(" help ", &b, 0, INFO_VISIBLE, "alpha");
        assert_eq!(lines.len(), 2, "only the matches are the body: {lines:?}");
        let (_, none) = info_rows(" help ", &b, 0, INFO_VISIBLE, "zeta");
        assert_eq!(none.len(), 1);
        assert!(
            none[0].to_string().contains("no rows match the filter"),
            "an empty narrowed body says so, never an empty box: {none:?}"
        );
    }

    #[test]
    fn info_counter_speaks_only_when_narrowed() {
        assert_eq!(info_counter(3, 40, true), " ▕ 3 of 40");
        assert_eq!(
            info_counter(40, 40, false),
            "",
            "unnarrowed = the range's job"
        );
        assert_eq!(info_counter(0, 0, true), "", "honest zero speaks nothing");
    }

    /// The round-trip through the REAL handler: `/` opens, letters TYPE
    /// (the old catch-all CLOSED the info on any other key — the
    /// regression this pin forbids), ⏎ keeps, esc peels text → line →
    /// modal.
    #[test]
    fn the_filter_round_trips_through_info_key() {
        let b = finder_body();
        let mut slot = Some(Modal::Info {
            title: " help ".into(),
            body: b.clone(),
            scroll: 0,
            filter: None,
            applied: String::new(),
        });
        // `/` opens the line.
        press_on(&mut slot, &b, 0, KeyCode::Char('/'));
        let Some(Modal::Info {
            filter, applied, ..
        }) = &slot
        else {
            panic!("the info stays under the filter");
        };
        assert!(
            filter.is_some() && applied.is_empty(),
            "a fresh line opens: {filter:?}"
        );
        // Letters type into the line — the info must NOT close (the old
        // catch-all arm's contract dies here).
        for ch in "alpha".chars() {
            press_on(&mut slot, &b, 0, KeyCode::Char(ch));
        }
        match &slot {
            Some(Modal::Info {
                filter,
                applied,
                scroll,
                ..
            }) => {
                let Some(f) = filter else {
                    panic!("the line survives typing")
                };
                assert_eq!(f.as_str(), "alpha", "the letters typed");
                assert_eq!(*scroll, 0, "the list moved — the window restarts");
                assert!(applied.is_empty(), "nothing applied until ⏎");
            }
            other => panic!("typing closed the info: {other:?}"),
        }
        // ⏎ applies: the narrowing holds, the line closes.
        press_on(&mut slot, &b, 0, KeyCode::Enter);
        match &slot {
            Some(Modal::Info {
                filter, applied, ..
            }) => {
                assert!(filter.is_none(), "the line closed");
                assert_eq!(applied, "alpha", "the narrowing holds");
            }
            other => panic!("⏎ closed the info: {other:?}"),
        }
        // `/` reopens a FRESH line.
        press_on(&mut slot, &b, 0, KeyCode::Char('/'));
        match &slot {
            Some(Modal::Info { filter, .. }) => {
                assert_eq!(filter.as_ref().map(|f| f.as_str()), Some(""), "fresh line");
            }
            other => panic!("/ closed the info: {other:?}"),
        }
        // Esc on an empty fresh line: the line closes, the applied
        // narrowing survives.
        press_on(&mut slot, &b, 0, KeyCode::Esc);
        match &slot {
            Some(Modal::Info {
                filter, applied, ..
            }) => {
                assert!(filter.is_none(), "the empty line closed");
                assert_eq!(applied, "alpha", "the applied narrowing survives");
            }
            other => panic!("esc closed the info: {other:?}"),
        }
        // Esc with no line: the modal closes (the invariant).
        press_on(&mut slot, &b, 0, KeyCode::Esc);
        assert!(slot.is_none(), "esc without a line closes the info");
    }

    /// The esc chain's first level: text in the line clears the TEXT (the
    /// board muscle), the line stays.
    #[test]
    fn esc_clears_the_text_before_the_line() {
        let b = finder_body();
        let mut slot = Some(Modal::Info {
            title: " help ".into(),
            body: b.clone(),
            scroll: 0,
            filter: None,
            applied: String::new(),
        });
        press_on(&mut slot, &b, 0, KeyCode::Char('/'));
        for ch in "alpha".chars() {
            press_on(&mut slot, &b, 0, KeyCode::Char(ch));
        }
        press_on(&mut slot, &b, 0, KeyCode::Esc);
        match &slot {
            Some(Modal::Info { filter, .. }) => {
                let Some(f) = filter else {
                    panic!("the line survives the text clear")
                };
                assert_eq!(f.as_str(), "", "the text cleared");
            }
            other => panic!("esc with text closed the info: {other:?}"),
        }
    }

    /// The 795 law family-wide (wave 1176): the line is a real editor
    /// FROM THE FIRST KEYSTROKE — a query that begins with `j` lands
    /// whole ("jump" used to land as "ump", the old empty-line browse
    /// arms ate the letter). The row navigation lives on the keys that
    /// never collide with text and ALWAYS moves the body: the arrows
    /// scroll with an empty line AND mid-filter, Home/End jump the ends.
    #[test]
    fn the_line_types_from_the_first_letter_the_navigation_moves_the_rows() {
        let b = body(); // 40 lines — scrollable
        let mut slot = Some(Modal::Info {
            title: " help ".into(),
            body: b.clone(),
            scroll: 0,
            filter: None,
            applied: String::new(),
        });
        press_on(&mut slot, &b, 0, KeyCode::Char('/'));
        // `j` on the EMPTY line TYPES (the old code scrolled instead).
        press_on(&mut slot, &b, 0, KeyCode::Char('j'));
        match &slot {
            Some(Modal::Info { filter, scroll, .. }) => {
                let Some(f) = filter else {
                    panic!("the line survives")
                };
                assert_eq!(f.as_str(), "j", "the first letter types (1176)");
                assert_eq!(*scroll, 0, "typing does not move the body");
            }
            other => panic!("j closed the info: {other:?}"),
        }
        // The ARROWS move the body — ALWAYS (the row navigation never
        // collides with text). Clear the dead needle first.
        press_on(&mut slot, &b, 0, KeyCode::Backspace);
        press_on(&mut slot, &b, 0, KeyCode::Down);
        match &slot {
            Some(Modal::Info { scroll, .. }) => {
                assert_eq!(*scroll, 1, "↓ moves the body on an empty line")
            }
            other => panic!("↓ closed the info: {other:?}"),
        }
        // A needle with matches: type `e` (the body is "line N" rows),
        // the window restarts at the top, and ↓ STILL moves the rows
        // mid-filter.
        press_on(&mut slot, &b, 1, KeyCode::Char('e'));
        match &slot {
            Some(Modal::Info { scroll, .. }) => {
                assert_eq!(*scroll, 0, "the query changed — the window restarts")
            }
            other => panic!("e closed the info: {other:?}"),
        }
        press_on(&mut slot, &b, 0, KeyCode::Down);
        match &slot {
            Some(Modal::Info { scroll, .. }) => {
                assert_eq!(*scroll, 1, "↓ moves the body mid-filter")
            }
            other => panic!("↓ closed the info mid-filter: {other:?}"),
        }
        // And `j` TYPES on — the needle lands whole ("ej" now narrows to
        // nothing, the datum's point: no letter is browse-food).
        press_on(&mut slot, &b, 1, KeyCode::Char('j'));
        match &slot {
            Some(Modal::Info { filter, scroll, .. }) => {
                let Some(f) = filter else {
                    panic!("the line survives")
                };
                assert_eq!(f.as_str(), "ej", "with text even j types");
                assert_eq!(
                    *scroll, 0,
                    "the query changed — the window restarts at the top"
                );
            }
            other => panic!("the typing j closed the info: {other:?}"),
        }
        // Home/End jump the ends — always (the g/G twins are the line's
        // letters now). Clear back to a live body first.
        press_on(&mut slot, &b, 1, KeyCode::Backspace);
        press_on(&mut slot, &b, 1, KeyCode::Backspace);
        press_on(&mut slot, &b, 0, KeyCode::End);
        match &slot {
            Some(Modal::Info { scroll, .. }) => {
                assert!(*scroll > 1, "End jumps to the end")
            }
            other => panic!("End closed the info: {other:?}"),
        }
        press_on(&mut slot, &b, 0, KeyCode::Home);
        match &slot {
            Some(Modal::Info { scroll, .. }) => {
                assert_eq!(*scroll, 0, "Home jumps back to the top")
            }
            other => panic!("Home closed the info: {other:?}"),
        }
    }

    /// The scroll clamp runs against the NARROWED list: two matches can
    /// never page the window past their tail.
    #[test]
    fn the_scroll_clamps_to_the_narrowed_list() {
        let b = finder_body();
        let mut slot = Some(Modal::Info {
            title: " help ".into(),
            body: b.clone(),
            scroll: 0,
            filter: None,
            applied: String::new(),
        });
        press_on(&mut slot, &b, 0, KeyCode::Char('/'));
        for ch in "alpha".chars() {
            press_on(&mut slot, &b, 0, KeyCode::Char(ch));
        }
        // ⏎ applies, then PgDn: 2 matches with an 18-row window — max 0.
        press_on(&mut slot, &b, 0, KeyCode::Enter);
        press_on(&mut slot, &b, 0, KeyCode::PageDown);
        match &slot {
            Some(Modal::Info { scroll, .. }) => {
                assert_eq!(*scroll, 0, "two matches, no paging room")
            }
            other => panic!("PgDn closed the info: {other:?}"),
        }
    }

    fn slot_filter_clone(slot: &Option<Modal>) -> Option<crate::text_editor::TextEditor> {
        match slot {
            Some(Modal::Info { filter, .. }) => filter.clone(),
            _ => None,
        }
    }

    fn slot_applied_clone(slot: &Option<Modal>) -> String {
        match slot {
            Some(Modal::Info { applied, .. }) => applied.clone(),
            _ => String::new(),
        }
    }

    #[test]
    fn info_rows_window_the_body_to_info_visible_lines() {
        let b = body();
        let (title, lines) = info_rows(" help ", &b, 0, INFO_VISIBLE, "");
        assert_eq!(title, " help ");
        assert_eq!(lines.len(), INFO_VISIBLE, "the window is INFO_VISIBLE");
        assert!(
            lines[0].to_string().contains("line 0"),
            "the top starts at 0"
        );
        // Scroll 5: the window slides, the count stays.
        let (_, lines) = info_rows(" help ", &b, 5, INFO_VISIBLE, "");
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
        let (_, lines) = info_rows(" help ", &body, 999, INFO_VISIBLE, "");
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
            filter: None,
            applied: String::new(),
        });
        info_key(
            &mut slot,
            " help ".into(),
            body.clone(),
            0,
            None,
            String::new(),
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
            None,
            String::new(),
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
            None,
            String::new(),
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
    fn help_speaks_the_foreign_park_section_and_its_law() {
        // The 1287/1288 tail: the foreign word lives in README only —
        // the console's own key doc never named the section or the law.
        // A red section that appears on the board must be spoken where
        // the operator reads (F1, `/`-findable).
        assert!(
            HELP.contains("── needs you elsewhere · N ──"),
            "the section's exact glyph line is in HELP (the counted form — the header counts its group)"
        );
        assert!(
            HELP.contains("the cursor and the mouse cannot aim them"),
            "the display-only law rides"
        );
        assert!(
            HELP.contains("the y lives on that console"),
            "where the y lives is the point of the section"
        );
        assert!(
            HELP.contains("says where they live instead") || HELP.contains("says where they live"),
            "the n-walk words point at foreign parks"
        );
        assert!(
            !HELP.contains("approve another console"),
            "no approval promise: the y lives there, not here"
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
            HELP.contains("←/h folds"),
            "the fold aliases h/l are in HELP (←/→ said alone before)"
        );
        assert!(
            HELP.contains("→/l/space unfold"),
            "the fold family's honest split: space never folds — it rides →/l (wave 1444 live walk: space on an open host stepped into the child while the old words promised a fold)"
        );
        assert!(
            HELP.contains("step\n              into the first child"),
            "the →/l/space step-into is spoken (the other half the old compression lost)"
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
    fn help_sells_the_ends_the_walk_actually_has() {
        // Waves 1176–1178 completed the ends dictionary in code (board,
        // tree, hits, pickers); HELP and README are the surfaces an
        // operator actually reads — every bound ends-hand is spoken there
        // (the 853/997 family: bound but unspoken = a dead key to the
        // reader). The [3] disambiguation is the news: there g/G is the
        // card's scroll, and the ends needed their own keys (1178).
        assert!(
            HELP.contains("Home/End ends · n next NEEDS"),
            "the board's ends are spoken where the walk is (1178)"
        );
        assert!(
            HELP.contains("· Home/End ends (the first/last visible row)"),
            "the tree's ends are spoken (1178)"
        );
        assert!(
            HELP.contains("the ROWS' ends are Home/End; g/G is the"),
            "on [3] g/G is the card's scroll, never the walk — said"
        );
        assert!(
            HELP.contains("the hits walk like every list"),
            "both hits modals speak the ends"
        );
        assert!(
            HELP.contains("within the SHOWN set; Home/End are the ends)"),
            "the model picker's letters jump the SHOWN set (1177); Home/End are its ends"
        );
        assert!(
            HELP.contains("g/G its ends"),
            "the dialogs picker's g/G ends are spoken"
        );
        let readme = include_str!("../../../README.md");
        assert!(
            readme.contains("`Home`/`End` ends"),
            "README's key table speaks the ends on the list rows"
        );
        assert!(
            readme.contains("not the rows' walk"),
            "README carries the g/G-is-the-card disambiguation"
        );
        assert!(
            readme.contains("`g`/`G` the list's ends"),
            "README speaks the dialogs picker's g/G ends"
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

    #[test]
    fn help_sells_the_modal_wheel() {
        // Waves 1392+1394: the wheel answers reading modals (scroll in
        // place) and list modals (walk the cursor) — forms stay silent.
        // The mouse hub must sell it where the operator reads gestures.
        assert!(
            HELP.contains("over a\n             modal the wheel works too"),
            "the mouse hub sells the modal wheel"
        );
        assert!(
            HELP.contains("lists walk their cursor — a form never moves"),
            "the hub names both currencies and the form's silence"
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
        // HELP taught ● = working). Wave 1410 added the agent-row
        // aggregate glyph — HELP must say it too, in the same words.
        assert!(
            HELP.contains("agents strip: ↻ autonomous"),
            "the strip mark is documented where the states are"
        );
        assert!(
            HELP.contains("capability, not state"),
            "the line says ↻ is NOT part of the state language"
        );
        assert!(
            HELP.contains("an agent row adds its panes' aggregate glyph"),
            "the wave-1410 aggregate slot is documented"
        );
        assert!(
            HELP.contains("question first) when any pane has been seen"),
            "the aggregate's honest absence is stated"
        );
        assert!(
            HELP.contains("a host row carries its panes' aggregate glyph"),
            "the wave-1411 tree face is documented where the pane glyphs are"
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
        assert_eq!(
            info_footer_segs(5, 18, false, false),
            vec!["esc close".to_string()]
        );
        assert_eq!(
            info_footer_segs(40, 18, false, false),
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

    /// The place contract is advertised (wave 1153): F1 names what a
    /// restart keeps and where it lives — a feature the words don't
    /// sell is a feature the operator can't find. (The phrases ride the
    /// whitespace-flat body: they wrap across hand-wrapped lines.)
    #[test]
    fn help_names_the_restart_place_contract() {
        let help_flat = HELP.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            help_flat.contains("A restart keeps the place"),
            "the Everywhere paragraph sells the restore"
        );
        assert!(
            HELP.contains("<config-dir>/place.json"),
            "the words name where the place lives"
        );
        assert!(
            help_flat.contains("the unsent draft survive"),
            "the draft is part of the promise"
        );
    }

    /// The o-door's words follow the capture law (BACKLOG #77): the
    /// wrapped link opens WHOLE because the pane's capture joins the
    /// wraps — the old seam-walk words are dead, not a promise.
    #[test]
    fn help_sells_the_whole_wrapped_link() {
        let help_flat = HELP.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            help_flat.contains("a pane-wrapped link opens WHOLE"),
            "F1 says the whole wrapped link: {help_flat}"
        );
        assert!(
            !help_flat.contains("the row it sits on"),
            "the per-row workaround is dead words"
        );
        assert!(
            !help_flat.contains("rides the wrap seams"),
            "the seam walk is gone — F1 must not promise it: {help_flat}"
        );
        assert!(
            help_flat.contains("capture joins the wraps"),
            "F1 names the real mechanism: {help_flat}"
        );
    }

    /// The tree's caret speaks the house's one-glyph law (wave 1395, the
    /// 1394 live lesson): the row the cursor holds glows its caret — a
    /// dim ▸/▾ is only the fold. F1 and README sell it where the
    /// operator reads the tree.
    #[test]
    fn help_sells_the_glowing_caret() {
        let help_flat = HELP.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            help_flat.contains("the row the cursor holds glows its caret"),
            "F1 names the glow: {help_flat}"
        );
        assert!(
            help_flat.contains("a dim ▸/▾ is only the fold"),
            "F1 names the fold's dimness: {help_flat}"
        );
        let readme = include_str!("../../../README.md");
        assert!(
            readme.contains("the cursor row's caret glows"),
            "README names the glow"
        );
        assert!(
            readme.contains("a dim `▸`/`▾` is only the fold"),
            "README names the fold's dimness"
        );
    }

    /// The scrollbar thumb drags (herdr's scrollbar): F1 sells the scrub —
    /// the thumb is an affordance, and an affordance that does nothing is
    /// a lie.
    #[test]
    fn help_sells_the_thumb_drag() {
        let help_flat = HELP.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            help_flat.contains("the scrollbar thumb drags"),
            "F1 sells the scrub: {help_flat}"
        );
        assert!(
            help_flat.contains("drag to scrub"),
            "F1 names the verb: {help_flat}"
        );
    }

    /// The scrolled read's words follow the wave-1155 pin: F1 sells the
    /// place-hold (herdr's stays-pinned law) — the badge grows instead of
    /// the text moving.
    #[test]
    fn help_sells_the_scrolled_pin() {
        let help_flat = HELP.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            help_flat.contains("the scrolled read pins its place"),
            "F1 says the pin: {help_flat}"
        );
        assert!(
            help_flat.contains("the distance badge grows instead of the text moving"),
            "the badge is the honest witness, not a silent slide"
        );
    }

    /// The transcript rides the tail (wave 1225, the 1155 family on the
    /// reading surface that watches a live task): F1 sells the follow —
    /// the tail follows a reader who sits on it, scrolling up pins.
    #[test]
    fn help_sells_the_transcripts_tail_ride() {
        let help_flat = HELP.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            help_flat.contains("the tail follows a reader who sits on it"),
            "F1 says the follow: {help_flat}"
        );
        assert!(
            help_flat.contains("scrolling up pins the place"),
            "F1 says the pin: {help_flat}"
        );
    }

    /// The copy mode's words follow the wave-1156 grammar: F1 sells the
    /// word families (small hops classes, big rides paths whole), the
    /// paragraphs, the page chords and the twins.
    #[test]
    fn help_sells_the_copy_mode_grammar() {
        let help_flat = HELP.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            help_flat.contains("W/B/E BIG words"),
            "F1 names the big family: {help_flat}"
        );
        assert!(
            help_flat.contains("w/b/e SMALL words"),
            "F1 names the small family: {help_flat}"
        );
        assert!(
            help_flat.contains("{/} paragraph tops"),
            "F1 sells the paragraph walk: {help_flat}"
        );
        assert!(
            help_flat.contains("ctrl+b/f page · ctrl+u/d half page"),
            "F1 sells the page chords: {help_flat}"
        );
        assert!(
            help_flat.contains("y or ⏎ yank"),
            "F1 sells the yank twin: {help_flat}"
        );
        assert!(
            help_flat.contains("esc or q exit"),
            "F1 sells the exit twin: {help_flat}"
        );
    }
}
