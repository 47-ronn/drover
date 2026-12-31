//! The workflow model — "chains v2" semantics.
//!
//! A workflow is a bounded contract:
//!
//! ```text
//! when [some|all] of these source tasks finish,
//!   [maybe: wait for a human to approve,]
//!   dispatch this prompt to that host,
//!   [maybe: verify with a shell command there —
//!     and while the check fails and iterations remain, dispatch again,]
//! end with exactly one named ending.
//! ```
//!
//! Every ending is explicit (`Ending`): a workflow can not silently vanish —
//! it either succeeds (`done`), was never going to fire (`no-op`), lost a
//! required source (`blocked`), its runner failed (`failed`), burned its
//! iteration budget (`exhausted`), was parked too long / lost its fleet
//! (`stalled`), or was killed (`cancelled`).
//!
//! State machine (stringly in `SQLite`, ranked in [`state_rank`]):
//! `armed → [needs_human → approved] → fired → verifying → ended:<ending>`.

use serde::{Deserialize, Serialize};

/// One source condition: "task `task` on host `agent` reaching a terminal state".
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SourceRef {
    pub agent: String,
    pub task: String,
}

/// Join semantics over the sources.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Join {
    /// Fire when ALL sources are terminal (AND-join / fork-join barrier).
    All,
    /// Fire on the FIRST terminal source (ANY-join / race); the winner rides
    /// into the follow-up context, later terminals are ignored.
    Any,
}

impl Join {
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "all" => Some(Join::All),
            "any" => Some(Join::Any),
            _ => None,
        }
    }
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Join::All => "all",
            Join::Any => "any",
        }
    }
}

/// The post-follow-up verification step: a shell command on a host. `exit 0`
/// ends the workflow `done`; anything else consumes an iteration (and once
/// the budget is spent, ends it `exhausted`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VerifyStep {
    /// Host to run the command on (usually the destination).
    pub agent: String,
    /// The shell command; exit code 0 = verified.
    pub command: String,
}

/// The workflow's named endings. Terminal, exhaustive, stable strings on the
/// wire/store (`ended:done`, …).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Ending {
    /// Follow-up finished and (if set) the verify command passed.
    Done,
    /// Never fired: the join could not be met in a way that means work.
    NoOp,
    /// A required source ended failed (ALL-join) — the barrier is broken.
    Blocked,
    /// The destination runner itself failed.
    Failed,
    /// The verify command kept failing until the iteration budget ran out.
    Exhausted,
    /// Parked at the gate / lost its fleet for too long (v0: not auto-set).
    Stalled,
    /// Killed by a human.
    Cancelled,
}

impl Ending {
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Ending::Done => "done",
            Ending::NoOp => "no-op",
            Ending::Blocked => "blocked",
            Ending::Failed => "failed",
            Ending::Exhausted => "exhausted",
            Ending::Stalled => "stalled",
            Ending::Cancelled => "cancelled",
        }
    }
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "done" => Some(Ending::Done),
            "no-op" | "noop" => Some(Ending::NoOp),
            "blocked" => Some(Ending::Blocked),
            "failed" => Some(Ending::Failed),
            "exhausted" => Some(Ending::Exhausted),
            "stalled" => Some(Ending::Stalled),
            "cancelled" => Some(Ending::Cancelled),
            _ => None,
        }
    }
    /// A happy end? `done` is the only one — `no-op` is at least harmless.
    #[must_use]
    pub fn is_success(&self) -> bool {
        matches!(self, Ending::Done | Ending::NoOp)
    }

    /// The machine's own verdict that the loop broke and the hand is
    /// required: the runner died (`failed`), the verify budget ran out
    /// (`exhausted`), a required source died under an ALL-join
    /// (`blocked`), or progress stopped for too long (`stalled`). NOT a
    /// break: `done`/`no-op` (forward or calm), `cancelled` — a human's
    /// verdict, the hand already spoke. The console rings its
    /// out-of-band pulse exactly on these (the 973 family's fourth
    /// carrier; one meaning per signal).
    #[must_use]
    pub fn is_break(&self) -> bool {
        matches!(
            self,
            Ending::Failed | Ending::Exhausted | Ending::Blocked | Ending::Stalled
        )
    }
}

/// Live states of a workflow. `Ended` is terminal; everything else can still
/// move. Stored stringly (`as_str`) with a monotone rank (see [`state_rank`]).
#[derive(Debug, Clone, PartialEq)]
pub enum WfState {
    /// Waiting for the source join.
    Armed,
    /// Sources joined; parked until a human approves (`require_gate`).
    NeedsHuman { reason: String },
    /// Human approved; the next tick dispatches.
    Approved,
    /// Follow-up dispatched on the destination; polling its task.
    Fired,
    /// Destination finished; running the verify command.
    Verifying,
    /// Terminal.
    Ended { ending: Ending },
}

impl WfState {
    /// Wire/store form. Kept lowercase and stable.
    #[must_use]
    pub fn as_str(&self) -> String {
        match self {
            WfState::Armed => "armed".into(),
            WfState::NeedsHuman { reason } => {
                if reason.is_empty() {
                    "needs_human".into()
                } else {
                    format!("needs_human:{reason}")
                }
            }
            WfState::Approved => "approved".into(),
            WfState::Fired => "fired".into(),
            WfState::Verifying => "verifying".into(),
            WfState::Ended { ending } => format!("ended:{}", ending.as_str()),
        }
    }

