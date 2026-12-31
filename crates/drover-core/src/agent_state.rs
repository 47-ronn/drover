//! P1.2 — agent state from the last lines of a pane's screen.
//!
//! remote-agents reports only what tmux knows (`PaneInfo`: command + dead);
//! whether an agent CLI is *working*, *waiting for you*, or *idle* has to be
//! read off the terminal itself. This is the pure layer: heuristics over the
//! tail of the captured screen, tested on fixtures of real opencode / claude /
//! codex / shell output. Rendering and tracking live in the console's `ui.rs`;
//! the web front's pane poller detects with the same function (one detector,
//! one truth — wave 658).
//!
//! States (backlog P1.2): `●` working · `◐` waiting · `✓` idle · `✝` dead.

/// What a pane is doing right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentState {
    /// Busy: spinner, "esc to interrupt", output actively changing.
    Working,
    /// Needs a human: question, confirmation, permission/approval prompt.
    Waiting,
    /// Nothing happening; sitting at a prompt (or static output).
    Idle,
    /// Pane process exited (tmux dead pane).
    Dead,
}

impl AgentState {
    /// One-cell marker for the pane strip and the tree.
    pub fn icon(self) -> &'static str {
        match self {
            AgentState::Working => "●",
            AgentState::Waiting => "◐",
            AgentState::Idle => "✓",
            AgentState::Dead => "✝",
        }
    }

    /// Short label for the screen title / tests.
    pub fn label(self) -> &'static str {
        match self {
            AgentState::Working => "working",
            AgentState::Waiting => "waiting",
            AgentState::Idle => "idle",
            AgentState::Dead => "dead",
        }
    }

    /// The agent-row aggregate (wave 1410): the one word an agent's panes
    /// speak together — the `\[1\]` sidebar's agent rows carry it, so a question
    /// held on ANOTHER agent is visible from the screen view without
    /// flipping away (herdr's 0.4.2 collapsed-sidebar indicators; the
    /// deferred live pain "агрегат состояний по агенту в стрипе"). The
    /// priority is human attention: a held question outranks a death (a
    /// death spoke loud once — its announce; a question holds until
    /// answered), a death outranks work, work outranks idle. Panes never
    /// seen (`None`) don't vote — an agent whose panes are all unseen says
    /// NOTHING (honest absence, the 153/154 law), never a fake `✓`.
    pub fn aggregate(states: &[Option<AgentState>]) -> Option<AgentState> {
        states
            .iter()
            .flatten()
            .min_by_key(|s| match s {
                AgentState::Waiting => 0,
                AgentState::Dead => 1,
                AgentState::Working => 2,
                AgentState::Idle => 3,
            })
            .copied()
    }
}

/// How many trailing non-empty lines are inspected.
const TAIL_LINES: usize = 12;

/// Spinner braille block (U+2800..=U+28FF) — claude/opencode/codex busy glyphs.
fn is_spinner_char(c: char) -> bool {
    ('\u{2800}'..='\u{28ff}').contains(&c)
}

/// "prompt vs busy-spinner vs question": markers that an agent is busy.
const WORKING_MARKERS: &[&str] = &[
    "esc to interrupt",
    "esc interrupt",
    "esc to stop",
    "ctrl+c to interrupt",
    "ctrl+c to stop",
    "ctrl+c to cancel",
    "ctrl+c to abort",
    "ctrl+c to exit",
    "(working",
    "working…",
    "working...",
    "working on",
    "generating…",
    "generating...",
    "streaming",
    "thinking…",
    "thinking...",
    "running tool",
    "running command",
    "executing",
];

/// Markers that a human is being asked something (confirmation, approval,
/// permission, an open question). Checked BEFORE working markers: a claude
/// permission dialog sits next to "esc to cancel", not "esc to interrupt".
const WAITING_MARKERS: &[&str] = &[
    "(y/n)",
    "[y/n]",
    "(y/n",
    "y/n",
    "yes/no",
    "[yes/no]",
    "y/n]",
    "press enter",
    "press any key",
    "press return",
    "press space",
    "hit enter",
    "do you want",
    "would you like",
    "are you sure",
    "proceed?",
    "continue?",
    "confirm",
    "approve",
    "approval",
    "permission",
    "allow this",
    "allow always",
    "allow execution",
    "apply this change",
    "trust the folder",
    "waiting for user confirmation",
    "needs your input",
    "waiting for input",
    "waiting for your",
    "esc to cancel",
];

