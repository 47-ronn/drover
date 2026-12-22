//! Fleet messages — agent-to-agent envelopes, Herdr-style.
//!
//! Herdr's insight: an agent starts a helper with a report address, the helper's
//! report lands *in the parent's input*, and the parent's reply comes back —
//! nobody copies anything between windows. Drover implements exactly that
//! shape over the transport primitives remote-agent ALREADY has:
//!
//! ```text
//! drover send --to web-2 --topic review --payload '…'
//!   → envelope queued (state: queued)
//!   → engine tick: envelope_prompt → Command::TaskDispatch on web-2
//!     (the message lands IN the host AI's input — mid-flight, not after a
//!      workflow follow-up; the host AI answers it as a normal prompt)
//!   → envelope delivered (state: delivered, task_id recorded)
//!   → engine polls the task: terminal → reply recorded (state: replied)
//! drover inbox  → the whole conversation, newest first
//! ```
//!
//! No transport changes: `TaskDispatch`/`TaskGet` ARE the envelope carrier —
//! the host's AI reads the message as a prompt, so delivery is into its
//! working context, and its answer returns as the task result.

use serde::{Deserialize, Serialize};

/// One envelope in drover's message store.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Envelope {
    /// Unique id (uuid, chosen at queue time).
    pub id: String,
    /// Destination agent id.
    pub to_agent: String,
    /// Subject/routing tag ("review", "progress", "handoff").
    pub topic: String,
    /// The message body (opaque text: markdown, JSON, a patch — the peers
    /// agree on the meaning).
    pub payload: String,
    /// Sender agent id (defaults to this drover's peer id).
    pub from: String,
    /// queued | delivered | replied | failed
    pub state: String,
    /// Follow-up task id on `to_agent` once delivered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    /// The destination AI's answer, once the task finished (the reply).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
    /// Queued timestamp (Unix ms).
    pub created_at: u64,
    /// Delivered timestamp (Unix ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivered_at: Option<u64>,
    /// WHY a WAITING letter still waits: the engine's newest word on the
    /// WAITING half, verbatim with the ANSI stripped (the store fills it
    /// on every read). A QUEUED letter carries its newest delivery word
    /// (742: "delivery retry: …" / "delivery timed out — …"); a DELIVERED
    /// letter carries its newest answer word (970/968: "the answer did
    /// not come from {dst}: … — still waiting" — a dead host holding the
    /// answer must not render as a fresh one). LANDED states keep None:
    /// replied/failed carry their own visible truths (the reply / the ✗
    /// mark), and a delivered row whose newest word is a stale queued-side
    /// retry stays None too (the 742 pin).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery_note: Option<String>,
}

impl Envelope {
    /// Still waiting to be handed to the destination?
    #[must_use]
    pub fn is_queued(&self) -> bool {
        self.state == "queued"
    }
    /// Delivered, answer not collected yet?
    #[must_use]
    pub fn is_delivered(&self) -> bool {
        self.state == "delivered"
    }
    /// Is this spent letter a deliberate WITHDRAWAL — the operator stopped
    /// it — rather than a delivery failure? The withdraw press writes
    /// [`WITHDRAWN_BY_OPERATOR`] into the reply column and keeps the ✗
    /// verdict (the 963/964 lattice: the store state is the verdict class,
    /// the words above it carry the cause). Readers derive the state line's
    /// words from here — a withdrawal must never render as a delivery
    /// failure again.
    #[must_use]
    pub fn is_withdrawn(&self) -> bool {
        self.state == "failed"
            && self.reply.as_deref().map(str::trim) == Some(WITHDRAWN_BY_OPERATOR)
    }
}

/// The WHY a spent letter carries when the OPERATOR stopped it: the
/// withdraw press writes it verbatim into the reply column (the store's
/// `set_envelope_failed` keeps the ✗ verdict). One name for the writers
/// and the readers — [`Envelope::is_withdrawn`] matches exactly this.
pub const WITHDRAWN_BY_OPERATOR: &str = "withdrawn by operator";