    /// Parse a stored state string. Unknown text → `None` (callers treat as
    /// corrupt and keep the local copy).
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        let (head, rest) = match s.split_once(':') {
            Some((h, r)) => (h, r),
            None => (s, ""),
        };
        match head.trim() {
            "armed" => Some(WfState::Armed),
            "needs_human" => Some(WfState::NeedsHuman {
                reason: rest.to_string(),
            }),
            "approved" => Some(WfState::Approved),
            "fired" => Some(WfState::Fired),
            "verifying" => Some(WfState::Verifying),
            // `rest` carries the ending: "done" | "no-op" | …
            "ended" => Ending::parse(rest).map(|ending| WfState::Ended { ending }),
            _ => None,
        }
    }

    /// Terminal?
    #[must_use]
    pub fn is_ended(&self) -> bool {
        matches!(self, WfState::Ended { .. })
    }
}

/// Monotone rank for store transitions: a stored state may only move to the
/// SAME or a LATER rank; `ended:*` all share the top so one ending can replace
/// another (both are final, the newest wins). A string this state machine
/// cannot parse ranks lowest so it can never overwrite a live state — the
/// WHOLE string must parse, not just the head: `ended:bogus` looked like an
/// ending (head `ended`, rank 6) while no reader could parse the row again
/// (the wave-1359 find; the old rank keyed on the head only and broke the
/// promise for exactly the half-known shape).
#[must_use]
pub fn state_rank(s: &str) -> i64 {
    if WfState::parse(s).is_none() {
        return i64::MIN;
    }
    let (head, _) = match s.split_once(':') {
        Some((h, r)) => (h, r),
        None => (s, ""),
    };
    match head.trim() {
        "armed" => 1,
        "needs_human" => 2,
        "approved" => 3,
        "fired" => 4,
        "verifying" => 5,
        "ended" => 6,
        _ => i64::MIN,
    }
}

/// A workflow (chain v2). See the module docs for the contract.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Workflow {
    /// Unique id (uuid, chosen at `arm` time).
    pub id: String,
    /// Human label (shows on the board).
    pub name: String,
    /// Source conditions.
    pub sources: Vec<SourceRef>,
    /// Join semantics over `sources`.
    pub join: Join,
    /// Host that receives the follow-up.
    pub dst_agent: String,
    /// The follow-up prompt; source results are prepended as context.
    pub prompt: String,
    /// Optional verify step (see [`VerifyStep`]).
    pub verify: Option<VerifyStep>,
    /// Max dispatches of the follow-up (≥1). 1 = single pass, no retry loop.
    pub max_iterations: u32,
    /// Park at `needs_human` after the join, before the first dispatch.
    pub require_gate: bool,
    /// Live state (stringly in the store).
    pub state: String,
    /// Dispatches so far (counts the current `fired` one).
    pub iterations: u32,
    /// Follow-up task id on `dst_agent` once dispatched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fired_task: Option<String>,
    /// Free-form note (progress, errors, verify tails…).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Created timestamp (Unix ms).
    pub created_at: u64,
    /// Last state-transition timestamp (Unix ms) — drives the stalled check
    /// ([`crate::engine`]): a workflow that sits in a *waiting* state (armed /
    /// approved / fired / verifying) without progress for too long ends
    /// `stalled`. `needs_human` is exempt — a human holds it, deliberately.
    #[serde(default)]
    pub state_changed_at: u64,
    /// Wake condition (drover): a deadline (Unix ms) after arming — when it
    /// passes, the join is considered MET even if the sources are not all
    /// terminal (whatever finished rides along in the context; a workflow with
    /// no sources + a wake is a pure timer). `None` = sleep until the sources
    /// settle, however long that takes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wake_at: Option<u64>,
    /// The word the host used for the fired task at the last poll
    /// (`queued` / `running`) — `None` = not probed yet, cleared on
    /// re-dispatch. Display honesty (the wave-735 live find): the row says
    /// `fired`, this says whether the host has STARTED it — a serialized
    /// companion reads as stuck without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fired_task_status: Option<String>,
}

impl Workflow {
    /// The state as parsed model (corrupt string → `Armed` is NOT assumed;
    /// callers that get `None` must keep the row untouched).
    #[must_use]
    pub fn state_of(&self) -> Option<WfState> {
        WfState::parse(&self.state)
    }
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.state_of().is_some_and(|s| !s.is_ended())
    }
    #[must_use]
    pub fn is_needs_human(&self) -> bool {
        matches!(self.state_of(), Some(WfState::NeedsHuman { .. }))
    }
}