/// Shells are not agent CLIs; a shell at a prompt is idle. (Kept separate so
/// callers can tell "no markers in output" from "agent CLI ready".)
pub fn is_shell(command: &str) -> bool {
    matches!(
        command.trim(),
        "" | "bash" | "sh" | "zsh" | "fish" | "dash" | "ksh" | "tcsh" | "csh" | "nu" | "pwsh"
    )
}

/// Last `TAIL_LINES` non-empty lines of the screen.
fn tail(screen: &str) -> Vec<String> {
    let mut lines: Vec<String> = screen
        .lines()
        .map(|l| l.trim_end().to_string())
        .filter(|l| !l.trim().is_empty())
        .collect();
    let keep = lines.len().saturating_sub(TAIL_LINES);
    lines.split_off(keep)
}

/// Pure detector: what is this pane doing, from its last screen lines?
///
/// `screen` is the visible screen (ANSI already stripped by the host);
/// `dead` is tmux's pane-dead flag.
pub fn detect(screen: &str, dead: bool) -> AgentState {
    if dead {
        return AgentState::Dead;
    }
    let tail = tail(screen);
    if tail.is_empty() {
        return AgentState::Idle;
    }
    let lower: Vec<String> = tail.iter().map(|l| l.to_lowercase()).collect();
    let hay = lower.join("\n");

    // 1. Waiting first: a permission dialog also shows a cancel keybind.
    if WAITING_MARKERS.iter().any(|m| hay.contains(m)) {
        return AgentState::Waiting;
    }
    // 2. An unanswered question at the bottom (agent CLIs and shells alike:
    //    `read -p "Continue? "`, claude's question tool, …).
    if let Some(last) = lower.last() {
        if last.trim_end().ends_with('?') {
            return AgentState::Waiting;
        }
    }
    // 3. Busy spinner anywhere in the tail…
    if lower.iter().any(|l| l.chars().any(is_spinner_char)) {
        return AgentState::Working;
    }
    // 4. …or an explicit interrupt keybind / working line.
    if WORKING_MARKERS.iter().any(|m| hay.contains(m)) {
        return AgentState::Working;
    }
    // 5. Everything else: idle. (No marker in a shell spewing output is not
    //    proof of idleness — the caller can upgrade via `detect_active`.)
    AgentState::Idle
}

/// Agent CLIs whose dialogs are their own output: their hay is never
/// filtered. The names are tmux's `pane_current_command` basenames — the
/// real terminal-agent binaries. The founding trio started the list; the
/// rest is the herdr detect-manifest family (their manifest ids ARE the
/// binary names, 2026-06..08) plus the same-shape CLIs the fleet actually
/// installs (aider, crush, goose). Everything else — a plain shell AND a
/// shell pane running a program — filters its typed lines and takes the
/// fresh-prompt override: an unknown AGENT CLI otherwise lies idle (its
/// composer line ends in `>`/`❯`, so the wave-788 shell law reads it as a
/// fresh prompt and buries the question dialog above it — the strip said
/// ✓, the announce never fired, ctrl+n walked past).
fn is_agent_cli(command: &str) -> bool {
    const AGENT_CLIS: &[&str] = &[
        // The founding trio (wave 2).
        "opencode",
        "claude",
        "codex",
        // The herdr detect-manifest family: their ids are the binaries.
        "gemini",
        "qwen",
        "amp",
        "grok",
        "droid",
        "kimi",
        "kiro",
        "kilo",
        "cline",
        "copilot",
        "cursor-agent",
        "antigravity",
        "hermes",
        "pi",
        "muse",
        "maki",
        "letta",
        "devin",
        // The same shape, real installs, no manifest upstream.
        "aider",
        "crush",
        "goose",
    ];
    AGENT_CLIS.contains(&command.trim())
}

/// Lines a shell prefixed with its prompt: the operator's TYPING, not the
/// program's output. A line carrying a prompt char ($ # % > ❯) on the END
/// of one of its first tokens is echoed input — dropped before marker
/// matching (wave 790, found live: typing `grep 'approve' …` made the
/// strip hold ◐ and even ANNOUNCE a question for the whole silent run of
/// the command — the question lived in the command's own echo). Four
/// tokens is enough for one- and multi-part prompts alike
/// (`kkk@host:~/dir$ cmd`, `kkk@host ~/dir $ cmd`).
///
/// The gate is NOT-a-agent-CLI, not is-shell: tmux's
/// `pane_current_command` follows the FOREGROUND program — a shell pane
/// running `grep`/`sleep` reports command="sleep", and an is-shell gate
/// silently turned the filter off mid-run (the second live repro of the
/// same hour). Agent CLIs are named exactly because their own menus
/// ("❯ 1. Yes") must keep their hay.
fn is_typed_line(line: &str) -> bool {
    // split_whitespace already skips leading whitespace (clippy
    // trim_split_whitespace).
    line.split_whitespace().take(4).any(|tok| {
        tok.chars()
            .last()
            .is_some_and(|c| matches!(c, '$' | '#' | '%' | '>' | '❯'))
    })
}