/// Is this journal line a DELIVERY word — the honest why a queued letter
/// still waits? `deliver_envelopes` records exactly these two shapes (the
/// retry reason, the frozen-host timeout); the pin keeps every consumer of
/// [`Envelope::delivery_note`] in sync with the engine's words — if the
/// engine changes its vocabulary, this test-backed predicate breaks loudly
/// instead of silently filtering the why away.
#[must_use]
pub fn delivery_word(detail: &str) -> bool {
    detail.starts_with("delivery retry:") || detail.starts_with("delivery timed out")
}

/// The delivered carrier's why (the wave-968 collect-side honesty, given
/// a surface in 970): the newest silence word of a delivered letter —
/// "the answer did not come from {dst}: {e} — still waiting". The queued
/// carrier's vocabulary is [`delivery_word`]; this one judges the COLLECT
/// side, where a dead host holds the answer and a bare `→ delivered · 2h`
/// row read exactly like a fresh one (the stuck-reads-as-fresh class).
pub fn answer_word(detail: &str) -> bool {
    detail.starts_with("the answer did not come from")
}

/// The prompt actually dispatched to the destination: the message with a
/// header naming sender and topic, and an instruction to reply — the reply is
/// the envelope's answer (it returns via the task result).
#[must_use]
pub fn envelope_prompt(env: &Envelope) -> String {
    format!(
        "[message {id} | topic: {topic} | from: {from} | delivered by drover]\n\n{payload}\n\n---\n\
         The fleet orchestrator delivered the message above to you. Read it; if it asks \
         something of you, do it. Reply with a short summary of what you did (or what you \
         think of it) — your reply goes back to the sender.",
        id = env.id,
        topic = env.topic,
        from = env.from,
        payload = env.payload.trim(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env() -> Envelope {
        Envelope {
            id: "m1".into(),
            to_agent: "web-2".into(),
            topic: "review".into(),
            payload: "take another look at the diff".into(),
            from: "drover-kkk".into(),
            state: "queued".into(),
            task_id: None,
            reply: None,
            created_at: 42,
            delivered_at: None,
            delivery_note: None,
        }
    }

    #[test]
    fn delivery_word_pins_the_engines_vocabulary() {
        // The two shapes deliver_envelopes writes (engine.rs) — a queued
        // letter's why. Anything else (the plain queue line, a delivered
        // mark) is not a why.
        assert!(delivery_word(
            "delivery retry: 057b6cd4: autonomous mode is not enabled on this host"
        ));
        assert!(delivery_word(
            "delivery timed out — the host is slow; retrying"
        ));
        assert!(!delivery_word("queued for kkk — topic 'w742-letter'"));
        assert!(!delivery_word("delivered → task t-1"));
        assert!(!delivery_word(""));
    }

    #[test]
    fn answer_word_pins_the_collect_vocabulary() {
        // The one shape collect_replies writes (engine.rs, the wave-968
        // silence) — a delivered letter's why. Anything else (the plain
        // delivered mark, the queued carrier's words) is not a why.
        assert!(answer_word(
            "the answer did not come from local: probe timed out — still waiting"
        ));
        assert!(!answer_word("delivered → task t-1"));
        assert!(!answer_word("delivery retry: host refuses"));
        assert!(!answer_word("queued for kkk — topic 'w742-letter'"));
        assert!(!answer_word(""));
    }

    #[test]
    fn delivery_note_serializes_only_when_present() {
        // Old stores / older readers: the field rides serde-default, and a
        // clean envelope dumps without it (the dump stays stable).
        let plain = serde_json::to_string(&env()).unwrap();
        assert!(!plain.contains("delivery_note"), "{plain}");
        let mut stuck = env();
        stuck.delivery_note = Some("delivery retry: host refuses".into());
        let s = serde_json::to_string(&stuck).unwrap();
        assert!(s.contains("delivery retry: host refuses"), "{s}");
        let back: Envelope = serde_json::from_str(&plain).unwrap();
        assert_eq!(back.delivery_note, None, "old json loads as None");
    }

    #[test]
    fn prompt_carries_header_topic_sender_and_reply_instruction() {
        let p = envelope_prompt(&env());
        assert!(p.contains("[message m1 | topic: review | from: drover-kkk"));
        assert!(p.contains("take another look at the diff"));
        assert!(p.contains("Reply with a short summary"), "asks for a reply");
    }

    #[test]
    fn state_helpers() {
        let mut e = env();
        assert!(e.is_queued());
        e.state = "delivered".into();
        assert!(e.is_delivered());
        assert!(!e.is_queued());
        e.state = "replied".into();
        assert!(!e.is_delivered() && !e.is_queued());
    }

    #[test]
    fn is_withdrawn_names_the_operators_stop_not_a_delivery_failure() {
        // The withdraw press: state failed + the why verbatim in the reply
        // column — the ✗ verdict stays, the words carry the cause.
        let mut w = env();
        w.state = "failed".into();
        w.reply = Some(WITHDRAWN_BY_OPERATOR.into());
        assert!(w.is_withdrawn());
        // Whitespace rides along (the store trims on the way out nowhere —
        // readers trim).
        w.reply = Some(format!("  {WITHDRAWN_BY_OPERATOR}  "));
        assert!(w.is_withdrawn());
        // A REAL delivery failure carries its own why — not a withdrawal.
        let mut f = env();
        f.state = "failed".into();
        f.reply = Some("the host died mid-run".into());
        assert!(!f.is_withdrawn());
        // A failure with NO reply text at all.
        f.reply = None;
        assert!(!f.is_withdrawn());
        // Any live or answered state is never a withdrawal, whatever the
        // reply says (the verdict class decides with the words together).
        let mut r = env();
        r.state = "replied".into();
        r.reply = Some(WITHDRAWN_BY_OPERATOR.into());
        assert!(!r.is_withdrawn());
        let mut q = env();
        q.reply = Some(WITHDRAWN_BY_OPERATOR.into());
        assert!(!q.is_withdrawn());
    }
}

/// The mail's SPINE: a recipient and something to say — an envelope
/// without either is a zombie (queued forever, delivers nothing).
/// Every send path (CLI flag, console form) funnels through
/// `Store::queue_envelope`, which calls this — the form refuses
/// earlier (UX, its own toasts), the boundary refuses ALWAYS.
pub fn validate_spine(to_agent: &str, topic: &str, payload: &str) -> anyhow::Result<()> {
    if to_agent.trim().is_empty() {
        anyhow::bail!("envelope to is empty — who receives this?");
    }
    // The `to` targets ONE agent and rides single-line surfaces (the inbox
    // row, the delivery logs); a multi-line to is a pasted mistake, refused
    // at the border. The PAYLOAD stays multi-line-legal — letters may be
    // long (the inbox detail carries them as rows).
    if to_agent.contains('\n') || to_agent.contains('\r') {
        anyhow::bail!("envelope to must be one line — it targets one agent");
    }
    // The `topic` has the same one-line nature: it rides the dispatched
    // prompt's header (`[message … | topic: … | from: …]`), the inbox rows
    // and the CLI echo — a multi-line topic breaks the header's line and
    // lets the rest masquerade as the body. An EMPTY topic stays legal
    // (a routing tag; the console form defaults it, the CLI makes it a
    // required flag — the operator's explicit `--topic ''` is their choice).
    if topic.contains('\n') || topic.contains('\r') {
        anyhow::bail!(
            "envelope topic must be one line — it rides the message header and the inbox rows"
        );
    }
    // One CLEAN line for both (the §5 ANSI law, wave 1290): the to and the
    // topic render as spans on the inbox rows and ride the dispatched
    // header — a control byte in a span is bytes to the terminal, the same
    // escape-smuggling class the workflow name's spine refuses at its
    // border. The PAYLOAD stays free: it is content, rendered stripped
    // (the inbox detail strips at render).
    for (label, text) in [("to", to_agent), ("topic", topic)] {
        if text.chars().any(char::is_control) {
            anyhow::bail!(
                "envelope {label} must be one clean line — control characters (escape/tab) break the surfaces it rides"
            );
        }
    }
    if payload.trim().is_empty() {
        anyhow::bail!("envelope payload is empty — nothing to send");
    }
    Ok(())
}

#[cfg(test)]
mod spine_tests {
    use super::*;

    #[test]
    fn the_mail_spine_refuses_blanks() {
        assert!(
            validate_spine("local", "review", "hi").is_ok(),
            "a real letter passes"
        );
        assert!(
            validate_spine("local", "review", "  ").is_err(),
            "an empty payload refuses"
        );
        assert!(
            validate_spine("  ", "review", "hi").is_err(),
            "an empty to refuses"
        );
        let err = validate_spine("", "review", "").unwrap_err().to_string();
        assert!(err.contains("to is empty"), "the to fires first: {err}");
    }

    #[test]
    fn the_mail_spine_refuses_control_bytes_in_to_and_topic() {
        // One CLEAN line (1290, the §5 ANSI law): to and topic render as
        // spans on the inbox rows and ride the dispatched header — an ESC
        // in a span is bytes to the terminal, the same class the workflow
        // name's spine refuses. The payload is content: rendered stripped,
        // the border does not gate it.
        let err = validate_spine("\u{1b}[31mev", "review", "hi")
            .unwrap_err()
            .to_string();
        assert!(err.contains("to must be one clean line"), "{err}");
        let err = validate_spine("local", "top\tic", "hi")
            .unwrap_err()
            .to_string();
        assert!(err.contains("topic must be one clean line"), "{err}");
        let err = validate_spine("local", "top\u{9c}ic", "hi")
            .unwrap_err()
            .to_string();
        assert!(err.contains("topic must be one clean line"), "{err}");
        assert!(
            validate_spine("local", "review", "pay\u{1b}[31mload").is_ok(),
            "the payload is a letter — its render strips"
        );
    }

    #[test]
    fn a_multiline_to_refuses_at_the_border_and_a_multiline_payload_rides() {
        // The `to` targets ONE agent and rides single-line surfaces (inbox
        // rows, delivery logs) — a pasted multi-line to is a spine defect
        // (the 715–720 class). The payload is a letter: multi-line legal.
        let err = validate_spine("local\nvm", "review", "hi")
            .unwrap_err()
            .to_string();
        assert!(err.contains("to must be one line"), "{err}");
        assert!(
            validate_spine("local\r\nvm", "review", "hi").is_err(),
            "\\r too"
        );
        assert!(
            validate_spine("local", "review", "line one\nline two").is_ok(),
            "a multi-line letter rides"
        );
    }

    #[test]
    fn a_multiline_topic_refuses_and_an_empty_one_rides() {
        // The topic rides the dispatched prompt's header and the inbox rows
        // (single-line surfaces, wave 723): a multi-line topic would break
        // the header's line and let the rest masquerade as the body. An
        // EMPTY topic stays legal — a routing tag, the form defaults it.
        let err = validate_spine("local", "review\nurgent", "hi")
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("topic must be one line"),
            "the why names the topic: {err}"
        );
        assert!(err.contains("header"), "the why names the surface: {err}");
        assert!(
            validate_spine("local", "review\r\nurgent", "hi").is_err(),
            "\\r too"
        );
        assert!(
            validate_spine("local", "", "hi").is_ok(),
            "an empty topic is a routing-tag choice, not a spine defect"
        );
    }
}