/// Build the prompt actually dispatched to the destination: a header naming
/// the workflow, each joined source's terminal status and (truncated) output,
/// the iteration number, and then the operator's prompt.
#[must_use]
pub fn follow_up_prompt(
    wf: &Workflow,
    sources: &[(SourceRef, String, String)], // (src, status, output)
    iteration: u32,
    previous: Option<&str>, // why the previous iteration failed the verify
) -> String {
    let mut ctx = String::new();
    for (i, (src, status, output)) in sources.iter().enumerate() {
        let out = output.trim();
        let out = if out.is_empty() { "(no output)" } else { out };
        ctx.push_str(&format!(
            "--- [{}] {}#{} finished: {} ---\n{}\n",
            i + 1,
            src.agent,
            src.task,
            status,
            truncate(out, 4000),
        ));
    }
    let prev = match previous {
        Some(p) => format!(
            "\n--- previous iteration failed verify ---\n{}\n",
            truncate(p.trim(), 2000)
        ),
        None => String::new(),
    };
    format!(
        "[workflow {} | {} | iteration {}/{}]\n\n{ctx}{prev}\n{}",
        wf.id, wf.name, iteration, wf.max_iterations, wf.prompt,
    )
}

/// Truncate for prompt context (chars, not bytes — safe on UTF-8 boundaries).
/// Strip ANSI CSI/SGR escape sequences. Runner output ("Error: ..." in
/// colour) lands in board notes, and the TUI renders notes raw — escape
/// codes would otherwise show as garbage in the contract pane.
#[must_use]
pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                // CSI parameter/intermediate bytes, then one final byte.
                for b in chars.by_ref() {
                    if ('@'..='~').contains(&b) {
                        break;
                    }
                }
            } else {
                // Two-character escape (ESC 7, ESC =, …).
                chars.next();
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// One CLEAN line — the §5 ANSI law's cleaner for the words a human
/// reads (wave 1291, generalized from the tag codec's `clean_tag_name`):
/// a wire- or operator-carried name renders as a span on someone's
/// screen, so bytes are not welcome. ANSI sequences go WHOLE (the
/// `[31m` remainder is garbage, not a colour — strip first, filter
/// after), whitespace controls fold to a space (a tab in a pasted name
/// was meant as a separator), the rest of the C0/C1 family drops. The
/// law's two mouths choose their own border: OUR OWN words refuse the
/// class at the source ([`validate_spine`], the boot's
/// `Config::identity_error`); FOREIGN truth can't be refused, so the
/// wire intake cleans it here.
#[must_use]
pub fn clean_line(s: &str) -> String {
    strip_ansi(s)
        .chars()
        .map(|ch| match ch {
            '\t' | '\n' | '\r' | '\u{b}' | '\u{c}' => ' ',
            other => other,
        })
        .filter(|ch| !ch.is_control())
        .collect()
}

#[must_use]
pub fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max).collect();
    format!("{cut}\n…(truncated)")
}

/// What the store journal gets for one verify pass (the run journal's
/// `verify` event): the command, its exit code and an ANSI-clean output
/// tail — stdout first, then stderr. This is the WHY behind the verdict
/// that the fired task's own transcript can't show (P1.4 dobór).
#[must_use]
pub fn verify_detail(command: &str, exit_code: i32, stdout: &str, stderr: &str) -> String {
    let mut out = format!("$ {command}\nexit {exit_code}\n");
    let so = strip_ansi(stdout.trim());
    let se = strip_ansi(stderr.trim());
    if !so.is_empty() {
        out.push_str(&truncate(&so, 800));
        out.push('\n');
    }
    if !se.is_empty() {
        out.push_str(&truncate(&format!("stderr: {se}"), 300));
    }
    out.trim_end().to_string()
}

/// `--wake-in` seconds → the absolute deadline (Unix ms), SATURATING: a
/// huge input means "effectively never" — never a wrapped past time, which
/// would fire instantly (found by audit: three call sites multiplied
/// unchecked).
#[must_use]
pub fn wake_deadline(now: u64, seconds: u64) -> u64 {
    now.saturating_add(seconds.saturating_mul(1000))
}

/// `R` (re-arm) is offered only for ENDED workflows — re-arming an active
/// one would fight its own loop. Unknown/corrupt state strings are not
/// re-armable either.
#[must_use]
pub fn rearmable(state: &str) -> bool {
    WfState::parse(state).is_some_and(|s| s.is_ended())
}