/// `detect` + activity tracking. Pure, tested. `command` is tmux's
/// `pane_current_command`. `changed` = screen text differs from last sample.
///  * screen changed since last sample → working (output streaming);
///  * a plain shell NOT sitting at its prompt (and showing no marker) →
///    working (`sleep 5`, `make`, `htop`… run silently);
///  * dead and waiting always win.
///
/// For anything that is NOT an agent CLI the marker scan runs on the
/// screen WITHOUT its typed lines (the echo of your commands): the
/// question must be the program's word, not the operator's.
/// `shell_at_prompt` still reads the RAW screen — the fresh prompt is
/// the decisive word (wave 788), and the prompt line itself is typed
/// text. Agent CLIs keep the full hay: their dialogs are their own
/// output.
pub fn detect_active(screen: &str, command: &str, dead: bool, changed: bool) -> AgentState {
    let spoken = if is_agent_cli(command) {
        screen.to_string()
    } else {
        let filtered: Vec<&str> = screen.lines().filter(|l| !is_typed_line(l)).collect();
        if filtered.is_empty() {
            String::new()
        } else {
            filtered.join("\n")
        }
    };
    match detect(&spoken, dead) {
        // anything that is not an agent CLI and sits at a fresh prompt is
        // idle — even when an OLD question is still visible above it
        // (wave 788, found live: after `y` the strip held ◐ forever,
        // because the answered question stayed in the screen history and
        // the hay-wide waiting markers kept matching). The fresh prompt is
        // the decisive word: the answer was taken. Agent CLIs keep the
        // hay-wide markers — their dialogs sit mid-screen with their own
        // chrome below. Wave 790: the gate is not-is-shell because tmux's
        // pane_current_command follows the foreground program — a pane
        // running `sleep` reports command="sleep" the very moment the
        // prompt is back.
        AgentState::Waiting | AgentState::Idle
            if !is_agent_cli(command) && shell_at_prompt(screen) =>
        {
            AgentState::Idle
        }
        // …otherwise output streaming (`changed`) or a silently running
        // command (not at a prompt) means working.
        AgentState::Idle if changed => AgentState::Working,
        AgentState::Idle if !is_agent_cli(command) => AgentState::Working,
        other => other,
    }
}

/// Shell prompt endings at the bottom of the screen ($ / # / % / > / ❯).
fn shell_at_prompt(screen: &str) -> bool {
    let last = match tail(screen).last() {
        Some(l) => l.trim_end().to_string(),
        None => return true, // nothing on screen: nothing running
    };
    last.ends_with('$')
        || last.ends_with('#')
        || last.ends_with('%')
        || last.ends_with('>')
        || last.ends_with('❯')
        || last.is_empty()
}

/// The announce's last mile (waves 787–791): the toast says WHERE a question
/// is held — `◐ ra:shell.0 (kkk) waits for you` — and one key should take
/// you there. Pure walk over the strip's own data (`Option<AgentState>` per
/// pane, `None` = never peeked yet): the next pane AFTER `from` (wrapping)
/// whose state is `Waiting`. The aimed pane itself matches only when nothing
/// else waits — the cursor lands where it already is (an honest snap) rather
/// than the console claiming "no waiting panes" while `◐` sits on the very
/// pane you watch. `None` = nobody waits: the honest-empty answer.
pub fn next_waiting(states: &[Option<AgentState>], from: usize) -> Option<usize> {
    if states.is_empty() {
        return None;
    }
    let from = from.min(states.len() - 1);
    (1..=states.len())
        .map(|step| (from + step) % states.len())
        .find(|&i| states[i] == Some(AgentState::Waiting))
}