/// The contract's SPINE: name, destination and prompt must exist — a
/// workflow without them is a zombie the operator can only cancel
/// (wave 143's live find: the store carried a nameless parked row).
/// Every arm path (CLI flag, workflows.d TOML, console form) funnels
/// through `Store::insert`, which calls this last — the form refuses
/// earlier (UX), the boundary refuses ALWAYS (the invariant).
pub fn validate_spine(wf: &Workflow) -> anyhow::Result<()> {
    // name/dst ride single-line surfaces everywhere (the board row's name
    // span, the list column, toasts) — a pasted multi-line name is a spine
    // defect, refused at the border with the why. The PROMPT stays
    // multi-line-legal: the contract's detail carries it as rows (wave 721).
    for (label, text) in [
        ("name", &wf.name),
        ("dst", &wf.dst_agent),
        ("prompt", &wf.prompt),
    ] {
        if text.trim().is_empty() {
            anyhow::bail!("workflow {label} is empty — the contract needs it");
        }
    }
    for (label, text) in [("name", &wf.name), ("dst", &wf.dst_agent)] {
        if text.contains('\n') || text.contains('\r') {
            anyhow::bail!(
                "workflow {label} must be one line — it rides single-line surfaces (the board row, the list, toasts); the multi-line text belongs in the prompt"
            );
        }
        // One CLEAN line, not just one line (the §5 ANSI law reaching the
        // room's carrier, wave 1290): since the needs-you tags (1287) a
        // workflow name rides to EVERY console's board in the room, and a
        // control byte in a rendered span is bytes to the terminal — an
        // ESC smuggles escapes onto the peer's screen, a tab breaks the
        // columns. The mouths that re-render the name sanitize themselves
        // (the OSC 9 pulse, the tab title); the border refuses the class
        // at the source. C0+C1+DEL (`char::is_control`): the escape
        // family, tab, CSI/ST single-byte C1 forms.
        if text.chars().any(char::is_control) {
            anyhow::bail!(
                "workflow {label} must be one clean line — control characters (escape/tab) break the surfaces it rides; the name is operator text, not bytes"
            );
        }
    }
    // The verify step is optional, but a PRESENT one must carry a command:
    // an empty command runs an empty shell line — exit 0, "verified:
    // exit 0" — having verified nothing. The form drops an empty verify
    // earlier (UX), the loader skips the file with a warning, the boundary
    // refuses ALWAYS (the spine class: waves 143/146/158).
    if let Some(v) = &wf.verify {
        if v.command.trim().is_empty() {
            anyhow::bail!("verify command is empty — say what to run or drop the verify step");
        }
    }
    // A source names ONE task on ONE host: an empty word can never resolve.
    // The empty task prefix-matches every task the host ever ran, so the
    // engine's join would sit ambiguous forever — its honest tick-note even
    // says so ("names N tasks — name the full id") while the row waits for
    // the 6 h stall. The border refuses the absent word BEFORE the row
    // exists (the spine class: an empty contract refuses at the border,
    // waves 143/146/158; found live, wave 1295: `--src local:` armed).
    for s in &wf.sources {
        if s.agent.trim().is_empty() || s.task.trim().is_empty() {
            anyhow::bail!(
                "source {}:{} is incomplete — a source names one task on one host; an empty word resolves to nothing and the join would wait forever",
                s.agent,
                s.task
            );
        }
    }
    Ok(())
}

/// The row's word for a host (wave 914, moved to core in wave 1130 so the
/// holder derivation can live beside it): the name — plus the id8 ONLY when
/// the name is ambiguous in the roster. Two same-named hosts (twins) must
/// be tellable apart ON the rows without opening the card (the wave-913
/// live find: the operator navigated twins by the card's id); a unique
/// name stays clean — there the id is noise, the name IS the address.
/// Chars-slice for the id8: ids are foreign words, never byte-sliced (the
/// 738 panic class).
#[must_use]
pub fn row_name(name: &str, id: &str, roster: &[crate::AgentInfo]) -> String {
    let twins = roster.iter().filter(|a| a.name == name).count() > 1;
    if twins {
        let id8: String = clean_id8(id);
        format!("{name} ({id8})")
    } else {
        name.to_string()
    }
}

/// The id8 as a DISPLAY word — one CLEAN line cut to eight (wave 1292 at
/// [`row_name`], generalized in 1293 when the agent card joined the law):
/// the roster id is the matching identity and stays raw everywhere else,
/// but its short handle renders as a span, and a non-drover peer's id
/// passes no border of ours — so the display handle cleans itself. Clean
/// BEFORE the cut (the codec's order): a slice through a split escape
/// sequence would leave a remainder or nothing — strip whole, then take
/// the eight honest chars. NOT a replacement for `engine::short_id`:
/// that handle feeds advice the operator types back, so it stays
/// byte-faithful to the store it must match.
#[must_use]
pub fn clean_id8(id: &str) -> String {
    clean_line(id).chars().take(8).collect()
}

/// The count word agrees with its count (wave 1412): `1 source`,
/// `0/2 sources` — the robotic `(s)`-form and the non-agreeing
/// `1 panes` leave the product's mouths. Zero takes the plural (the
/// English law: "0 sources pending"), one takes the singular. ONE
/// helper for every count word the console, the CLI and the engine
/// speak — the faces cannot drift apart.
#[must_use]
pub fn plural(n: usize, one: &'static str, many: &'static str) -> &'static str {
    if n == 1 {
        one
    } else {
        many
    }
}

/// The board's word for a workflow's dst host (wave 915, moved to core in
/// wave 1130 beside the holder): an exact id speaks the host's name —
/// marked when that name is ambiguous (the [`row_name`] rule); a UNIQUE
/// name stays clean (the resolver takes it to exactly this host); an
/// AMBIGUOUS name says so — nobody holds the step (the dispatch refuses
/// it, the journal speaks the resolver's words); an unknown word rides as
/// typed (the relay names the miss).
#[must_use]
pub fn dst_word(dst: &str, roster: &[crate::AgentInfo]) -> String {
    if let Some(a) = roster.iter().find(|a| a.id == dst) {
        return row_name(&a.name, &a.id, roster);
    }
    let twins = roster.iter().filter(|a| a.name == dst).count();
    if twins > 1 {
        return format!("{dst} (ambiguous)");
    }
    dst.to_string()
}

/// Who holds the next step — the question the board exists to answer
/// (moved to core in wave 1130: the derivation used to live in the TUI
/// crate, and `drover dump` — the machine's JSON mouth — carried the raw
/// fields but NOT the answer, so a script wanting it had to re-implement
/// the subtleties and drift). The host's word speaks [`dst_word`] (wave
/// 915): on twins an id-dst names its twin, an ambiguous name-dst refuses
/// to pretend one. Every face shares this ONE derivation (the board's
/// step cell, `drover list`, the log header, and `dump`'s holder field —
/// they cannot drift apart).
#[must_use]
pub fn holder(w: &Workflow, roster: &[crate::AgentInfo]) -> String {
    let now = crate::now_ms();
    match w.state_of() {
        Some(WfState::NeedsHuman { .. }) => "you".into(),
        Some(WfState::Armed) => {
            if w.sources.is_empty() {
                if w.require_gate {
                    // The gated vacuous join parks on the human at the
                    // FIRST tick — the park is store-only, no wire is
                    // touched (step_armed → join_met → gate). The arm
                    // receipt's own word (1026): "parks now (no sources)
                    // — the deadline won't fire it". Neither a pending
                    // timer nor the dst host ever holds this row: the
                    // certain next step is the approval (wave 1045 — the
                    // holder kept promising the timer/host through the
                    // pre-park window, the receipt-vs-board lie 1044
                    // fixed on the detail's wake line).
                    "you".into()
                } else if w.wake_at.is_some_and(|t| t > now) {
                    // The pure timer: an UNGATED arm with a FUTURE wake
                    // deadline has dispatched nothing yet — the deadline
                    // holds the next step, the host holds nothing. The
                    // vacuous truth below (firing and retrying at dst) is
                    // for arms WITHOUT a pending timer (the 153/154 family;
                    // wave 830: a timer mid-wait read `→ dst`).
                    "wake".into()
                } else {
                    dst_word(&w.dst_agent, roster)
                }
            } else if w
                .note
                .as_deref()
                .is_some_and(|n| n.starts_with("tick error: "))
            {
                // A tick error on an armed row with sources means the
                // probes FINISHED — the join is met and the row got all
                // the way to the fire, whose refusal now wears the note
                // (every pass rewrites it: `waiting: …` while the join
                // holds, `tick error: …` from the fire). The sources are
                // terminal — that is why the fire was attempted; they
                // hold nothing. The dst holds the retry — the same
                // phantom the approved lane fixed in 1045 and the
                // empty-armed lane in 743: an armed row stuck on a
                // refusing host kept reading `→ sources` (found live,
                // wave 1413). The prefix stays narrow on purpose, the
                // 1404 law: the join-unmet word (`waiting: …`) keeps
                // the sources.
                dst_word(&w.dst_agent, roster)
            } else {
                "sources".into()
            }
        }
        Some(WfState::Approved) => {
            // Nothing to wait for: the gate is RELEASED and the very next
            // tick dispatches the first iteration at dst (step_approved).
            // The HOST holds the next step — not phantom sources (the
            // vacuous-honesty family, 153/154; wave 743 live find: an
            // ungated empty-source workflow stuck on a refusing host read
            // `→ sources`). With sources the word is dst too (wave 1045,
            // the same phantom on the approved lane): the sources are
            // TERMINAL here — that is why the row parked and was approved;
            // they hold nothing. Only a world that moved under the
            // approval re-parks, and the park line speaks when it does.
            //
            // ONE exception the pacing aged into existence (the 1193
            // family): the approved re-resolve can sit UNANSWERED on the
            // wire — the row bails "waiting for the wire" every pass, the
            // dispatch never rides, and the host holds nothing yet. The
            // row's own note speaks that state (the tick-error carrier
            // writes the bail word; the recovery erases it — the dispatch
            // landing's clear_stale_break_word), and a row wearing it is
            // held by its SOURCES' answers, not by the dst. The prefix is
            // narrow on purpose: a dispatch-failure tick-error ("dst X
            // …") still names the dst as the holder — there the host
            // really does hold the retry.
            if w.note
                .as_deref()
                .is_some_and(|n| n.starts_with("tick error: waiting for the wire"))
            {
                "sources".into()
            } else {
                dst_word(&w.dst_agent, roster)
            }
        }
        Some(WfState::Fired) => dst_word(&w.dst_agent, roster),
        Some(WfState::Verifying) => "verify".into(),
        Some(WfState::Ended { ending }) => ending.as_str().into(),
        None => "?".into(),
    }
}

#[cfg(test)]
mod tests {

    /// The count word agrees with its count (wave 1412): zero takes the
    /// plural ("0 sources pending"), one the singular, many the plural.
    #[test]
    fn the_count_word_agrees_with_its_count() {
        assert_eq!(plural(0, "source", "sources"), "sources");
        assert_eq!(plural(1, "source", "sources"), "source");
        assert_eq!(plural(2, "source", "sources"), "sources");
        assert_eq!(plural(1, "iteration", "iterations"), "iteration");
        assert_eq!(plural(41, "iteration", "iterations"), "iterations");
    }
    use super::*;