/// Should the console ANNOUNCE this pane's transition — and if so, which
/// state took over? (waves 787/789) The waiting state is on the strip and
/// the tree, but an operator deep in a workflow or watching another pane
/// never looks there — the pane that holds a question for them must
/// speak, the same drover rule as the needs-you transition (P1.3), pane
/// edition. And the pane that DIED speaks louder: a workflow waiting on
/// it would otherwise stall silently for hours before anyone looks.
/// Pure policy:
///  * `watching` panes never announce — the operator is looking at that
///    very screen, the question/the frozen screen is already in front of
///    them;
///  * a FIRST sighting is never news (the same seed rule as `seen_wf`:
///    a pane that was already waiting — or already gone — before we ever
///    peeked it shows its glyph from the first frame; announcing on boot
///    would re-tell history);
///  * only the *transition* speaks once — waiting→waiting (even with
///    fresh text) is the same transition, dead→dead never repeats, and a
///    new question after an answered one (`waiting→idle→waiting`) is
///    news again;
///  * only two states speak: `Some(Waiting)` (quiet) and `Some(Dead)`
///    (loud) — working/idle churn is the background of the product.
pub fn announce_transition(
    prev: Option<AgentState>,
    now: AgentState,
    watching: bool,
) -> Option<AgentState> {
    if watching || prev.is_none() || prev == Some(now) {
        return None;
    }
    match now {
        AgentState::Waiting | AgentState::Dead => Some(now),
        _ => None,
    }
}

// ── tests ──────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    // Fixtures shaped like real captures (tmux capture-pane, ANSI stripped).

    /// opencode idle at its input box (no interrupt keybind at idle).
    const OPENCODE_IDLE: &str = "\
 ┃
 ┃
 ┃  Build  ▾
 ┃  kimi-k2   opencode
 ┃
 ╹
  OpenCode 1.0 · ~/dev/drover
 tab agents  ctrl+p commands";

    /// opencode busy (`esc interrupt` in the footer).
    const OPENCODE_WORKING: &str = "\
 Reading crates/drover-tui/src/ui.rs

 ┃
 ┃  Build  ▾
 ┃  kimi-k2   opencode
 ┃
 ╹
 esc interrupt";

    /// claude busy with a spinner + interrupt hint.
    const CLAUDE_WORKING: &str = "\
⏺ Running tests

✻ Pondering… (12s · esc to interrupt)
──────────────────────────────────────
> ";

    /// claude permission dialog: needs a human; `esc to cancel`, not interrupt.
    const CLAUDE_WAITING: &str = "\
Do you want to make this edit to ui.rs?

❯ 1. Yes
  2. Yes, and don't ask again this session
  3. No, and tell Claude what to do differently (esc)

esc to cancel";

    /// codex busy.
    const CODEX_WORKING: &str = "\
• Working (23s • esc to interrupt)
";

    /// plain shell idle at prompt.
    const SHELL_IDLE: &str = "\
kkk@host ~/dev/drover $ ls
README.md  crates
kkk@host ~/dev/drover $";

    /// shell asking for confirmation.
    const SHELL_WAITING: &str = "\
kkk@host ~/dev/drover $ rm -i old.txt
rm: remove regular file 'old.txt'?";

    /// agent asking an open question at the bottom.
    const AGENT_QUESTION: &str = "\
I can refactor this two ways.

Should I keep the public API stable?";

    /// gemini-style tool confirmation: the dialog words ride mid-screen
    /// while the COMPOSER stays visible at the bottom (`>` line — qwen and
    /// gemini keep their input box through everything, their manifests say
    /// so). Before the 1149 widening this pane was classified by the SHELL
    /// rules: the composer line read as a fresh prompt and the question
    /// above it was buried — false idle on a question.
    const GEMINI_CONFIRM: &str = "\
│ Editing src/main.rs
│
│ Allow execution of: cargo test
│
│ ❯ Yes, allow once
│   Yes, allow always
│   No (esc)

> type your message";

    /// qwen's status phrase (their manifest: "Waiting for user
    /// confirmation...") with the composer still visible.
    const QWEN_CONFIRM: &str = "\
⠋ Reading repository...
● Analyzing changes

Waiting for user confirmation...
> ";

    /// An unknown agent CLI mid-stream (no markers at all): the composer
    /// line is the ONLY thing on screen. The shell law must NOT read it
    /// as a fresh prompt — but while the screen keeps changing the
    /// activity rule speaks (working); settled, an unknown CLI at its
    /// composer stays honest-idle (no evidence either way).
    const UNKNOWN_COMPOSER: &str = "> ";

    #[test]
    fn opencode_idle_is_idle() {
        assert_eq!(detect(OPENCODE_IDLE, false), AgentState::Idle);
    }

    #[test]
    fn opencode_busy_esc_interrupt_is_working() {
        assert_eq!(detect(OPENCODE_WORKING, false), AgentState::Working);
    }

    #[test]
    fn claude_spinner_and_esc_to_interrupt_is_working() {
        assert_eq!(detect(CLAUDE_WORKING, false), AgentState::Working);
    }

    #[test]
    fn braille_spinner_alone_is_working() {
        assert_eq!(detect("doing things\n⠋", false), AgentState::Working);
        assert_eq!(detect("⠙ fetching", false), AgentState::Working);
    }

    #[test]
    fn claude_permission_dialog_is_waiting_not_working() {
        // The dialog mentions "esc to cancel"; working needs "esc to interrupt".
        assert_eq!(detect(CLAUDE_WAITING, false), AgentState::Waiting);
    }

    #[test]
    fn codex_working() {
        assert_eq!(detect(CODEX_WORKING, false), AgentState::Working);
    }

    #[test]
    fn shell_at_prompt_is_idle() {
        assert_eq!(detect(SHELL_IDLE, false), AgentState::Idle);
    }

    #[test]
    fn shell_question_is_waiting_input() {
        assert_eq!(detect(SHELL_WAITING, false), AgentState::Waiting);
    }

    #[test]
    fn confirmation_variants_are_waiting() {
        for s in [
            "Continue? [y/n]",
            "Overwrite? (y/n)",
            "Really? (yes/no)",
            "Press enter to continue",
            "Do you want to proceed?",
            "Permission required: run `cargo test`?",
            "1. Approve  2. Reject",
        ] {
            assert_eq!(detect(s, false), AgentState::Waiting, "case: {s}");
        }
    }

    #[test]
    fn open_question_at_bottom_is_waiting() {
        assert_eq!(detect(AGENT_QUESTION, false), AgentState::Waiting);
    }

    #[test]
    fn dead_pane_is_dead() {
        assert_eq!(detect("anything", true), AgentState::Dead);
        // even with working markers on screen
        assert_eq!(detect(CLAUDE_WORKING, true), AgentState::Dead);
    }

    #[test]
    fn empty_screen_is_idle() {
        assert_eq!(detect("", false), AgentState::Idle);
        assert_eq!(detect("\n\n   \n", false), AgentState::Idle);
    }

    #[test]
    fn markers_match_case_insensitively() {
        assert_eq!(detect("ESC TO INTERRUPT", false), AgentState::Working);
        assert_eq!(detect("ARE YOU SURE?", false), AgentState::Waiting);
    }

    #[test]
    fn question_inside_output_only_counts_at_the_bottom() {
        // a '?' in scrollback with a fresh prompt after it is not waiting
        let s = "What is this?\nsome answer text\nkkk@host $";
        assert_eq!(detect(s, false), AgentState::Idle);
    }

    #[test]
    fn activity_upgrades_idle_to_working_but_not_waiting_or_dead() {
        // output streaming (not at a prompt): working
        assert_eq!(
            detect_active("kkk@host $\ntick 1", "bash", false, true),
            AgentState::Working
        );
        // shell back at prompt, even if it just redrew: idle
        assert_eq!(
            detect_active(SHELL_IDLE, "bash", false, true),
            AgentState::Idle
        );
        assert_eq!(
            detect_active(SHELL_IDLE, "bash", false, false),
            AgentState::Idle
        );
        // waiting / dead always win
        assert_eq!(
            detect_active(CLAUDE_WAITING, "claude", false, true),
            AgentState::Waiting
        );
        assert_eq!(detect_active("x", "bash", true, true), AgentState::Dead);
    }

    #[test]
    fn silent_shell_command_is_working() {
        // no markers, no output, but NOT at a prompt → running
        let s = "kkk@host ~/dev/drover $ sleep 5";
        assert_eq!(detect_active(s, "bash", false, false), AgentState::Working);
        // …while the same shape on an agent CLI (not a shell) stays idle
        assert_eq!(detect_active(s, "opencode", false, false), AgentState::Idle);
    }

    #[test]
    fn an_answered_question_under_a_fresh_prompt_is_idle_not_waiting() {
        // Wave 788, the live shape: the question AND its answer stay in the
        // screen history, the shell is back at its prompt — the pane is not
        // waiting, whatever the hay-wide markers say.
        let answered = "\
kkk@host ~/dev/drover $ read -p 'approve? [y/n]' x
approve? [y/n]y
got=y
kkk@host ~/dev/drover $";
        assert_eq!(
            detect(answered, false),
            AgentState::Waiting,
            "the raw detector still sees the marker — detect_active is the judge"
        );
        assert_eq!(
            detect_active(answered, "bash", false, false),
            AgentState::Idle
        );
        // an agent CLI on the SAME screen keeps its dialog detection: the
        // chrome below the question is its own, not a shell prompt.
        assert_eq!(
            detect_active(answered, "opencode", false, false),
            AgentState::Waiting
        );
    }

    #[test]
    fn a_question_at_the_bottom_of_a_script_still_waits() {
        // The guard must not overreach: a shell question that is the LAST
        // thing on screen (no prompt came back) is still waiting on you.
        let live = "\
kkk@host ~/dev/drover $ ./release-checks
Continue? [y/n]";
        assert_eq!(
            detect_active(live, "bash", false, false),
            AgentState::Waiting
        );
    }

    #[test]
    fn the_typed_command_line_does_not_make_a_question() {
        // Wave 790, the live shape: the operator's own echo carries the
        // marker — the command is RUNNING, not asking. The typed line (and
        // the prompt line itself) leave the hay; the shell is working.
        let running = "\
kkk@host ~/dev/drover $ grep 'approve' todo.txt";
        let typed = "\
kkk@host ~/dev/drover $ grep 'approve' todo.txt
kkk@host ~/dev/drover $";
        // running (not at a prompt, no program output): working — the
        // announce policy sees Working, never a false question.
        assert_eq!(
            detect_active(running, "bash", false, false),
            AgentState::Working
        );
        // the typed line is gone, the prompt came back: idle — not ◐.
        assert_eq!(detect_active(typed, "bash", false, false), AgentState::Idle);
        // an agent CLI keeps its full hay: the marker still counts there.
        assert_eq!(
            detect_active(running, "opencode", false, false),
            AgentState::Waiting
        );
    }

    #[test]
    fn the_running_program_does_not_ungate_the_typed_echo() {
        // Found live (wave 790, second repro of the same hour): tmux's
        // pane_current_command follows the FOREGROUND program — a shell
        // pane running `grep`/`sleep` reports command="sleep", and an
        // is_shell gate silently turned the typed-line filter OFF: the
        // operator's own echo held ◐ and announced a question mid-run.
        // The filter gates on not-an-agent-CLI instead.
        let typed = "kkk@kkk:~/dev/drover$ grep 'approve' /etc/hostname; sleep 8; echo second-run";
        assert_eq!(
            detect_active(typed, "sleep", false, false),
            AgentState::Working
        );
        assert_eq!(
            detect_active(typed, "grep", false, false),
            AgentState::Working
        );
        // an agent CLI's own screen keeps its full hay.
        assert_eq!(
            detect_active(typed, "opencode", false, false),
            AgentState::Waiting
        );
    }

    #[test]
    fn the_programs_own_question_still_waits() {
        // The filter drops the OPERATOR's lines — a question the program
        // PRINTED (no prompt prefix) waits as before.
        let asked = "\
kkk@host ~/dev/drover $ ./release-checks
1 of 3 checks failed. Approve the retry?";
        assert_eq!(
            detect_active(asked, "bash", false, false),
            AgentState::Waiting
        );
    }

    #[test]
    fn shell_detection() {
        assert!(is_shell("bash"));
        assert!(is_shell("sh"));
        assert!(!is_shell("opencode"));
        assert!(!is_shell("claude"));
    }

    #[test]
    fn the_waiting_transition_announces_once_per_transition() {
        // working → waiting: the pane just took the question — announce.
        assert_eq!(
            announce_transition(Some(AgentState::Working), AgentState::Waiting, false),
            Some(AgentState::Waiting)
        );
        // idle → waiting: same news, announce.
        assert_eq!(
            announce_transition(Some(AgentState::Idle), AgentState::Waiting, false),
            Some(AgentState::Waiting)
        );
        // waiting → waiting (fresh text, same transition): silence.
        assert_eq!(
            announce_transition(Some(AgentState::Waiting), AgentState::Waiting, false),
            None
        );
        // answered, then a new question: news again.
        assert_eq!(
            announce_transition(Some(AgentState::Idle), AgentState::Waiting, false),
            Some(AgentState::Waiting)
        );
        // not waiting at all: nothing to say.
        assert_eq!(
            announce_transition(Some(AgentState::Working), AgentState::Working, false),
            None
        );
    }

    #[test]
    fn the_death_transition_announces_loud_and_never_repeats() {
        // working → dead: the pane just died under a live workflow — the
        // loudest news the strip has.
        assert_eq!(
            announce_transition(Some(AgentState::Working), AgentState::Dead, false),
            Some(AgentState::Dead)
        );
        // waiting → dead: the question died with the pane — still news.
        assert_eq!(
            announce_transition(Some(AgentState::Waiting), AgentState::Dead, false),
            Some(AgentState::Dead)
        );
        // dead → dead: the same death, silence.
        assert_eq!(
            announce_transition(Some(AgentState::Dead), AgentState::Dead, false),
            None
        );
        // dead → working (a new pane reusing the target after the prune):
        // working churn never speaks.
        assert_eq!(
            announce_transition(Some(AgentState::Dead), AgentState::Working, false),
            None
        );
    }

    #[test]
    fn the_first_sighting_and_the_watched_pane_never_announce() {
        // First sighting (no previous state): the glyph on the strip
        // already speaks from the first frame — boot history is not news,
        // waiting or dead alike.
        assert_eq!(announce_transition(None, AgentState::Waiting, false), None);
        assert_eq!(announce_transition(None, AgentState::Dead, false), None);
        // The pane the screen view aims at: the question (or the frozen
        // screen) is already in front of the operator — announcing would
        // be noise.
        assert_eq!(
            announce_transition(Some(AgentState::Working), AgentState::Waiting, true),
            None
        );
        assert_eq!(
            announce_transition(Some(AgentState::Working), AgentState::Dead, true),
            None
        );
    }

    #[test]
    fn next_waiting_walks_the_marks_and_wraps() {
        use AgentState::{Dead, Idle, Waiting, Working};
        let states = [
            Some(Idle),
            Some(Waiting), // ← the question
            Some(Working),
            None, // never peeked yet: not waiting, not lying either
        ];
        // from the aimed pane 0: the next ◐ is 1.
        assert_eq!(next_waiting(&states, 0), Some(1));
        // from the pane AFTER the question: it wraps past the tail to 1.
        assert_eq!(next_waiting(&states, 2), Some(1));
        // from the question itself: the next OTHER waiting — none — so the
        // walk lands back on the aimed pane (honest snap, no lying toast).
        assert_eq!(next_waiting(&states, 1), Some(1));
        // Two questions: the walk visits them in order, not the aimed one.
        let two = [Some(Waiting), Some(Idle), Some(Waiting)];
        assert_eq!(next_waiting(&two, 0), Some(2));
        assert_eq!(next_waiting(&two, 2), Some(0));
        // A dead pane never counts: death is loud elsewhere, the walk is
        // for questions.
        let dead = [Some(Dead), Some(Idle)];
        assert_eq!(next_waiting(&dead, 0), None);
        // Nobody waits at all / nothing to walk: honest-empty.
        let none = [Some(Idle), Some(Working), None];
        assert_eq!(next_waiting(&none, 1), None);
        assert_eq!(next_waiting(&[], 0), None);
    }

    /// The wave-1149 widening: the gate carries the herdr manifest family
    /// (ids = binary names) plus the same-shape installs. Every listed
    /// name takes the agent path (full hay, no fresh-prompt override);
    /// shells and anonymous programs do not.
    #[test]
    fn the_agent_cli_gate_carries_the_manifest_family() {
        for cli in [
            "opencode",
            "claude",
            "codex",
            "gemini",
            "qwen",
            "amp",
            "grok",
            "droid",
            "kimi",
            "kiro",
            "kilo",
            "cline",
            "copilot",
            "cursor-agent",
            "antigravity",
            "hermes",
            "pi",
            "muse",
            "maki",
            "letta",
            "devin",
            "aider",
            "crush",
            "goose",
        ] {
            assert!(
                is_agent_cli(cli),
                "{cli} must take the agent path (full hay, no prompt override)"
            );
        }
        // The non-agents stand: shells, the anonymous foreground program,
        // the empty command.
        for not in ["bash", "sh", "zsh", "fish", "sleep", "grep", "vim", ""] {
            assert!(
                !is_agent_cli(not),
                "{not:?} must keep the shell/program rules"
            );
        }
    }

    /// THE fix: composer-visible CLIs (gemini/qwen keep their input box
    /// through everything — their manifests say so) must not be buried by
    /// the fresh-prompt law. Pre-1149 the composer's `> ` bottom read as a
    /// fresh shell prompt and the confirmation above it was forced idle:
    /// the strip said ✓, the announce never fired, ctrl+n walked past.
    #[test]
    fn composer_visible_clis_are_not_buried_by_the_fresh_prompt() {
        assert_eq!(
            detect_active(QWEN_CONFIRM, "qwen", false, false),
            AgentState::Waiting,
            "the composer line is the CLI's own chrome, not a shell prompt"
        );
        assert_eq!(
            detect_active(GEMINI_CONFIRM, "gemini", false, false),
            AgentState::Waiting,
            "allow-execution dialog + composer: the dialog decides"
        );
        // Settled and silent (changed=false): the gate still says the
        // composer CLI is an agent — no prompt override, and the dialog
        // markers hold.
        assert_eq!(
            detect_active(QWEN_CONFIRM, "qwen", false, false),
            detect_active(QWEN_CONFIRM, "qwen", false, true),
            "changed must not matter once a dialog marker matched"
        );
    }

    /// The shell laws stand unmoved (788/790): a fresh shell prompt still
    /// buries an old question for SHELLS, and a silent unknown program is
    /// still working. The widening gave agent CLIs their own path — it
    /// took nothing from the shell's.
    #[test]
    fn the_shell_fresh_prompt_still_wins_for_shells() {
        // The SAME qwen screen, run under a shell: the composer line ends
        // in `> ` — a fresh prompt, the answer was taken, idle (the 788
        // law is the shell's truth, not a lie).
        assert_eq!(
            detect_active(QWEN_CONFIRM, "bash", false, false),
            AgentState::Idle
        );
        // A composer-only screen under a shell: idle settled…
        assert_eq!(
            detect_active(UNKNOWN_COMPOSER, "bash", false, false),
            AgentState::Idle
        );
        // …and the fresh prompt stays decisive even mid-change (the 788
        // law: the prompt is the answer — the shell echoed and returned;
        // streaming-working needs a NON-prompt screen, the existing pins
        // hold that half).
        assert_eq!(
            detect_active(UNKNOWN_COMPOSER, "bash", false, true),
            AgentState::Idle
        );
    }

    /// The evidence-backed phrases (herdr's gemini/qwen manifests) that
    /// the generic tables missed: each alone is a waiting word.
    #[test]
    fn the_manifest_phrases_are_waiting_markers() {
        for phrase in [
            "│ Allow execution of: cargo test",
            "│ Apply this change",
            "Do you trust the folder?",
            "Waiting for user confirmation...",
        ] {
            assert_eq!(
                detect(phrase, false),
                AgentState::Waiting,
                "{phrase:?} alone must speak for the human"
            );
        }
    }

    /// The agent-row aggregate (wave 1410): the held question outranks
    /// everything — the sidebar glance must answer "who asks me" before
    /// anything else the host does.
    #[test]
    fn the_agent_row_aggregate_puts_the_held_question_first() {
        use AgentState::{Dead, Idle, Waiting, Working};
        assert_eq!(
            AgentState::aggregate(&[Some(Working), Some(Dead), Some(Waiting)]),
            Some(Waiting)
        );
        // A death outranks work (the work a dead pane did is gone), but
        // not a question.
        assert_eq!(
            AgentState::aggregate(&[Some(Working), Some(Dead)]),
            Some(Dead)
        );
        // Work outranks idle.
        assert_eq!(
            AgentState::aggregate(&[Some(Idle), Some(Working)]),
            Some(Working)
        );
        // All idle — the honest ✓.
        assert_eq!(AgentState::aggregate(&[Some(Idle), Some(Idle)]), Some(Idle));
        // A dead pane + nothing else speaks the death.
        assert_eq!(AgentState::aggregate(&[Some(Dead)]), Some(Dead));
    }

    /// Unseen panes don't vote (the 153/154 law): an agent whose panes
    /// are all unseen says NOTHING — a fake `✓` would promise a calm the
    /// console has not looked at yet.
    #[test]
    fn the_agent_row_aggregate_says_nothing_without_a_seen_pane() {
        use AgentState::{Dead, Idle, Waiting};
        assert_eq!(AgentState::aggregate(&[]), None);
        assert_eq!(AgentState::aggregate(&[None, None]), None);
        // The seen panes still speak through the unseen ones.
        assert_eq!(
            AgentState::aggregate(&[None, Some(Waiting), None]),
            Some(Waiting)
        );
        assert_eq!(AgentState::aggregate(&[Some(Idle), None]), Some(Idle));
        assert_eq!(AgentState::aggregate(&[None, Some(Dead)]), Some(Dead));
    }
}