    /// The generalized cleaner (wave 1291): ANSI sequences go WHOLE (no
    /// `[31m` remainder — strip first, filter after), whitespace controls
    /// fold to a space, the rest of the C0/C1 family drops, and a clean
    /// line passes untouched — the law costs nothing honest.
    #[test]
    fn clean_line_is_one_clean_line() {
        assert_eq!(clean_line("\u{1b}[31mred\u{1b}[0m\twf"), "red wf");
        assert_eq!(clean_line("ev\u{9b}il\u{7}name"), "evilname");
        assert_eq!(clean_line("a\u{b}b\u{c}c"), "a b c");
        assert_eq!(clean_line("w1291 the gate"), "w1291 the gate");
    }

    /// The holder derivation now lives in core (wave 1130) — core pins its
    /// own truth table: every lane's word, and the roster legs (`dst_word`)
    /// stay store-only-honest with an empty roster.
    #[test]
    fn the_holder_answers_who_holds_the_next_step() {
        let now = crate::now_ms();
        let wf = |state: &str, gate: bool, wake: Option<u64>| Workflow {
            id: "6c85dafb-f2f1-4a34-ae20-4e900039e396".into(),
            name: "w".into(),
            sources: vec![],
            join: Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: gate,
            state: state.into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: now,
            state_changed_at: now,
            wake_at: wake,
            fired_task_status: None,
        };
        assert_eq!(holder(&wf("needs_human:x", true, None), &[]), "you");
        assert_eq!(
            holder(&wf("armed", true, None), &[]),
            "you",
            "gated vacuous parks at the first tick"
        );
        assert_eq!(holder(&wf("armed", false, Some(now + 60_000)), &[]), "wake");
        assert_eq!(holder(&wf("armed", false, None), &[]), "local");
        assert_eq!(holder(&wf("approved", false, None), &[]), "local");
        assert_eq!(holder(&wf("fired", false, None), &[]), "local");
        assert_eq!(holder(&wf("verifying", false, None), &[]), "verify");
        assert_eq!(holder(&wf("ended:done", false, None), &[]), "done");
        assert_eq!(holder(&wf("ended:failed", false, None), &[]), "failed");
    }

    #[test]
    fn the_wire_held_approval_names_its_sources_as_the_holder() {
        // The pacing aged the 1045 assumption: an approved row's sources
        // are no longer always terminal — the re-resolve can sit
        // UNANSWERED on the wire (the row bails "waiting for the wire"
        // every pass). The row's own bail word flips the holder to
        // sources; the healthy and dispatch-failed words keep the dst.
        let now = crate::now_ms();
        let mk = |note: Option<&str>| Workflow {
            id: "6c85dafb-f2f1-4a34-ae20-4e900039e396".into(),
            name: "w".into(),
            sources: vec![SourceRef {
                agent: "ghost".into(),
                task: "11111111111111111111111111111111".into(),
            }],
            join: Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: true,
            state: "approved".into(),
            iterations: 0,
            fired_task: None,
            note: note.map(|n| n.to_string()),
            created_at: now,
            state_changed_at: now,
            wake_at: None,
            fired_task_status: None,
        };
        assert_eq!(
            holder(
                &mk(Some(
                    "tick error: waiting for the wire — the room judges when it returns \
                     (src ghost unreachable: no route)"
                )),
                &[],
            ),
            "sources",
            "the wire holds the approved row — not the dst"
        );
        assert_eq!(
            holder(&mk(Some("tick error: dst local exploded (probe)")), &[]),
            "local",
            "a dispatch failure names the dst — there the host holds the retry"
        );
        assert_eq!(
            holder(&mk(Some("waiting: 0/1 sources terminal")), &[]),
            "local"
        );
        assert_eq!(
            holder(&mk(None), &[]),
            "local",
            "the healthy word keeps dst"
        );
    }

    #[test]
    fn the_fired_and_failed_arm_names_the_dst_not_phantom_sources() {
        // The 1045 phantom's last lane (found live, wave 1413): an UNGATED
        // armed row whose join is MET sits at the fire — when the fire
        // fails (dst dead, autonomous off), the row stays armed wearing
        // the fire's tick error, and the holder kept saying `→ sources`
        // about sources that are TERMINAL (that is why the fire was
        // attempted). The row's own note is the carrier — the same law
        // the approved lane rides: `tick error: …` names the dst (the
        // host holds the retry), the join-unmet word (`waiting: …`) and
        // the silent-before-first-pass row keep the sources.
        let now = crate::now_ms();
        let mk = |note: Option<&str>| Workflow {
            id: "91188b2e-0bdd-4b70-a267-7c0fa676b522".into(),
            name: "w1413join".into(),
            sources: vec![SourceRef {
                agent: "local".into(),
                task: "6139b546a1b24c7d8e9f001122334455".into(),
            }],
            join: Join::All,
            dst_agent: "ra2".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: "armed".into(),
            iterations: 0,
            fired_task: None,
            note: note.map(|n| n.to_string()),
            created_at: now,
            state_changed_at: now,
            wake_at: None,
            fired_task_status: None,
        };
        assert_eq!(
            holder(
                &mk(Some(
                    "tick error: 057b6cd4-0ca6-4dd2-81f8-04ad348b64f7: \
                     autonomous mode is not enabled on this host"
                )),
                &[],
            ),
            "ra2",
            "the fire failed — the dst holds the retry, the sources hold nothing"
        );
        assert_eq!(
            holder(
                &mk(Some("tick error: fire dispatch to ra2 timed out (probe)")),
                &[]
            ),
            "ra2",
            "the probe-bounded fire timeout is the same dst-held word"
        );
        assert_eq!(
            holder(&mk(Some("waiting: 0/1 sources terminal")), &[]),
            "sources",
            "the join still holds — the sources are the honest word"
        );
        assert_eq!(
            holder(
                &mk(Some(
                    "waiting: 0/1 sources terminal or wake in 2m \
                     — src local#6139b546 unreachable: no route"
                )),
                &[],
            ),
            "sources",
            "the witness rides the waiting word — the sources still hold"
        );
        assert_eq!(
            holder(&mk(None), &[]),
            "sources",
            "before the first pass writes a word the join holds — sources"
        );
    }

    #[test]
    fn the_empty_verify_command_refuses_at_the_border() {
        // A present verify step must carry a command: an empty one would
        // run an empty shell line — exit 0, "verified: exit 0" — having
        // verified nothing. Whitespace is empty too.
        let mk = |command: &str| Workflow {
            id: "w1".into(),
            name: "release-checks".into(),
            sources: vec![],
            join: Join::All,
            dst_agent: "web-1".into(),
            prompt: "bump the version".into(),
            verify: Some(VerifyStep {
                agent: "web-1".into(),
                command: command.into(),
            }),
            max_iterations: 1,
            require_gate: false,
            state: "armed".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: 42,
            state_changed_at: 42,
            wake_at: None,
            fired_task_status: None,
        };
        for command in ["", "   ", "\n\t"] {
            let err = validate_spine(&mk(command)).expect_err("empty verify refuses");
            assert!(
                err.to_string().contains("verify command is empty"),
                "the why travels: {err}"
            );
        }
        validate_spine(&mk("cargo test --workspace")).expect("a real command passes");
        // No verify step at all is still the normal contract.
        let mut none = mk("x");
        none.verify = None;
        validate_spine(&none).expect("no verify step passes");
    }

    #[test]
    fn an_empty_source_word_refuses_at_the_border() {
        // A source names ONE task on ONE host. An empty task (or host) word
        // can never resolve: the join prefix-matches every task the host
        // ever ran and sits ambiguous until the 6 h stall — found live
        // (wave 1295): `drover arm --src local:` accepted, then the row
        // waited with "names 636 tasks — name the full id" every tick. The
        // border refuses the absent word before the row exists.
        let mk = |sources: Vec<SourceRef>| Workflow {
            id: "w1".into(),
            name: "join-checks".into(),
            sources,
            join: Join::All,
            dst_agent: "web-1".into(),
            prompt: "bump the version".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: "armed".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: 42,
            state_changed_at: 42,
            wake_at: None,
            fired_task_status: None,
        };
        let src = |agent: &str, task: &str| SourceRef {
            agent: agent.into(),
            task: task.into(),
        };
        for (agent, task) in [("local", ""), ("local", "   "), ("", "t1"), ("  ", "t1")] {
            let err = validate_spine(&mk(vec![src(agent, task)]))
                .expect_err("an empty source word refuses");
            assert!(
                err.to_string().contains("is incomplete"),
                "the why travels: {err}"
            );
        }
        validate_spine(&mk(vec![src("local", "t1")])).expect("a real source passes");
        validate_spine(&mk(vec![src("web-1", "t1"), src("web-2", "t2")]))
            .expect("real sources pass");
        // No sources at all is the normal contract (the pure timer / the
        // vacuously-met gate).
        validate_spine(&mk(vec![])).expect("no sources passes");
    }

    #[test]
    fn wake_deadline_saturates_never_wraps() {
        let now = 1_700_000_000_000u64;
        assert_eq!(wake_deadline(now, 120), now + 120_000, "normal case");
        // The boundary that wrapped before: u64::MAX seconds must mean
        // "effectively never", not a wrapped past time firing instantly.
        assert_eq!(wake_deadline(now, u64::MAX), u64::MAX);
        assert_eq!(wake_deadline(u64::MAX - 1, 100), u64::MAX);
    }

    #[test]
    fn rearmable_only_for_ended_states() {
        for ended in [
            "ended:done",
            "ended:blocked",
            "ended:failed",
            "ended:exhausted",
            "ended:stalled",
            "ended:cancelled",
        ] {
            assert!(rearmable(ended), "{ended} is re-armable");
        }
        for active in [
            "armed",
            "fired",
            "verifying",
            "approved",
            "needs_human:gate",
            "garbage",
        ] {
            assert!(!rearmable(active), "{active} is NOT re-armable");
        }
    }

    #[test]
    fn verify_detail_carries_command_exit_and_clean_output() {
        let d = verify_detail("test -f /tmp/nope", 1, "", "\x1b[31mNo such file\x1b[0m\n");
        assert!(d.starts_with("$ test -f /tmp/nope\nexit 1\n"), "shape: {d}");
        assert!(d.contains("stderr: No such file"), "ansi stripped: {d}");
        assert!(!d.contains('\x1b'), "no ansi codes survive");
        // stdout goes first, before stderr.
        let d2 = verify_detail("ls", 0, "out line\n", "");
        assert!(d2.contains("out line"));
        assert!(!d2.contains("stderr:"), "empty stderr is omitted");
        // A huge stdout is truncated, tail marker present.
        let big = "x".repeat(2000);
        let d3 = verify_detail("cat", 0, &big, "");
        assert!(d3.contains("…(truncated)"));
    }

    #[test]
    fn state_string_roundtrips() {
        for s in [
            WfState::Armed,
            WfState::NeedsHuman {
                reason: "join met (2/2)".into(),
            },
            WfState::Approved,
            WfState::Fired,
            WfState::Verifying,
            WfState::Ended {
                ending: Ending::Done,
            },
            WfState::Ended {
                ending: Ending::Exhausted,
            },
        ] {
            let str = s.as_str();
            assert_eq!(WfState::parse(&str), Some(s), "roundtrip: {str}");
        }
        assert_eq!(
            WfState::parse("ended:no-op"),
            Some(WfState::Ended {
                ending: Ending::NoOp
            })
        );
        assert_eq!(WfState::parse("garbage"), None);
    }

    #[test]
    fn rank_is_monotone_along_the_happy_path() {
        let path = [
            "armed",
            "needs_human:x",
            "approved",
            "fired",
            "verifying",
            "ended:done",
        ];
        for w in path.windows(2) {
            assert!(
                state_rank(w[1]) >= state_rank(w[0]),
                "{} should rank ≥ {}",
                w[1],
                w[0]
            );
        }
        // every ending outranks every live state
        for e in ["ended:failed", "ended:cancelled", "ended:exhausted"] {
            assert!(state_rank(e) > state_rank("verifying"));
        }
        assert_eq!(state_rank("corrupt"), i64::MIN);
        // The wave-1359 find: the promise covers the WHOLE string, not just
        // the head — a known head over an unparseable rest is corrupt too.
        assert_eq!(state_rank("ended:bogus"), i64::MIN);
        assert_eq!(state_rank("ended"), i64::MIN);
        // ...while every legal spelling keeps its rank: the gate's reason
        // is free-form and must keep ranking as needs_human.
        assert_eq!(state_rank("needs_human:wake passed — approve"), 2);
        assert_eq!(state_rank("needs_human"), 2);
    }

    #[test]
    fn follow_up_prompt_carries_headers_and_context() {
        let wf = Workflow {
            id: "w1".into(),
            name: "release-checks".into(),
            sources: vec![SourceRef {
                agent: "web-1".into(),
                task: "t1".into(),
            }],
            join: Join::All,
            dst_agent: "web-1".into(),
            prompt: "bump the version".into(),
            verify: None,
            max_iterations: 3,
            require_gate: false,
            state: "armed".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: 42,
            state_changed_at: 42,
            wake_at: None,
            fired_task_status: None,
        };
        let sources = vec![(
            SourceRef {
                agent: "web-1".into(),
                task: "t1".into(),
            },
            "done".to_string(),
            "all green".to_string(),
        )];
        let p = follow_up_prompt(&wf, &sources, 1, None);
        assert!(p.contains("[workflow w1 | release-checks | iteration 1/3]"));
        assert!(p.contains("web-1#t1 finished: done"));
        assert!(p.contains("all green"));
        assert!(p.trim_end().ends_with("bump the version"));

        let p2 = follow_up_prompt(&wf, &sources, 2, Some("cargo test failed"));
        assert!(p2.contains("iteration 2/3"));
        assert!(p2.contains("previous iteration failed verify"));
        assert!(p2.contains("cargo test failed"));
    }

    #[test]
    fn strip_ansi_removes_sgr_and_keeps_text() {
        // What a runner actually prints on failure (colour codes and all).
        let raw = "\u{1b}[91m\u{1b}[1mError: \u{1b}[0mYou must provide a message\n";
        assert_eq!(strip_ansi(raw), "Error: You must provide a message\n");
        // No escapes → untouched; lone/odd escapes don't panic or swallow text.
        assert_eq!(strip_ansi("plain"), "plain");
        assert_eq!(strip_ansi("a\u{1b}7b"), "ab");
        assert_eq!(strip_ansi(""), "");
    }

    #[test]
    fn truncate_is_char_safe_and_marks() {
        let s = "юникод".repeat(100);
        let t = truncate(&s, 10);
        assert!(t.ends_with("…(truncated)"));
        assert!(t.chars().count() <= 10 + 13);
        assert_eq!(truncate("short", 10), "short");
    }

    #[test]
    fn break_endings_are_the_machine_verdicts_only() {
        // The loop broke: the hand is required (re-arm / diagnose).
        for e in [
            Ending::Failed,
            Ending::Exhausted,
            Ending::Blocked,
            Ending::Stalled,
        ] {
            assert!(e.is_break(), "{} is a break", e.as_str());
            assert!(!e.is_success(), "{} is no success", e.as_str());
        }
        // Forward or calm endings never ring; a human's verdict already
        // spoke by itself.
        for e in [Ending::Done, Ending::NoOp, Ending::Cancelled] {
            assert!(!e.is_break(), "{} is not a break", e.as_str());
        }
        assert!(Ending::Done.is_success() && Ending::NoOp.is_success());
        assert!(!Ending::Cancelled.is_success());
    }
}
