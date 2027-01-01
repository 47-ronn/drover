//! The console's inbox (P2-class console parity): `s` sends a message to a
//! WORKING agent and the reply comes back — `drover inbox` printed it, the
//! console showed nothing. The board already carries the envelopes (publish
//! copies the store); this pure layer renders them. No wire involved.

use crate::ui::{toast, Modal, Ui, PAL};
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent};
use drover_core::{envelope::Envelope, Board};
use ratatui::layout::Rect;
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};

/// The one-letter state mark (the board's language): queued ◐ waiting for
/// delivery, delivered → in the agent's context, replied ✓ answered,
/// failed ✗ (delivery or collection broke).
pub fn state_mark(state: &str) -> &'static str {
    match state {
        "queued" => "◐",
        "delivered" => "→",
        "replied" => "✓",
        "failed" => "✗",
        _ => "?",
    }
}

/// The envelopes newest-first (queued last? No — newest FIRST: the mail you
/// just sent is the mail you want to see).
pub fn sorted_newest_first(envelopes: &[Envelope]) -> Vec<Envelope> {
    let mut out: Vec<Envelope> = envelopes.to_vec();
    out.sort_by_key(|e| std::cmp::Reverse(e.created_at));
    out
}

/// The mail rows a READ surface trusts: the STORE's truth (the 963 rule on
/// the read side — the verbs already decided by the store row; the reads
/// did not). The board's `envelopes` is a mirror the engine repaints on its
/// 5-s tick, and inside that window the store's truth was invisible to the
/// reader: `M → ⏎` opened the NEIGHBOR's letter (the wave-979 live race),
/// a reply arrived on the open detail up to one tick late. A failed store
/// read keeps the board's last known picture — a reading surface never
/// blanks on a transient error. Sorted newest-first: every caller paints
/// that order.
pub(crate) fn store_mail(
    rows: anyhow::Result<Vec<Envelope>>,
    fallback: &[Envelope],
) -> Vec<Envelope> {
    sorted_newest_first(&rows.unwrap_or_else(|_| fallback.to_vec()))
}

/// One list row: `mark to·topic — preview` (the reply when it exists, else
/// the payload's head). Char-safe truncation.
fn inbox_line(e: &Envelope, now: u64) -> String {
    let age_s = now.saturating_sub(e.created_at) / 1000;
    let age = if age_s < 60 {
        format!("{age_s}s")
    } else {
        format!("{}m", age_s / 60)
    };
    let reply = e.reply.as_deref().map(str::trim).filter(|r| !r.is_empty());
    // The why outranks the payload head on the quick-scan row (the 742
    // contract, its last surface): a stuck queued / silently-waiting
    // delivered letter must not read as a fresh one. The CLI grid tail
    // and the detail already spoke (the read model's why slot); the row
    // previewed the payload head — the one place "2h silent" still
    // rendered as "just sent". The reply still wins; a clean letter
    // previews the payload as before.
    let preview = reply
        .or_else(|| {
            e.delivery_note
                .as_deref()
                .map(str::trim)
                .filter(|n| !n.is_empty())
        })
        .unwrap_or_else(|| e.payload.trim());
    // Single-line preview: ANSI styling is garbage in a cell (the wave-720
    // live find), and a raw \n inside one Line is not a row break (716).
    // Collapse, then clip with `…` — truncate's newline-marked suffix would
    // ride INTO the line.
    let preview = crate::ui::shorten(
        &crate::workflows::note_oneline(&drover_core::workflow::strip_ansi(preview)),
        42,
    );
    format!(
        "{} {} · {} · {} · {}",
        state_mark(&e.state),
        e.to_agent,
        e.topic,
        age,
        preview
    )
}

/// The rendered list (newest first). Accepts a borrowed slice of
/// references so renderers can window without cloning.
pub fn inbox_lines_ref<'a, I>(envelopes: I, now: u64) -> Vec<String>
where
    I: IntoIterator<Item = &'a Envelope>,
{
    envelopes.into_iter().map(|e| inbox_line(e, now)).collect()
}

/// PgUp/PgDn page size (the journal's `JOURNAL_PAGE`).
pub const INBOX_PAGE: usize = 10;

/// The rows window's STANDARD cap (the detail-reserve bound at the
/// standard size). The render derives the painted cap through
/// [`inbox_rows_cap`] — the window rides what the popup actually paints.
const INBOX_ROWS_CAP: usize = 12;

/// The rows window cap for a popup whose body is `inner_h` rows: the
/// standard cap, but never more than paints alongside the detail's
/// minimum (filter + blank + one detail row + the tail word — the 648
/// contract: a glimpse or words, never silence). Pure — the render and
/// the pins share it.
pub(crate) fn inbox_rows_cap(inner_h: usize) -> usize {
    INBOX_ROWS_CAP.min(inner_h.saturating_sub(4).max(1))
}

/// Type-to-filter (the journal's pattern): case-insensitive substring over
/// `to_agent`, topic, payload and reply. Empty query = everything.
pub fn inbox_matches(e: &Envelope, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let hay = format!(
        "{} {} {} {}",
        e.to_agent.to_lowercase(),
        e.topic.to_lowercase(),
        e.payload.to_lowercase(),
        e.reply.as_deref().unwrap_or("").to_lowercase()
    );
    hay.contains(&q)
}

/// The filtered envelopes, newest first.
pub fn inbox_filtered(envelopes: &[Envelope], query: &str) -> Vec<Envelope> {
    sorted_newest_first(envelopes)
        .into_iter()
        .filter(|e| inbox_matches(e, query))
        .collect()
}

/// The reader's place when a surface arms FROM the inbox (the #39
/// contract): the row they came from, the filter to rebuild, and — wave
/// 960 — the SELECTED ENVELOPE's id. Every return door re-derives the
/// list from the board, and positions shift when a newer envelope lands
/// while the form or the detail is open; the id is the identity the
/// live refresh already rides (the 639 contract). The row stays as the
/// fallback for an envelope gone from the view.
#[derive(Clone)]
pub(crate) struct InboxReturn {
    pub row: usize,
    pub id: Option<String>,
    pub query: crate::text_editor::TextEditor,
}

impl std::fmt::Debug for InboxReturn {
    /// The reader's place: the row fallback and the envelope id — the
    /// filter editor's inner text is noise in a modal dump.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InboxReturn")
            .field("row", &self.row)
            .field("id", &self.id)
            .finish()
    }
}

/// The cursor a return door lands on: the envelope's id decides (the
/// 639 identity — positions shift, ids don't), the saved row is the
/// honest fallback, clamped to the view the way `refresh` clamps (a
/// list that moved under the reader never puts the cursor off-list).
pub(crate) fn cursor_for_return(visible: &[Envelope], back: &InboxReturn) -> usize {
    back.id
        .as_deref()
        .and_then(|id| visible.iter().position(|e| e.id == id))
        .unwrap_or(back.row)
        .min(visible.len().saturating_sub(1))
}

/// The words an inbox row verb speaks when its row is missing (the 841
/// rule — a verb the modal's hints advertise never swallows): `⏎` opens
/// the detail, `y` yanks, `x` withdraws, and on an empty list (or a filter
/// matching nothing) each used to return with no words at all. The
/// situation decides the words: an empty inbox teaches `s` (which opens
/// the send form even from an empty list — the 838 contract); envelopes
/// the filter hides teach `/` (re-edit it — esc would close the whole
/// inbox, not the filter).
pub(crate) fn row_missing_words(mail: &[Envelope]) -> String {
    if mail.is_empty() {
        "no envelopes — s sends one".into()
    } else {
        "no envelopes match the filter".into()
    }
}

/// The live inbox (the journal's wave-14 lesson): while the modal is open it
/// re-reads the board each frame — a `s` sent elsewhere lands IN the open
/// list, and the state marks flip (queued → delivered → replied) as the
/// engine works, no Esc+M reopen. Cursor identity is the SELECTED
/// ENVELOPE's id: positions shift when a newer envelope lands on top, the
/// selection must not. A selection that is gone (withdrawn out of the
/// filter, envelope pruned) clamps honestly. `query`/`typing` belong to the
/// modal and are not touched here — refresh only replaces `mail` and moves
/// `cursor` inside the FILTERED view it indexes.
///
/// `locally_failed` carries the ids the operator JUST withdrew (`x`): the
/// board is a 5-s-cadence snapshot, so the live refresh would clobber the
/// just-patched ✗ back to the stale mark — the toast says "withdrawn" while
/// the row keeps its old mark (the wave-743 live find). The flip stays
/// until the board agrees (or the row is gone); then the id is spent.
pub fn refresh(
    mail: &mut Vec<Envelope>,
    cursor: &mut usize,
    query: &str,
    live: &[Envelope],
    board_mail: &[Envelope],
    locally_failed: &mut Vec<String>,
) {
    let selected = inbox_filtered(mail, query)
        .get(*cursor)
        .map(|e| e.id.clone());
    *mail = sorted_newest_first(live);
    locally_failed.retain(|id| {
        // The quiet set holds until the BOARD's row agrees — the same
        // surface the lifecycle diff reads (note_envelopes runs on the
        // tick's snapshot BEFORE this render's refresh in the loop
        // order, so the drop can only happen after the diff consumed
        // the transition silently). The STORE flips at the press;
        // keying the drop on the store-merged mail reopened the 961
        // ghost window (the live 1319 find: the operator's own withdraw
        // rang `mail → … FAILED` AND the out-of-band pulse one engine
        // tick later, because the store already said failed while the
        // board still said queued). A letter the board has not shown
        // yet holds its id — its first sighting must stay quiet too.
        // A letter gone from BOTH the board and the store truth can
        // never carry a transition again — its id spends (no leak).
        let board_failed = board_mail
            .iter()
            .any(|e| e.id == *id && e.state == "failed");
        let gone_everywhere =
            !board_mail.iter().any(|e| e.id == *id) && !mail.iter().any(|e| e.id == *id);
        // The verdict still SHOWS at once: the store truth paints the
        // row (the patch covers the store-read-error fallback, whose
        // rows came from the board mirror).
        if let Some(row) = mail.iter_mut().find(|e| e.id == *id) {
            if row.state != "failed" {
                row.state = "failed".into();
            }
        }
        !(board_failed || gone_everywhere)
    });
    let visible = inbox_filtered(mail, query);
    // The selection rides its envelope's id; when that envelope is gone the
    // cursor stays at the same SCREEN position (clamped) — no jump to the
    // ends, the operator's eye keeps its row.
    *cursor = selected
        .and_then(|id| visible.iter().position(|e| e.id == id))
        .unwrap_or(*cursor)
        .min(visible.len().saturating_sub(1));
}

/// The open envelope DETAIL follows the board the same way the list does
/// (wave 639's rule, its sibling hole — wave 797): a reply that lands while
/// you read shows up without esc+reopen, and `y` in the detail yanks what
/// exists NOW (the old detail held the open-time snapshot forever — the
/// reply you opened it for stayed invisible). An envelope gone from the
/// board (withdrawn elsewhere) keeps the last known snapshot — a reading
/// surface never closes itself (the invisible-close class).
pub fn refresh_detail(env: &mut Envelope, live: &[Envelope]) {
    if let Some(fresh) = live.iter().find(|e| e.id == env.id) {
        *env = fresh.clone();
    }
}

/// What `y` yanks from an envelope: the REPLY when it exists (the agent's
/// answer — the thing you'd paste into your editor), else the payload.
/// `None` when both are empty (an empty OSC52 would CLEAR the clipboard).
pub fn yankable(e: &Envelope) -> Option<String> {
    // What you copy is what you SAW: every reading surface strips these
    // words (the store borders strip host text at write — replied/failed;
    // the row preview and the detail render strip again), so the copy —
    // the LAST border, the exit to other apps — strips its own. The
    // payload is the operator's verbatim bytes by design (the compose
    // takes a paste as-is; a piped `--color` tool output rides it), so
    // without this strip the reader would see clean text and paste ANSI
    // garbage with a toast counting the invisible bytes (the 153/154
    // class on the mail's copy exit; wave 1124).
    let reply = drover_core::workflow::strip_ansi(e.reply.as_deref().unwrap_or("").trim())
        .trim()
        .to_string();
    if !reply.is_empty() {
        return Some(reply);
    }
    let payload = drover_core::workflow::strip_ansi(e.payload.trim());
    (!payload.trim().is_empty()).then(|| payload.trim().to_string())
}

/// `R` (resend): a SPENT letter (✗ failed / ✓ replied) re-opens the send
/// form prefilled with the same to/topic/payload — a FRESH envelope (a new
/// id; the old letter keeps its verdict, the 884 family: the operator's
/// hand never rewrites it). This is the board's `R re-arm` twin on the mail
/// carrier: after the verdict the operator has a hand, not a hand-copy
/// (yank the payload, open `s`, retype the topic).
/// The branch reads the STORE row, not the snapshot (the 963 rule on the
/// new verb: the board row is a 5-s display; a QUEUED snapshot that already
/// delivered would otherwise let a duplicate letter fly while the original
/// is still in the agent's context). A letter still in flight refuses —
/// x is its verb; a letter gone from the store refuses too.
/// The reader's place rides as identity (the 930/960 contract): submit and
/// esc return the reader to their row through the inbox, the way `s` keeps.
/// Returns true when the form armed (the caller must return past its
/// modal-re-put tail); false leaves the caller's modal standing (the
/// refusal keeps the list / the detail the reader sits on).
pub(crate) fn open_resend_form(
    ui: &mut Ui,
    e: &Envelope,
    row: usize,
    query: &crate::text_editor::TextEditor,
) -> bool {
    let verdict = ui
        .store
        .envelopes()
        .ok()
        .and_then(|all| all.into_iter().find(|m| m.id == e.id))
        .map(|r| r.state)
        .unwrap_or_else(|| "gone".into());
    match verdict.as_str() {
        "failed" | "replied" => {
            ui.modal = Some(Modal::SendForm {
                field: 0,
                to: crate::text_editor::TextEditor::new(e.to_agent.as_str(), true),
                topic: crate::text_editor::TextEditor::new(e.topic.as_str(), true),
                payload: crate::text_editor::TextEditor::new_verbatim(&e.payload, true),
                inbox_return: Some(InboxReturn {
                    row,
                    id: Some(e.id.clone()),
                    query: query.clone(),
                }),
            });
            true
        }
        "queued" | "delivered" => {
            toast(ui, "still in flight — x withdraws it first".into(), true);
            false
        }
        _ => {
            toast(ui, "gone from the store — nothing to resend".into(), true);
            false
        }
    }
}

/// Which withdraw arm landed. The list caller patches its snapshot row
/// only on `Queued` (the delivered branch's ✗ rides the quiet set +
/// live refresh, as before); the detail reader needs no patch at all —
/// its envelope re-derives live (`refresh_detail`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WithdrawArm {
    /// The store flipped: queued → failed, the delivery stops.
    Queued,
    /// The store flipped: the TaskCancel detached (the 745 wire honesty)
    /// — the real verdict speaks from the drain.
    Delivered,
    /// Nothing to stop (or the store refused) — the refusal already
    /// spoke; the caller's surface stands.
    Refused,
}

/// The ONE withdraw arm — the inbox list's `x` and the envelope detail's
/// `x` share it (the 963 rule's third verb: `s` and `R` already answer in
/// the reading place; the stop hand does too — the resend refusal's own
/// words said "x withdraws it first" to a reader whose `x` was dead).
/// The STORE row decides, not the snapshot (the 963 root): a queued
/// letter stops with a verdict; a DELIVERED one is withdrawn harder —
/// its running task gets TaskCancel on the host (the wave-97 mechanism);
/// terminal rows refuse honestly. The quiet set (`locally_failed_mail`)
/// joins at the press on BOTH landed arms — the board's queued/delivered
/// → failed transition is this very withdraw catching up, not news (the
/// 961 ghost must not speak over the honest verdict).
pub(crate) fn withdraw_envelope(ui: &mut Ui, e: &Envelope) -> WithdrawArm {
    // The board row is a 5-s snapshot; the STORE is the truth the write
    // lands on. A queued-looking row that is already delivered in the
    // store takes the CANCEL branch (the queued branch would skip the
    // TaskCancel — the task kept running while the row claimed
    // "withdrawn — the delivery stops"). The store read is local and
    // inline (the cancel confirm reads its store row the same way).
    let real = ui
        .store
        .envelopes()
        .ok()
        .and_then(|all| all.into_iter().find(|m| m.id == e.id));
    let verdict = real.as_ref().map(|r| r.state.as_str());
    match verdict {
        Some("queued") => {
            match ui
                .store
                .set_envelope_failed(&e.id, drover_core::envelope::WITHDRAWN_BY_OPERATOR)
            {
                Ok(()) => {
                    toast(ui, "withdrawn — the delivery stops".into(), false);
                    let _ = ui.wake.try_send(());
                    // The row flip rides `locally_failed_mail` until the
                    // board agrees — and the same set keeps the lifecycle
                    // toast quiet: the board's queued → failed transition
                    // is this very withdraw catching up, not news (the
                    // 961 live ghost frame).
                    ui.locally_failed_mail.push(e.id.clone());
                    WithdrawArm::Queued
                }
                Err(err) => {
                    toast(ui, format!("withdraw: {err:#}"), true);
                    WithdrawArm::Refused
                }
            }
        }
        Some("delivered") => {
            // The task id comes from the STORE row: a queued-looking
            // snapshot carries task_id None, but the delivery wrote it —
            // the cancel must name the REAL task (the snapshot's None
            // would refuse "delivered without a task id" for a letter
            // whose cancel could still land). THE REFUSAL KEEPS THE
            // READER'S SURFACE: the old early-return skipped the list's
            // tail re-put and closed the whole inbox on this refusal.
            let Some(task) = real.as_ref().and_then(|r| r.task_id.clone()) else {
                toast(
                    ui,
                    "delivered without a task id — cannot cancel".into(),
                    true,
                );
                return WithdrawArm::Refused;
            };
            match ui
                .store
                .set_envelope_failed(&e.id, drover_core::envelope::WITHDRAWN_BY_OPERATOR)
            {
                Ok(()) => {
                    // The quiet set joins AT THE PRESS (the queued
                    // branch's rule): the board's delivered → failed
                    // transition rides the wake — faster than this
                    // cancel's round trip — and the lifecycle toast must
                    // not speak it (the 961 ghost window). The cancel's
                    // REAL outcome decides the words: on a down host the
                    // task keeps running and the operator must hear that
                    // (wave 744 — the old code discarded the wire result
                    // and toasted "cancelled" regardless). Wave 745: the
                    // cancel DETACHES like every pane verb — the keypress
                    // returns at once, the outcome speaks from the drain
                    // (finish_withdraw: words, journal, row flip) with
                    // the same honesty.
                    ui.locally_failed_mail.push(e.id.clone());
                    let _ = ui.wake.try_send(());
                    ui.send_detached(
                        &e.to_agent,
                        crate::ui::SendKind::Withdraw {
                            task: task.clone(),
                            host: e.to_agent.clone(),
                            envelope: e.id.clone(),
                        },
                        drover_core::remote_agents_shared::Command::TaskCancel { id: task },
                    );
                    WithdrawArm::Delivered
                }
                Err(err) => {
                    toast(ui, format!("withdraw: {err:#}"), true);
                    WithdrawArm::Refused
                }
            }
        }
        Some("replied") => {
            // The letter completed its arc: the answer rode home. There
            // is nothing to stop (the task is over) and the verdict
            // stands — a withdraw here used to erase the ✓ into a
            // lying ✗.
            toast(ui, "already answered — nothing to withdraw".into(), true);
            WithdrawArm::Refused
        }
        Some("failed") => {
            // The verdict is spent (a withdraw or a real failure): the
            // operator's hand stops at the first verdict (the 884 rule).
            toast(
                ui,
                "already withdrawn or failed — the verdict stands".into(),
                true,
            );
            WithdrawArm::Refused
        }
        None => {
            toast(ui, "gone from the store — nothing to withdraw".into(), true);
            WithdrawArm::Refused
        }
        Some(_) => {
            toast(
                ui,
                "only queued or delivered messages can be withdrawn".into(),
                true,
            );
            WithdrawArm::Refused
        }
    }
}

/// The envelope detail's keys: scroll (j/k, PgUp/PgDn/space, g/G Home/End),
/// the horizontal slice (←/→ — the reading family's contract, wave 19/862:
/// window by logical lines, slice the wide ones, no re-wrap), `y` yank
/// (reply preferred, then payload — OSC52 + toast), Esc returns to the
/// INBOX at the row the reader came from (the mail list re-derives from the
/// board; the filter and the place are preserved).
#[allow(clippy::too_many_arguments)] // the modal's full state (the transcript's shape)
pub(crate) fn detail_key(
    ui: &mut Ui,
    board: &Board,
    env: Envelope,
    scroll: usize,
    mut hx: usize,
    row: usize,
    query: crate::text_editor::TextEditor,
    key: &KeyEvent,
) -> Result<()> {
    let mut scroll = scroll;
    match key.code {
        KeyCode::Esc => {
            // The reader returns to THEIR envelope, not to a number: the
            // mail re-derives below from the STORE truth (the 963 rule on
            // the read side — the board is only the read-error fallback),
            // and a letter that landed while the detail was open shifted
            // every row (the live detail even swapped the reply in under
            // the reader). The id is the identity (the 639 contract on the
            // return doors), the saved row is the fallback.
            let mail = store_mail(ui.store.envelopes(), &board.envelopes);
            let visible = inbox_filtered(&mail, query.as_str());
            let back = InboxReturn {
                row,
                id: Some(env.id.clone()),
                query,
            };
            let cursor = cursor_for_return(&visible, &back);
            ui.modal = Some(Modal::Inbox {
                mail,
                cursor,
                query: back.query,
                typing: false,
            });
            return Ok(());
        }
        KeyCode::Char('y') => match yankable(&env) {
            Some(text) => crate::ui::yank_out(ui, &text),
            None => toast(ui, "nothing to copy".into(), true),
        },
        // `R`: resend the letter you are reading — the verb lives here
        // because the detail is where the why (and the payload) are read.
        // The store truth decides (the 963 rule, the same helper the list
        // keeps); a refusal falls to the tail and this detail stands, an
        // arm swaps to the form and returns — the reader's row rides in
        // the return (the inbox is the family's home; the 930 contract).
        KeyCode::Char('R') => {
            if open_resend_form(ui, &env, row, &query) {
                return Ok(());
            }
        }
        // `x`: withdraw the letter you are READING — the stop hand lives
        // where the read happens (the 963 rule's third verb: `s` and `R`
        // already answer here, and the resend refusal's words point at
        // this very key). The ONE arm decides by the store row; every
        // refusal keeps this detail standing, and a landed verdict
        // re-puts too — the envelope re-derives its ✗ live
        // (`refresh_detail`), the reader watches the stop land on the
        // letter they read (the tail re-put below carries the modal).
        KeyCode::Char('x') => {
            withdraw_envelope(ui, &env);
        }
        // `o`: the reading place's bench door (the 1030/1033/1034
        // family — the detail NAMES both ends, and `to_agent` is the
        // letter's working end: the agent the follow-up runs on). The
        // resolver's truth decides (the 909 rule); a ghost — a peer that
        // left the roster — refuses in words and this detail STANDS (the
        // 841 rule — an advertised verb never swallows; the 800 rule — a
        // reading surface never closes itself). The landing closes BOTH
        // windows: [1] is where you now are. The dispatcher handed this
        // handler a CLONE of the modal — clearing ui.modal HERE is the
        // close (the 1034 lesson: an early return alone leaves the
        // snapshot standing — the invisible-modal class).
        KeyCode::Char('o') => {
            let address = env.to_agent.clone();
            if let Err(words) = crate::workflows::aim_screen_at(ui, board, &address) {
                toast(ui, words, true);
            } else {
                ui.modal = None;
                return Ok(());
            }
        }
        // `s`: compose a NEW letter to the same host, from where you
        // read — the reading place's FIFTH verb (y yanks the answer,
        // x stops the flight, o watches the agent, R repeats the
        // contract verbatim, s writes fresh). The reader's place rides
        // in the return (the 960
        // identity): the form's esc and the submit's tail land the
        // inbox on THEIR envelope — the same doors the list's `s` and
        // this detail's R go through. Any letter state composes: a
        // spent letter is exactly when a fresh word is needed (that is
        // R's half: the contract repeats; this one writes a new one).
        KeyCode::Char('s') => {
            ui.modal = Some(Modal::SendForm {
                field: 0,
                to: crate::text_editor::TextEditor::new(env.to_agent.as_str(), true),
                topic: crate::text_editor::TextEditor::new("", true),
                payload: crate::text_editor::TextEditor::new("", true),
                inbox_return: Some(InboxReturn {
                    row,
                    id: Some(env.id.clone()),
                    query,
                }),
            });
            return Ok(());
        }
        KeyCode::Down | KeyCode::Char('j') => scroll = scroll.saturating_add(1),
        KeyCode::Up | KeyCode::Char('k') => scroll = scroll.saturating_sub(1),
        KeyCode::PageDown | KeyCode::Char(' ') => {
            scroll = scroll.saturating_add(crate::transcript::TRANSCRIPT_PAGE);
        }
        KeyCode::PageUp => scroll = scroll.saturating_sub(crate::transcript::TRANSCRIPT_PAGE),
        KeyCode::Home | KeyCode::Char('g') => scroll = 0,
        KeyCode::End | KeyCode::Char('G') => scroll = usize::MAX,
        KeyCode::Left => hx = hx.saturating_sub(1),
        KeyCode::Right => hx = hx.saturating_add(1),
        _ => {}
    }
    ui.modal = Some(Modal::EnvelopeDetail {
        env,
        scroll,
        hx,
        row,
        query,
    });
    Ok(())
}

/// The state line's WORDS (the 1105 contract, one string for every
/// surface that speaks a letter's state — the UI detail and the CLI's
/// full dump can never drift): the mark carries the verdict class, these
/// words carry the cause — a withdrawal must never read as a delivery
/// failure again, a waiting letter says what it is doing.
pub fn state_words(e: &Envelope) -> String {
    if e.is_withdrawn() {
        // The operator stopped this letter: the ✗ is the verdict,
        // the words are the cause (the live find, wave 1105 — the
        // old words called a deliberate stop "delivery or
        // collection failed", a delivery failure that never was).
        "withdrawn by operator".into()
    } else {
        match e.state.as_str() {
            "queued" => "waiting for delivery".into(),
            "delivered" => "in the agent's context".into(),
            "replied" => "answered".into(),
            "failed" => "delivery or collection failed".into(),
            other => format!("unknown: {other}"),
        }
    }
}

/// The full detail of one envelope: every field the operator could need —
/// to/from, state with age, topic, the payload, and the reply.
pub fn inbox_detail(e: &Envelope) -> Vec<String> {
    let mut out = vec![
        format!("to     {}", e.to_agent),
        format!("from   {}", e.from),
        format!("state  {} {}", state_mark(&e.state), state_words(e)),
    ];
    // WHY a queued letter still waits (wave 742 live find): the engine's
    // newest delivery word, verbatim, carried by the read model. The
    // `note` label is the workflow contract's word for the engine's own
    // voice about the state.
    if let Some(note) = e.delivery_note.as_deref() {
        if !note.is_empty() {
            out.push(format!("note   {note}"));
        }
    }
    out.push(format!("topic  {}", e.topic));
    out.push(String::new());
    out.push("── payload ──".into());
    out.extend(crate::transcript::clean_lines(e.payload.trim()));
    if !out.last().is_some_and(std::string::String::is_empty) {
        out.push(String::new());
    }
    if !e.is_withdrawn() {
        // A withdrawal is not an answer: the state line above carries the
        // verdict and its cause — a `── reply ──` section here would dress
        // the operator's own stop as a reply that arrived.
        out.push("── reply ──".into());
        match e.reply.as_deref() {
            Some(r) if !r.trim().is_empty() => out.extend(crate::transcript::clean_lines(r.trim())),
            _ => out.push("(no reply yet)".into()),
        }
    }
    out
}

/// The envelope title's words (the 773 rule — a hint only where it acts,
/// the 862 family vocabulary): the identity and the place ALWAYS (the 741
/// priority — they sit first), the verbs fill the REST under the REAL
/// paint budget (the 868 contract — `width` is the popup's inner width)
/// and yield WHOLE segments from the tail when the identity is wide — the
/// old quoted format clipped mid-word: a wide identity ate "esc inb" off
/// the paint, the way out half-painted. `esc inbox` sits last and never
/// yields (the verbs_line grammar); the reading place only where it acts
/// — a vertical overflow names the position (`↑↓ scroll 5/18`), a
/// horizontal cut names the window (`x3+`; `x0+` = at the head, more to
/// the right — ← reaches it). A letter that fits whole keeps the quiet
/// line: a `1/9` on a fitting page is a lie about needing to scroll. An
/// identity wider than the whole row still clips (the 741 priority's own
/// limit: the words stay in the string, the paint decides).
pub(crate) fn envelope_title(
    e: &Envelope,
    overflow_v: bool,
    overflow_h: bool,
    scroll: usize,
    total: usize,
    hx: usize,
    width: usize,
) -> String {
    let (from, to, topic) = (&e.from, &e.to_agent, &e.topic);
    let mut pos = Vec::new();
    if overflow_v {
        pos.push(format!("↑↓ scroll {}/{}", scroll + 1, total.max(1)));
    }
    if overflow_h {
        pos.push(format!("x{hx}+"));
    }
    let mut head = format!(" {from} → {to} · {topic}");
    if !pos.is_empty() {
        head.push_str(&format!(" · {}", pos.join(" · ")));
    }
    let budget = width.saturating_sub(unicode_width::UnicodeWidthStr::width(head.as_str()) + 3);
    let verbs = crate::ui::verbs_line(
        budget,
        [
            "s send",
            "x withdraw",
            "R resend",
            "y yank",
            "o screen",
            "esc inbox",
        ]
        .as_slice(),
        1,
    );
    format!("{head} · {verbs} ")
}

/// The full detail of one letter, the reading family's way (the 862
/// contract — the transcript/detail decision, BACKLOG #4: "re-wrap не
/// делаем — точный скролл требует слайса"): the window is
/// `skip(scroll) · take(inner_h)` over LOGICAL lines and the wide lines
/// slice horizontally at `hx` (char-safe). The old render handed a
/// pre-windowed list to a wrapping Paragraph: logical lines that wrapped
/// ate display rows, so at the max scroll the TAIL of the letter —
/// usually the reply, the thing the reader opened it for — sat below the
/// fold, unreachable: `clamp_scroll` counts logical lines and allowed no
/// further scroll. Now the math and the paint agree.
pub(crate) fn render_envelope_detail(
    f: &mut ratatui::Frame,
    area: Rect,
    env: &drover_core::envelope::Envelope,
    scroll: &mut usize,
    hx: &mut usize,
) {
    let lines = crate::inbox::inbox_detail(env);
    let total = lines.len();
    let inner_h = area.height.saturating_sub(2) as usize;
    let inner_w = area.width.saturating_sub(2) as usize;
    // The leading space rides INSIDE the sliced string, so it counts into
    // the widest line (the slice is the paint's exact budget) — in DISPLAY
    // columns (the wave-871 discipline): a wide-glyph payload measures
    // 2 cells per glyph, and a char-counted width under-reported the
    // overflow, left the title quiet and the tail unreachable (the live
    // letter of w871: 100 chars, 188 columns, no x-word, marker invisible).
    let widest = lines
        .iter()
        .map(|l| unicode_width::UnicodeWidthStr::width(l.as_str()) + 1)
        .max()
        .unwrap_or(0);
    // The render clamps BOTH offsets each frame — the letter can flip
    // under the reader (refresh_detail swaps in the reply when it lands;
    // the 862 rule: the keys read the window from the CURRENT lines).
    *scroll = crate::transcript::clamp_scroll(*scroll, total, inner_h.max(1));
    *hx = crate::hscroll::clamp_h(*hx, widest, inner_w);
    let overflow_v = total > inner_h;
    let overflow_h = widest > inner_w;
    let title = envelope_title(env, overflow_v, overflow_h, *scroll, total, *hx, inner_w);
    let rows: Vec<Line> = lines
        .iter()
        .skip(*scroll)
        .take(inner_h.max(1))
        .map(|l| {
            Line::from(Span::styled(
                crate::hscroll::window(&format!(" {l}"), *hx, inner_w),
                Style::new().fg(PAL.text),
            ))
        })
        .collect();
    let p = Paragraph::new(rows).block(
        Block::new()
            .borders(Borders::ALL)
            .border_style(Style::new().fg(PAL.border))
            .title(title),
    );
    f.render_widget(p, area);
}

/// The delivered withdraw's outcome words (wave 744 live find): the wire
/// result decides what may be SAID. "Cancelled" is claimed only when the
/// wire CONFIRMED the TaskCancel — a down/frozen host used to get the same
/// success toast (`let _` discarded the result) while its task kept
/// running, and the operator believed it dead. A refusal and a silence are
/// not distinguished here (both arrive as `Err`): "did not land" is true
/// for either, and the verbatim wire words ride along. Returns (toast
/// text, toast is an error, journal line — the evidence).
pub(crate) fn withdraw_outcome(
    cancel: &Result<drover_core::remote_agents_shared::CommandResult>,
    task: &str,
    host: &str,
) -> (String, bool, String) {
    let short: String = task.chars().take(8).collect();
    match cancel {
        Ok(_) => (
            format!("withdrawn — task {short} cancelled on {host}"),
            false,
            // The journal speaks the id8 like every other line (811's
            // currency; the delivered line rides the same rule since
            // 817, and `drover log <task-id8>` opens this very
            // evidence — the full uuid here was the 744 pin, reversed:
            // the machine truth stays in the envelope row's task_id).
            format!("task {short} cancelled on {host}"),
        ),
        Err(err) => (
            format!("withdrawn — the cancel did not land ({err:#})"),
            true,
            format!("the cancel did not land on {host}: {err:#}"),
        ),
    }
}

/// The inbox modal's keys — the interactive layer over the pure
/// filtering/marks: j/k move, PgUp/PgDn page, `/` filters, `y` yanks via
/// OSC52, `x` withdraws a queued envelope (the delivery stops) or cancels
/// a delivered one's task, `⏎` opens the full-screen detail, esc closes.
/// The filter is a REAL editor (wave 795, the 792/793/794 class): while
/// typing, ←/→ move the caret, ctrl+a/e/u/k/w/d/y edit mid-line, Delete
/// deletes forward; Enter keeps the filter and the caret leaves it (an
/// applied filter claims no focus, the 794 rule).
pub(crate) fn modal_key(
    ui: &mut Ui,
    board: &Board,
    mut mail: Vec<drover_core::envelope::Envelope>,
    mut cursor: usize,
    mut query: crate::text_editor::TextEditor,
    mut typing: bool,
    key: &KeyEvent,
) -> Result<()> {
    // While typing, editing keys feed the filter (the journal's pattern,
    // now with the editor's caret); Enter keeps it. Otherwise: j/k move,
    // g/G ends, Esc closes (Inbox is in modals()). The render draws the
    // filtered rows and the selected envelope's detail below.
    let visible = inbox_filtered(&mail, query.as_str());
    let n = visible.len();
    match key.code {
        KeyCode::Esc => {
            ui.modal = None;
            return Ok(());
        }
        KeyCode::Enter => {
            if typing {
                typing = false;
            } else {
                // ⏎ on a row: the full-screen detail (long replies
                // read whole, scrollable — the transcript pattern).
                // A FRESH read opens at the head: both windows reset (the
                // 862 contract — a stale window from the last letter must
                // not eat the next one's head).
                if let Some(e) = visible.get(cursor) {
                    ui.modal = Some(Modal::EnvelopeDetail {
                        env: e.clone(),
                        scroll: 0,
                        hx: 0,
                        row: cursor,
                        query: query.clone(),
                    });
                    return Ok(());
                }
                toast(ui, row_missing_words(&mail), true);
            }
        }
        KeyCode::Down | KeyCode::Char('j') if !typing => {
            cursor = (cursor + 1).min(n.saturating_sub(1));
        }
        KeyCode::Up | KeyCode::Char('k') if !typing => cursor = cursor.saturating_sub(1),
        KeyCode::Home | KeyCode::Char('g') if !typing => cursor = 0,
        KeyCode::End | KeyCode::Char('G') if !typing => cursor = n.saturating_sub(1),
        // `y`: yank the selected envelope's reply (or payload) via
        // OSC52 — copy the agent's answer into your editor.
        KeyCode::Char('y') if !typing => {
            if let Some(e) = visible.get(cursor) {
                match crate::inbox::yankable(e) {
                    Some(text) => crate::ui::yank_out(ui, &text),
                    None => toast(ui, "nothing to copy on this line".into(), true),
                }
            } else {
                toast(ui, row_missing_words(&mail), true);
            }
        }
        KeyCode::Char('x') if !typing => {
            // The STOP half of `s` — the ONE withdraw arm (the detail
            // reader shares it now): a queued envelope is withdrawn
            // before it delivers; a DELIVERED one is withdrawn
            // harder — its running task gets TaskCancel on the
            // host (the wave-97 mechanism). Terminal rows refuse
            // honestly, and a refusal keeps this list standing (the
            // tail re-put below) — the old no-task early-return
            // skipped the re-put and closed the whole inbox on a
            // speaking refusal (the 841 rule: a refusal names the
            // situation, it must not swallow the surface).
            if let Some(e) = visible.get(cursor).cloned() {
                let arm = withdraw_envelope(ui, &e);
                if arm == WithdrawArm::Queued {
                    // Patch the snapshot row: the ✗ shows NOW, the
                    // next publish cycle agrees (the delivered branch's
                    // ✗ rides the quiet set + refresh, as before).
                    if let Some(row) = mail.iter_mut().find(|m| m.id == e.id) {
                        row.state = "failed".into();
                    }
                }
            } else {
                toast(ui, row_missing_words(&mail), true);
            }
        }
        // `o`: the row's bench door (the 1030/1033 dictionary — the row
        // NAMES its recipient: `to_agent` is the agent the follow-up runs
        // on, the letter's working end). The resolver's truth decides
        // (the 909 rule): an exact id or a UNIQUE name lands; a ghost —
        // a peer that left the roster — refuses in words and this mail
        // STANDS with its cursor (the 841 rule — an advertised verb never
        // swallows; the 800 rule — a reading surface never closes
        // itself). The landing is the authoritative switch
        // ([Ui::select_agent]: panes, screen, copy mode reset — the 748
        // class) and the jump CLOSES the mail: [1] is where you now are.
        KeyCode::Char('o') if !typing => {
            if let Some(e) = visible.get(cursor) {
                let address = e.to_agent.clone();
                if let Err(words) = crate::workflows::aim_screen_at(ui, board, &address) {
                    toast(ui, words, true);
                } else {
                    // The dispatcher handed this handler a CLONE of the
                    // modal — clearing it HERE is the close (an early
                    // return alone would leave the snapshot standing: the
                    // invisible-modal class the key_close guard hunts).
                    ui.modal = None;
                    return Ok(()); // [1] is where you now are (the 1033 tail)
                }
            } else {
                toast(ui, row_missing_words(&mail), true);
            }
        }
        // `s`: write a new letter from where you read. The footer has
        // advertised `s send` since 773, but the key was dead here — the
        // form only opened from the board (the 838 live find). The prefill
        // is this view's currency: the selected envelope's host (the
        // board's `s` pre-fills the aimed agent); typing-over replaces it
        // (the 136 semantics), an empty inbox hands the form an empty `to`
        // and the submit refusal speaks as always. The form carries the
        // READER'S PLACE (#39): submit and esc return to this row, the
        // way the envelope detail's esc does.
        KeyCode::Char('s') if !typing => {
            // The place rides as IDENTITY (the 960 wave): the selected
            // envelope's id, not just its row — rows shift when a letter
            // lands while the form is open, the return resolves the id.
            let (to, id) = match visible.get(cursor) {
                Some(e) => (
                    crate::text_editor::TextEditor::new(e.to_agent.as_str(), true),
                    Some(e.id.clone()),
                ),
                None => (crate::text_editor::TextEditor::new("", true), None),
            };
            ui.modal = Some(Modal::SendForm {
                field: 0,
                to,
                topic: crate::text_editor::TextEditor::new("", true),
                payload: crate::text_editor::TextEditor::new("", true),
                inbox_return: Some(InboxReturn {
                    row: cursor,
                    id,
                    query,
                }),
            });
            // The tail re-puts the Inbox snapshot unconditionally — an arm
            // that swaps the modal must return through it (Esc/Enter do).
            return Ok(());
        }
        // `R`: resend a SPENT letter — the board's R re-arm twin (the
        // verdict is on the row; the hand follows it). The helper decides
        // by the STORE row (the 963 rule: a stale queued-looking snapshot
        // must not arm a duplicate letter); a refusal keeps this list (the
        // tail re-put below), an arm swaps to the form and returns past
        // the tail — the same door `s` goes through.
        KeyCode::Char('R') if !typing => {
            if let Some(e) = visible.get(cursor) {
                if open_resend_form(ui, e, cursor, &query) {
                    return Ok(());
                }
            } else {
                toast(ui, row_missing_words(&mail), true);
            }
        }
        KeyCode::PageDown if !typing => {
            cursor = crate::wf_filter::page_cursor(cursor, n, crate::inbox::INBOX_PAGE, true);
        }
        KeyCode::PageUp if !typing => {
            cursor = crate::wf_filter::page_cursor(cursor, n, crate::inbox::INBOX_PAGE, false);
        }
        KeyCode::Char('/') if !typing => typing = true,
        // The editor arm (typing): printable, Backspace/Delete, ←/→ caret
        // moves, ctrl-chords — the filter edits mid-line now (wave 795,
        // the 792/793/794 class). Keys the editor does not know answer
        // Some(false) and change nothing; either way the modal stays.
        _ if typing => {
            query.handle_key(key);
        }
        _ => {}
    }
    // The clamp reads the CURRENT query: the editor arm may just have
    // changed it, and a stale count would clamp the cursor off a row the
    // operator can still see (the backspace-widens case).
    let cursor = cursor.min(
        inbox_filtered(&mail, query.as_str())
            .len()
            .saturating_sub(1),
    );
    ui.modal = Some(Modal::Inbox {
        mail,
        cursor,
        query,
        typing,
    });
    Ok(())
}

// === the modals' renderers (the wave-147 mirror: keys AND render) ========

pub(crate) fn render_inbox(
    f: &mut ratatui::Frame,
    area: Rect,
    mail: &[drover_core::envelope::Envelope],
    cursor: usize,
    query: &crate::text_editor::TextEditor,
    typing: bool,
) {
    let now = drover_core::now_ms();
    let visible = crate::inbox::inbox_filtered(mail, query.as_str());
    let mut lines: Vec<Line> = Vec::new();
    // The filter line (wave 795 — the family renderer, `filter_line`):
    // the caret rides ITS position while typing (mid-line edits are
    // visible, not silent); an APPLIED filter claims no caret (the 794
    // rule — a glyph there would lie about the focus); the counter keeps
    // its columns however long the query grows.
    let suffix = if query.as_str().is_empty() && !typing {
        "(type to filter — host/topic/reply)".to_string()
    } else {
        format!("  ·  {} of {}", visible.len(), mail.len())
    };
    lines.push(Line::from(crate::filter_line::filter_line_spans(
        "filter ▏ ",
        query,
        &suffix,
        area.width.saturating_sub(2),
        typing,
    )));
    // The empty state SPEAKS (the 893 family: the journal's "no events
    // match", the palette's "no commands match", the board's
    // FILTER_HIDES_EVERY_ROW — the inbox was the last silent body: a
    // filter matching nothing painted bare rows-less air, and the
    // operator could not tell a hidden list from a broken one). ONE
    // dictionary with the row verbs (`row_missing_words`): the situation
    // decides the words — an empty mailbox teaches `s`, envelopes the
    // filter hides teach `/` (esc clears the filter, not the inbox).
    if visible.is_empty() {
        lines.push(Line::from(Span::styled(
            format!(" {}", crate::inbox::row_missing_words(mail)),
            Style::new().fg(PAL.subtext),
        )));
    }
    // The rows window: keep the cursor visible, capped so the detail
    // below always has room (the journal's window_start). The cap RIDES
    // THE PAINTED HEIGHT (the journal windows by body_h): the const 12
    // only ever bound at the standard size — on a short popup (60×16 ≈ 7
    // painted rows) rows 8+ clipped below the border while j/G/PgDn
    // walked the whole list, so the selection lived on a row nobody
    // could see and the detail below followed an invisible row (the 869
    // class: a const window against the painted truth; wave 957 live).
    let inner_h = area.height.saturating_sub(2) as usize;
    let rows_cap = inbox_rows_cap(inner_h);
    let row_start = crate::journal::window_start(cursor, rows_cap);
    // Build ONLY the windowed rows: a long inbox (hundreds) must not
    // render every line every frame.
    let window: Vec<&drover_core::envelope::Envelope> =
        visible.iter().skip(row_start).take(rows_cap).collect();
    let inner_w = area.width.saturating_sub(2) as usize;
    for (i, l) in crate::inbox::inbox_lines_ref(window, now)
        .iter()
        .enumerate()
    {
        let sel = row_start + i == cursor;
        lines.push(Line::from(Span::styled(
            // Sliced, not wrapped (the family's no-re-wrap rule): a row
            // wider than the modal must not eat display rows below — the
            // row math above is 1 row per envelope.
            format!(
                " {} ",
                crate::hscroll::window(l, 0, inner_w.saturating_sub(2))
            ),
            if sel {
                Style::new().fg(PAL.accent).bold()
            } else {
                Style::new().fg(PAL.text)
            },
        )));
    }
    if let Some(e) = visible.get(cursor) {
        lines.push(Line::from(""));
        // The inline PREVIEW is bounded and honest about it (the same
        // no-re-wrap class as the detail): the old render appended the
        // WHOLE letter below the rows and let the wrapping Paragraph eat
        // the fold — a long payload swallowed the modal and the reply
        // area never showed. Now it paints what fits and names the verb
        // that reads the rest.
        let avail = inner_h.saturating_sub(lines.len());
        if avail > 0 {
            let detail = crate::inbox::inbox_detail(e);
            let show = avail.saturating_sub(1); // one row for the tail word
            for l in detail.iter().take(show) {
                lines.push(Line::from(Span::styled(
                    format!(
                        " {}",
                        crate::hscroll::window(l, 0, inner_w.saturating_sub(1))
                    ),
                    Style::new().fg(PAL.text),
                )));
            }
            if detail.len() > show {
                lines.push(Line::from(Span::styled(
                    "  … ⏎ reads the whole letter",
                    Style::new().fg(PAL.subtext),
                )));
            }
        }
    }
    let p = Paragraph::new(lines).block(
        Block::new()
            .borders(Borders::ALL)
            .border_style(Style::new().fg(PAL.border))
            .title({
                // The budget is the PAINT, not a const (the 868 contract,
                // wave 1036 — the detail title's grammar): the count words
                // (" inbox — N envelopes · ") grow with the mailbox, and
                // a fixed budget either starved the verbs or bet on a
                // worst-case prefix forever — the verbs line gets exactly
                // the columns the prefix leaves.
                // The count AGREES (the 1412 law, wave 1448 — the family's
                // survivor: the hand-rolled `N envelope(s)` shape said
                // "2 envelope(s)" while twelve other mouths had already
                // moved to the ONE derivation): zero = plural, one =
                // singular, the same `plural` the rest of the family
                // speaks.
                let count_words = format!(
                    "{} {}",
                    mail.len(),
                    drover_core::workflow::plural(mail.len(), "envelope", "envelopes")
                );
                let head = format!(" inbox — {count_words} · ");
                let budget =
                    inner_w.saturating_sub(unicode_width::UnicodeWidthStr::width(head.as_str()));
                // Wave 773: the title speaks the inbox's verbs, yielding
                // whole segments when narrow. The verbs SPEAK THE STATE
                // (the journal's typed footer grammar): while the caret
                // holds the filter s/R/x/y/o/j/k are dead (they gate on
                // `!typing`) — the words name what acts NOW.
                let verbs = if typing {
                    crate::ui::verbs_line(
                        budget,
                        ["letters filter", "←/→ caret", "⏎ keep", "esc close"].as_slice(),
                        1,
                    )
                } else {
                    // The door sells second (the 1033 grammar); R resend
                    // yields before the door and is taught by the DETAIL's
                    // title (where the verb lives — its own comment says
                    // so); / and j/k yield first (navigation: the filter
                    // line and the body teach them). Measured, the paint
                    // holds the same survivors at every count.
                    crate::ui::verbs_line(
                        budget,
                        [
                            "⏎ open",
                            "o screen",
                            "s send",
                            "x withdraw",
                            "y yank",
                            "R resend",
                            "/ filter",
                            "j/k move",
                            "esc close",
                        ]
                        .as_slice(),
                        1,
                    )
                };
                format!("{head}{verbs} ")
            }),
    );
    f.render_widget(p, area);
}

#[cfg(test)]
mod render_smoke_tests {
    use super::*;

    fn frame_string(w: u16, h: u16, draw: impl FnOnce(&mut ratatui::Frame, Rect)) -> String {
        let backend = ratatui::backend::TestBackend::new(w, h);
        let mut term = ratatui::Terminal::new(backend).unwrap();
        term.draw(|f| draw(f, Rect::new(0, 0, w, h))).unwrap();
        let buf = term.backend().buffer();
        (0..h)
            .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn env() -> Envelope {
        Envelope {
            id: "e1".into(),
            to_agent: "local".into(),
            topic: "wave156".into(),
            payload: "say pong".into(),
            from: "drover-kkk".into(),
            state: "delivered".into(),
            task_id: Some("t-1".into()),
            reply: None,
            created_at: 0,
            delivered_at: None,
            delivery_note: None,
        }
    }

    // --- the live inbox (wave 639, the journal's wave-14 pattern) ---------

    fn with_id(mut e: Envelope, id: &str, at: u64, state: &str, reply: Option<&str>) -> Envelope {
        e.id = id.into();
        e.created_at = at;
        e.state = state.into();
        e.reply = reply.map(str::to_string);
        e
    }

    #[test]
    fn refresh_lands_new_envelopes_in_the_open_inbox() {
        // The live find: an `s` sent while the inbox was open stayed
        // invisible until Esc+M. The open modal must pick it up.
        let a = env();
        let b = with_id(env(), "e2", 5_000, "queued", None);
        let mut mail = vec![a.clone()];
        let mut cursor = 0;
        refresh(
            &mut mail,
            &mut cursor,
            "",
            &[a.clone(), b.clone()],
            &[a.clone(), b.clone()],
            &mut Vec::new(),
        );
        assert_eq!(mail.len(), 2, "the new envelope landed");
        assert_eq!(mail[0].id, "e2", "newest first");
        assert_eq!(mail[1].id, "e1");
    }

    #[test]
    fn refresh_flips_the_state_mark_in_place() {
        let queued = with_id(env(), "e1", 0, "queued", None);
        let replied = with_id(env(), "e1", 0, "replied", Some("pong"));
        let mut mail = vec![queued];
        let mut cursor = 0;
        refresh(
            &mut mail,
            &mut cursor,
            "",
            std::slice::from_ref(&replied),
            std::slice::from_ref(&replied),
            &mut Vec::new(),
        );
        assert_eq!(mail[0].state, "replied", "the mark flips without reopen");
        assert_eq!(mail[0].reply.as_deref(), Some("pong"));
    }

    #[test]
    fn refresh_cursor_rides_the_selected_envelope_id() {
        // A newer envelope lands ON TOP: positions shift, the selection
        // must stay on ITS envelope (not on whatever took its index).
        let a = env();
        let b = with_id(env(), "e2", 5_000, "queued", None);
        let mut mail = vec![a.clone()];
        let mut cursor = 0; // a is selected
        refresh(
            &mut mail,
            &mut cursor,
            "",
            &[a.clone(), b.clone()],
            &[a.clone(), b.clone()],
            &mut Vec::new(),
        );
        assert_eq!(mail[cursor].id, "e1", "the selection rode its id");
    }

    #[test]
    fn refresh_clamps_when_the_selected_envelope_is_gone() {
        let a = env();
        let b = with_id(env(), "e2", 5_000, "queued", None);
        let mut mail = vec![a];
        let mut cursor = 0;
        // a vanished from the board (e.g. withdrawn elsewhere): the cursor
        // stays at the same screen position, clamped.
        refresh(
            &mut mail,
            &mut cursor,
            "",
            std::slice::from_ref(&b),
            std::slice::from_ref(&b),
            &mut Vec::new(),
        );
        assert_eq!(cursor, 0, "no jump to the ends");
    }

    #[test]
    fn store_mail_reads_the_letter_the_board_mirror_misses() {
        // The 963 rule on the READ side (the wave-979 live race): the
        // board's envelope mirror repaints on the engine's 5-s tick; a
        // letter that landed inside the window lives in the store only.
        // The read surfaces must see it — not the board's stale world.
        let board_world = vec![with_id(env(), "e1", 0, "queued", None)];
        let landed = with_id(env(), "e2", 5_000, "queued", None);
        let mail = store_mail(
            Ok(vec![landed, with_id(env(), "e1", 0, "queued", None)]),
            &board_world,
        );
        assert_eq!(mail.len(), 2, "the store's truth stands");
        assert_eq!(mail[0].id, "e2", "newest first — the landed letter on top");
    }

    #[test]
    fn store_mail_keeps_the_last_picture_when_the_store_read_fails() {
        // A transient store error must not blank the reader's list: the
        // board's last known picture stands (a reading surface never
        // closes itself — and never lies by vanishing).
        let board_world = vec![with_id(env(), "e1", 0, "queued", None)];
        let mail = store_mail(Err(anyhow::anyhow!("disk busy")), &board_world);
        assert_eq!(mail.len(), 1, "the fallback keeps the known picture");
        assert_eq!(mail[0].id, "e1");
    }

    #[test]
    fn refresh_keeps_a_local_withdraw_until_the_board_confirms() {
        // Wave 743 live find: `x` withdraws, the toast says "withdrawn",
        // and the row flipped BACK to the stale mark — the live refresh
        // replaced the snapshot with the 5-s-stale board on the next frame.
        // The local flip must survive until the board agrees.
        let delivered = with_id(env(), "e1", 0, "delivered", None);
        let mut mail = vec![with_id(env(), "e1", 0, "failed", None)]; // just patched by `x`
        let mut cursor = 0;
        let mut local = vec!["e1".to_string()];
        // The board is still stale (delivered): the ✗ holds.
        refresh(
            &mut mail,
            &mut cursor,
            "",
            std::slice::from_ref(&delivered),
            std::slice::from_ref(&delivered),
            &mut local,
        );
        assert_eq!(
            mail[0].state, "failed",
            "the local flip survives the stale board"
        );
        assert_eq!(local.len(), 1, "not confirmed yet — the id stays");
        // The board catches up: the row is failed FROM THE BOARD, and the
        // local knowledge is spent.
        let failed = with_id(env(), "e1", 0, "failed", None);
        refresh(
            &mut mail,
            &mut cursor,
            "",
            std::slice::from_ref(&failed),
            std::slice::from_ref(&failed),
            &mut local,
        );
        assert_eq!(mail[0].state, "failed");
        assert!(
            local.is_empty(),
            "the board confirmed — the id is forgotten"
        );
    }

    #[test]
    fn refresh_forgets_a_local_withdraw_whose_row_is_gone() {
        let survivor = with_id(env(), "e2", 5_000, "queued", None);
        let mut mail = vec![];
        let mut cursor = 0;
        let mut local = vec!["e-gone".to_string()];
        refresh(
            &mut mail,
            &mut cursor,
            "",
            std::slice::from_ref(&survivor),
            std::slice::from_ref(&survivor),
            &mut local,
        );
        assert!(local.is_empty(), "a vanished row spends the id (no leak)");
        assert_eq!(mail.len(), 1);
    }

    #[test]
    fn refresh_respects_the_filter_for_cursor_identity() {
        // The cursor indexes the FILTERED view: with a query matching only
        // a, a newer non-matching envelope must not move the selection.
        let a = env(); // topic "wave156"
        let b = with_id(env(), "e2", 5_000, "queued", None);
        let mut mail = vec![a.clone()];
        let mut cursor = 0;
        refresh(
            &mut mail,
            &mut cursor,
            "wave156",
            &[a.clone(), b.clone()],
            &[a.clone(), b.clone()],
            &mut Vec::new(),
        );
        assert_eq!(mail[cursor].id, "e1", "still on a inside the filter");
    }

    #[test]
    fn refresh_empty_live_is_safe() {
        let a = env();
        let mut mail = vec![a];
        let mut cursor = 0;
        refresh(&mut mail, &mut cursor, "", &[], &[], &mut Vec::new());
        assert!(mail.is_empty());
        assert_eq!(cursor, 0, "clamped, not underflowed");
    }

    #[test]
    fn render_inbox_paints_its_title_and_filter() {
        let mail = vec![env()];
        let s = frame_string(92, 14, |f, a| {
            render_inbox(
                f,
                a,
                &mail,
                0,
                &crate::text_editor::TextEditor::default(),
                false,
            );
        });
        assert!(s.contains(" inbox — 1 envelope "), "title: {s}");
        // The 92-col popup is the title's REAL paint (the 1034 lesson on
        // the 60-frame: a clipped paint pins nothing — the tail never
        // rendered there). The door sells second (1033 grammar), the way
        // out stays; `R resend` yields the width and is taught by the
        // DETAIL's title (its pure pin: envelope_title_names_the_place…).
        assert!(s.contains("o screen"), "the title sells the door: {s}");
        assert!(s.contains("esc close"), "the way out stays: {s}");
        assert!(s.contains("filter ▏"), "the filter line: {s}");
        assert!(s.contains("wave156"), "the row renders");
    }

    /// The measured budget (the 868 contract, wave 1036): a BIG mailbox
    /// grows the count words (" inbox — 40 envelopes · ") and the verb
    /// set must keep its columns — the budget is the prefix the paint
    /// really lays down, not a const that bet on one worst case.
    #[test]
    fn a_big_mailbox_keeps_the_verb_set_at_its_measured_budget() {
        let mail: Vec<Envelope> = (0..40)
            .map(|i| {
                let mut e = env();
                e.id = format!("e{i}");
                e.created_at = i as u64;
                e
            })
            .collect();
        let s = frame_string(92, 14, |f, a| {
            render_inbox(
                f,
                a,
                &mail,
                0,
                &crate::text_editor::TextEditor::default(),
                false,
            );
        });
        assert!(s.contains("40 envelopes"), "the count speaks: {s}");
        assert!(s.contains("o screen"), "the door keeps its columns: {s}");
        assert!(s.contains("x withdraw"), "the stop hand stays: {s}");
        assert!(s.contains("esc close"), "the way out stays: {s}");
    }

    /// The count AGREES (the 1412 law, wave 1448): zero = plural, one =
    /// singular, many = plural — the ONE derivation, no hand-rolled
    /// `(s)` survivor. Red on the old `N envelope(s)` shape by
    /// construction.
    #[test]
    fn the_inbox_count_agrees_zero_one_many() {
        let paint = |n: usize| {
            let mail: Vec<Envelope> = (0..n)
                .map(|i| {
                    let mut e = env();
                    e.id = format!("e{i}");
                    e.created_at = i as u64;
                    e
                })
                .collect();
            frame_string(92, 14, |f, a| {
                render_inbox(
                    f,
                    a,
                    &mail,
                    0,
                    &crate::text_editor::TextEditor::default(),
                    false,
                )
            })
        };
        let empty = paint(0);
        assert!(
            empty.contains(" inbox — 0 envelopes · "),
            "zero speaks plural: {}",
            empty.lines().next().unwrap_or("")
        );
        let one = paint(1);
        assert!(
            one.contains(" inbox — 1 envelope · "),
            "one speaks singular: {}",
            one.lines().next().unwrap_or("")
        );
        let two = paint(2);
        assert!(
            two.contains(" inbox — 2 envelopes · "),
            "many speaks plural: {}",
            two.lines().next().unwrap_or("")
        );
        assert!(
            !two.contains("envelope(s)"),
            "the (s) shape is gone: {}",
            two.lines().next().unwrap_or("")
        );
    }

    /// The title speaks the TYPING state (the journal's typed footer
    /// grammar, the 841 rule): while the caret holds the filter s/R/x/y/
    /// j/k are DEAD (they gate on `!typing`) — the words name what acts
    /// NOW and the idle verbs return when the caret leaves.
    #[test]
    fn the_inbox_title_speaks_the_typing_state_not_the_idle_verbs() {
        let mail = vec![env()];
        let s = frame_string(92, 14, |f, a| {
            render_inbox(
                f,
                a,
                &mail,
                0,
                &crate::text_editor::TextEditor::default(),
                true,
            );
        });
        assert!(
            s.contains("letters filter · ←/→ caret · ⏎ keep"),
            "the typing words: {s}"
        );
        for dead in [
            "⏎ open",
            "o screen",
            "s send",
            "R resend",
            "x withdraw",
            "y yank",
            "j/k move",
        ] {
            assert!(!s.contains(dead), "idle verb under the caret: {dead}: {s}");
        }
        assert!(s.contains("esc close"), "the way out never yields: {s}");
    }

    fn env_n(n: usize) -> String {
        format!("w957-env{n}")
    }

    /// The rows window rides the PAINTED height (the journal's body_h
    /// rule; the const 12 only ever bound at the standard size — wave
    /// 957: on a short popup rows 8+ clipped while j/G walked the whole
    /// list, the selection lived on a row nobody could see and the
    /// detail followed an invisible row). At the 60×16 popup (body 9,
    /// inner 7) the window is 3 rows and SLIDES with the cursor: the
    /// last row's envelope paints, the head yields, the tail word stays.
    #[test]
    fn the_inbox_window_slides_with_the_cursor_on_a_short_popup() {
        let mail: Vec<Envelope> = (1..=8)
            .map(|i| Envelope {
                topic: env_n(i),
                ..env()
            })
            .collect();
        // Cursor on the LAST row (G's landing): the window slides so the
        // selection paints — the head rows yield honestly.
        let s = frame_string(60, 9, |f, a| {
            render_inbox(
                f,
                a,
                &mail,
                7,
                &crate::text_editor::TextEditor::default(),
                false,
            )
        });
        assert!(s.contains(env_n(8).as_str()), "the cursor row paints: {s}");
        assert!(
            !s.contains(env_n(1).as_str()),
            "the yielded head is gone, not clipped mid-list: {s}"
        );
        assert!(
            s.contains("… ⏎ reads the whole letter"),
            "the detail's tail word survives narrow: {s}"
        );
        // Mid-list: the cursor row paints and the rows around it ride.
        let s = frame_string(60, 9, |f, a| {
            render_inbox(
                f,
                a,
                &mail,
                3,
                &crate::text_editor::TextEditor::default(),
                false,
            )
        });
        assert!(s.contains(env_n(4).as_str()), "the cursor row paints: {s}");
    }

    /// The standard size is byte-stable: the cap stays 12 — the same
    /// rows painted as before the painted-height rule, no slide for a
    /// list that fits.
    #[test]
    fn the_inbox_window_keeps_the_standard_cap() {
        assert_eq!(inbox_rows_cap(26), 12, "standard: the const binds");
        assert_eq!(inbox_rows_cap(7), 3, "60×16 popup: 7 − 4");
        assert_eq!(inbox_rows_cap(4), 1, "the floor: one row always");
        assert_eq!(inbox_rows_cap(0), 1, "degenerate: never zero");
        let mail: Vec<Envelope> = (1..=8)
            .map(|i| Envelope {
                topic: env_n(i),
                ..env()
            })
            .collect();
        let s = frame_string(92, 28, |f, a| {
            render_inbox(
                f,
                a,
                &mail,
                7,
                &crate::text_editor::TextEditor::default(),
                false,
            )
        });
        assert!(s.contains(env_n(1).as_str()), "the head still paints");
        assert!(s.contains(env_n(8).as_str()), "so does the cursor row");
    }

    /// The empty state SPEAKS at render (the 893 family — the journal's
    /// "no events match", the palette's "no commands match", the board's
    /// FILTER_HIDES_EVERY_ROW; the inbox was the last silent body: a
    /// filter matching nothing painted bare air). ONE dictionary with the
    /// row verbs (`row_missing_words`): a hiding filter speaks its own
    /// words, a genuinely empty mailbox teaches `s`. Neutralize the empty
    /// arm in render_inbox and both words vanish — the defect.
    #[test]
    fn the_inbox_speaks_when_the_filter_hides_every_row() {
        let mail = vec![env()];
        let mut q = crate::text_editor::TextEditor::default();
        q.insert("zzz-none");
        let s = frame_string(60, 14, |f, a| render_inbox(f, a, &mail, 0, &q, false));
        assert!(
            s.contains("no envelopes match the filter"),
            "a hiding filter names itself: {s}"
        );
        assert!(s.contains("0 of 1"), "the counter agrees: {s}");
        // A genuinely empty mailbox: the teach-`s` words, not the filter's.
        let s = frame_string(60, 14, |f, a| {
            render_inbox(
                f,
                a,
                &[],
                0,
                &crate::text_editor::TextEditor::default(),
                false,
            )
        });
        assert!(
            s.contains("no envelopes — s sends one"),
            "an empty mailbox teaches the send verb: {s}"
        );
    }

    #[test]
    fn an_applied_inbox_filter_claims_no_caret_and_keeps_the_counter() {
        // The 794 rule: a caret glyph on an APPLIED filter would claim a
        // focus the field does not have (wave 795 — the filter renders
        // through the family renderer now). While typing the caret rides
        // mid-line; the counter keeps its columns.
        let mail = vec![
            with_id(env(), "e1", 100, "replied", Some("INBOXPROOF")),
            with_id(env(), "e2", 200, "queued", None),
        ];
        let mut q = crate::text_editor::TextEditor::default();
        q.insert("INBOXPROOF");
        let s = frame_string(60, 14, |f, a| render_inbox(f, a, &mail, 0, &q, false));
        assert!(!s.contains('▕'), "an applied filter claims no caret: {s}");
        assert!(s.contains("1 of 2"), "the counter renders: {s}");
        q.set_cursor("INBOX".len());
        let s = frame_string(60, 14, |f, a| render_inbox(f, a, &mail, 0, &q, true));
        assert!(s.contains("INBOX▕PROOF"), "the caret sits mid-line: {s}");
        assert!(
            s.contains("1 of 2"),
            "the live counter keeps its columns while typing: {s}"
        );
    }

    #[test]
    fn render_envelope_detail_paints_its_title_and_payload() {
        let mut e = env();
        // An identity that FITS the 90-col title row (the 741 priority:
        // a wide identity clips the trailing verbs — pre-existing, the
        // title is a quoted format without a budget; this pin reads the
        // door's paint, so the fixture keeps the whole set visible).
        e.topic = "w".into();
        let mut scroll = 0usize;
        let mut hx = 0usize;
        // The popup's REAL width (92 — the 1034 lesson: a narrow frame
        // pins a clipped paint, the tail verbs never rendered there).
        let s = frame_string(92, 14, |f, a| {
            render_envelope_detail(f, a, &e, &mut scroll, &mut hx);
        });
        assert!(
            s.contains(" drover-kkk → local "),
            "identity leads bare (the 1034 swap — the prefix funded the door): {s}"
        );
        assert!(
            s.contains("o screen · esc inbox"),
            "the detail's title sells the door before the way out: {s}"
        );
        assert!(s.contains("say pong"), "the payload renders: {s}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use drover_core::now_ms;

    #[test]
    fn withdraw_outcome_says_cancelled_only_when_the_host_answered() {
        // Wave 744: the old code discarded the wire result — a down host
        // got the success toast while its task kept running. The words are
        // the result's now, and the journal carries the evidence.
        let ok: Result<drover_core::remote_agents_shared::CommandResult> =
            Ok(drover_core::remote_agents_shared::CommandResult::Ok);
        let (toast, is_err, journal) = withdraw_outcome(&ok, "be8d405f-9999", "local");
        assert!(!is_err, "an answered cancel is not an error");
        assert!(
            toast.contains("task be8d405f"),
            "short id on the toast: {toast}"
        );
        assert!(toast.contains("cancelled on local"), "{toast}");
        assert_eq!(
            journal, "task be8d405f cancelled on local",
            "the journal speaks the id8 like every line (the 744 pin \
             reversed: the handle opens the evidence via `drover log \
             <task-id8>`, the full id stays on the envelope row)"
        );
        assert!(
            !journal.contains("be8d405f-9999"),
            "no full uuid in the journal line: {journal}"
        );
        let dead: Result<drover_core::remote_agents_shared::CommandResult> =
            Err(anyhow::anyhow!("drover engine is gone (no reply)"));
        let (toast, is_err, journal) = withdraw_outcome(&dead, "be8d405f-9999", "kkk");
        assert!(is_err, "a silent host is an error toast");
        assert!(!toast.contains("cancelled"), "no kill is claimed: {toast}");
        assert!(toast.contains("did not land"), "{toast}");
        assert!(
            journal.contains("did not land on kkk"),
            "the journal names the host: {journal}"
        );
    }

    #[test]
    fn the_preview_carries_no_ansi_and_no_truncate_newline() {
        // The wave-720 live find: a failed reply stored raw rode ANSI SGR
        // sequences (`[91m[1m`) into the row, and `truncate`'s suffix
        // embedded a newline that rode into the Line (716's class). The row
        // is one clean line; the verbatim reply stays in `--full`.
        let e = env(
            "failed",
            Some("\u{1b}[0m > build · big-pickle \u{1b}[91m\u{1b}[1mError: \u{1b}[0mquota out"),
            100,
        );
        let line = inbox_line(&e, 150);
        assert!(!line.contains('\u{1b}'), "no escapes: {line}");
        assert!(!line.contains('['), "no SGR residue: {line}");
        assert!(!line.contains('\n'), "one line: {line}");
        assert!(
            line.contains("Error: quota out"),
            "the cause words survive: {line}"
        );
    }

    fn env(state: &str, reply: Option<&str>, at: u64) -> Envelope {
        Envelope {
            id: format!("e-{at}"),
            to_agent: "local".into(),
            topic: "review".into(),
            payload: "take another look".into(),
            from: "drover-kkk".into(),
            state: state.into(),
            task_id: None,
            reply: reply.map(std::convert::Into::into),
            created_at: at,
            delivered_at: None,
            delivery_note: None,
        }
    }

    #[test]
    fn inbox_detail_says_why_a_queued_letter_waits() {
        // Wave 742 live find: a letter queued on a refusing host showed
        // only "waiting for delivery" — the engine's why lived in
        // `drover log`. The note line rides the read model, verbatim.
        let mut stuck = env("queued", None, 100);
        stuck.delivery_note =
            Some("delivery retry: 057b6cd4: autonomous mode is not enabled on this host".into());
        let lines = inbox_detail(&stuck);
        let note = lines
            .iter()
            .find(|l| l.starts_with("note "))
            .expect("the why line is in the detail");
        assert!(
            note.contains("autonomous mode is not enabled"),
            "verbatim: {note}"
        );
        // Placement: the note speaks right after the state line, before
        // the topic (the state's own sentence and its why read together).
        let state_i = lines.iter().position(|l| l.starts_with("state ")).unwrap();
        let note_i = lines.iter().position(|l| l.starts_with("note ")).unwrap();
        let topic_i = lines.iter().position(|l| l.starts_with("topic ")).unwrap();
        assert!(state_i < note_i && note_i < topic_i, "note sits between");
        // No note — no line (a fresh letter carries no noise).
        let clean = inbox_detail(&env("queued", None, 200));
        assert!(
            clean.iter().all(|l| !l.starts_with("note ")),
            "no why — no note line"
        );
    }

    #[test]
    fn a_withdrawn_letter_speaks_the_withdrawal_not_a_delivery_failure() {
        // Live find (wave 1105): after `x` the detail's state line read
        // "✗ delivery or collection failed" — a deliberate stop rendered
        // as a delivery failure that never was. The row's preview told
        // the truth ("withdrawn by operator"); the state line lied.
        let mut w = env("failed", None, 100);
        w.reply = Some(drover_core::envelope::WITHDRAWN_BY_OPERATOR.into());
        let lines = inbox_detail(&w);
        let state = lines
            .iter()
            .find(|l| l.starts_with("state "))
            .expect("the state line is in the detail");
        assert!(
            state.contains("withdrawn by operator"),
            "the cause, verbatim: {state}"
        );
        assert!(
            !state.contains("delivery or collection failed"),
            "no false failure: {state}"
        );
        // A withdrawal is not an answer: no `── reply ──` section dressing
        // the operator's own stop as a reply that arrived.
        assert!(
            lines.iter().all(|l| l != "── reply ──"),
            "no fake reply section: {lines:?}"
        );
        // A REAL delivery failure keeps the delivery words and its reply.
        let f = env("failed", Some("the host died mid-run"), 100);
        let lines = inbox_detail(&f);
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with("state ") && l.contains("delivery or collection failed")),
            "the failure's own words: {lines:?}"
        );
        assert!(lines.contains(&"── reply ──".to_string()));
        assert!(lines.contains(&"the host died mid-run".to_string()));
    }

    #[test]
    fn marks_cover_the_states_and_rows_sort_newest_first() {
        assert_eq!(state_mark("queued"), "◐");
        assert_eq!(state_mark("delivered"), "→");
        assert_eq!(state_mark("replied"), "✓");
        assert_eq!(state_mark("failed"), "✗");
        assert_eq!(state_mark("weird"), "?");
        let mail = vec![
            env("replied", Some("the answer"), 100),
            env("queued", None, 500),
        ];
        let lines = inbox_lines_ref(&sorted_newest_first(&mail), 550);
        assert!(
            lines[0].starts_with("◐ local · review · 0s ·"),
            "newest first: {lines:?}"
        );
        assert!(lines[1].starts_with("✓ local · review"), "older second");
        assert!(lines[1].contains("the answer"), "the reply is the preview");
    }

    /// P3: the operator-visible ROW format, pinned — the mark, the host,
    /// the topic, the age, and the preview (the reply wins over the
    /// payload; multi-line flattens; long previews truncate).
    #[test]
    fn inbox_row_format_is_pinned() {
        let replied = env("replied", Some("INBOXPROOF"), now_ms() - 5_000);
        let row = inbox_line(&replied, now_ms());
        assert!(row.starts_with("✓ local · review · 5s · "), "shape: {row}");
        assert!(
            row.contains("INBOXPROOF"),
            "the reply is the preview: {row}"
        );
        // A queued envelope previews the payload (nothing to show otherwise).
        let queued = env("queued", None, now_ms() - 65_000);
        let row = inbox_line(&queued, now_ms());
        assert!(row.starts_with("◐ local · review · "), "age in m: {row}");
        assert!(
            row.contains("take another look"),
            "the payload previews: {row}"
        );
        // A multi-line reply flattens (a row is one line — never two).
        let multiline = env("replied", Some("line one\nline two\nline three"), now_ms());
        let row = inbox_line(&multiline, now_ms());
        assert_eq!(row.matches('\n').count(), 0, "flattened: {row}");
        assert!(row.contains("line one line two"), "spaces join: {row}");
    }

    /// The row says the WHY on a stuck letter (the 742 contract's last
    /// surface, waves 968/970 behind it): a queued letter whose host
    /// refuses previews the delivery word, a delivered letter whose host
    /// holds the answer previews the silence word — `2h silent` must not
    /// render as `just sent`. The reply still wins; a clean letter keeps
    /// the payload head.
    #[test]
    fn inbox_row_says_the_why_on_a_stuck_letter() {
        let mut stuck = env("queued", None, now_ms() - 65_000);
        stuck.delivery_note =
            Some("delivery retry: 057b6cd4: autonomous mode is not enabled".into());
        let row = inbox_line(&stuck, now_ms());
        assert!(
            row.contains("delivery retry: 057b6cd4"),
            "the delivery why is the preview (clipped to the cell): {row}"
        );
        assert!(
            !row.contains("take another look"),
            "the payload head steps aside: {row}"
        );
        let mut quiet = env("delivered", None, now_ms() - 5_000);
        quiet.delivery_note =
            Some("the answer did not come from local: probe timed out — still waiting".into());
        let row = inbox_line(&quiet, now_ms());
        assert!(
            row.contains("the answer did not come from local"),
            "the silence is the preview (clipped to the cell): {row}"
        );
        // Empty note — no why, the payload previews (the fresh world).
        let mut blank = env("queued", None, now_ms());
        blank.delivery_note = Some("  ".into());
        let row = inbox_line(&blank, now_ms());
        assert!(
            row.contains("take another look"),
            "a blank why is no why: {row}"
        );
    }

    #[test]
    fn inbox_filter_matches_host_topic_and_reply() {
        let mail = vec![
            env("replied", Some("the INBOXPROOF answer"), 100),
            env("queued", None, 200),
        ];
        // empty query = everything; host/topic/reply all match.
        assert_eq!(inbox_filtered(&mail, "").len(), 2);
        assert_eq!(inbox_filtered(&mail, "local").len(), 2);
        assert_eq!(inbox_filtered(&mail, "review").len(), 2);
        assert_eq!(inbox_filtered(&mail, "inboxproof").len(), 1, "reply text");
        assert_eq!(
            inbox_filtered(&mail, "queued").len(),
            0,
            "queued env has no reply; the query misses its fields"
        );
        assert_eq!(inbox_filtered(&mail, "zzz").len(), 0);
    }

    // --- the inbox filter is a REAL editor (wave 795, the 792/793/794
    // --- class): routing pins through the REAL handler --------------------

    #[test]
    fn s_from_the_inbox_opens_the_send_form_typing_still_feeds_the_filter() {
        // The 838 live find: the footer advertised `s send` since 773 and
        // the key was dead — the send form only opened from the board. Not
        // typing, `s` opens the form prefilled with the selected envelope's
        // host; while typing, `s` still feeds the filter (the 794 family).
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        ui.modal = Some(Modal::Inbox {
            mail: vec![env("queued", None, 100)],
            cursor: 0,
            query: crate::text_editor::TextEditor::default(),
            typing: false,
        });
        feed_key(&mut ui, &plain(KeyCode::Char('s')));
        match &ui.modal {
            Some(Modal::SendForm { to, field, .. }) => {
                assert_eq!(to.as_str(), "local", "prefilled with the envelope's host");
                assert_eq!(*field, 0, "the caret starts on the to row");
            }
            other => panic!("the send form opens, got {other:?}"),
        }
        // While typing, `s` is a filter character — the form must NOT open.
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        ui.modal = Some(Modal::Inbox {
            mail: vec![env("queued", None, 200)],
            cursor: 0,
            query: crate::text_editor::TextEditor::default(),
            typing: false,
        });
        feed_key(&mut ui, &plain(KeyCode::Char('/'))); // typing on
        feed_key(&mut ui, &plain(KeyCode::Char('s')));
        match &ui.modal {
            Some(Modal::Inbox { query, typing, .. }) => {
                assert_eq!(query.as_str(), "s", "the filter ate the letter");
                assert!(*typing, "still typing");
            }
            other => panic!("the inbox stays while typing, got {other:?}"),
        }
    }

    #[test]
    fn submit_from_the_inbox_armed_form_returns_the_reader_to_their_row() {
        // The #39 mirror of the 838 arm: the form opened from the inbox
        // carries the reader's place; a successful submit returns the
        // INBOX at that row with the filter riding along (the envelope
        // detail's esc contract, submit-side). From the board the form
        // still lands on the view — the key_close family pins that side.
        // The mail truth is the STORE (the 963 rule on the read side):
        // the seeds ride the store's own arc.
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let id_a = crate::ui::direct_mode_tests::seed_letter(
            &ui,
            "local",
            "review",
            "take another look",
            None,
        );
        ui.store
            .set_envelope_delivered(&id_a, "task-seed-a")
            .expect("delivered");
        // The newer letter (position 0); the reader's id_a stays pinned.
        crate::ui::direct_mode_tests::seed_letter(
            &ui,
            "local",
            "review",
            "take another look",
            None,
        );
        let mail = store_mail(ui.store.envelopes(), &[]);
        ui.modal = Some(Modal::Inbox {
            mail,
            cursor: 1, // id_a, the reader's envelope (newest first)
            query: crate::text_editor::TextEditor::new("review", true),
            typing: false,
        });
        feed_key(&mut ui, &plain(KeyCode::Char('s')));
        let Some(Modal::SendForm { inbox_return, .. }) = &ui.modal else {
            panic!("the form is open, got {:?}", ui.modal);
        };
        let back = inbox_return.as_ref().expect("the reader's place rides");
        assert_eq!(
            (back.row, back.query.as_str()),
            (1, "review"),
            "the form carries the reader's place"
        );
        assert_eq!(
            back.id.as_deref(),
            Some(id_a.as_str()),
            "the place rides as identity — the reader's envelope, not a bare row"
        );
        // Fill the letter and submit through the REAL dispatch: the to
        // is prefilled, Tab skips the topic, the payload is typed, Enter
        // sends (form3: Tab cycles, chars feed the focused field).
        let board = ui.board.blocking_read().clone();
        for code in [
            KeyCode::Tab,
            KeyCode::Tab,
            KeyCode::Char('h'),
            KeyCode::Char('i'),
            KeyCode::Enter,
        ] {
            crate::ui::handle_key(&mut ui, &board, plain(code)).unwrap();
        }
        match &ui.modal {
            Some(Modal::Inbox {
                mail,
                cursor,
                query,
                ..
            }) => {
                // The cursor's currency is the FILTERED view (the keys and
                // the render both walk `inbox_filtered`); the modal's mail
                // is the whole store truth — the submitted letter (topic
                // "msg") rides on top without matching the filter.
                let visible = inbox_filtered(mail, query.as_str());
                assert_eq!(*cursor, 1, "the reader is back on their row");
                assert_eq!(visible[*cursor].id, id_a, "the cursor names THEIR envelope");
                assert_eq!(query.as_str(), "review", "the filter rides along");
                assert!(
                    mail.iter().any(|e| e.topic == "msg"),
                    "the letter just submitted is in the inbox (the store's truth)"
                );
            }
            other => panic!("the submit returns the inbox, got {other:?}"),
        }
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("message → local")),
            "the send spoke its verdict: {:?}",
            ui.toasts
        );
    }

    #[test]
    fn esc_from_the_inbox_armed_form_returns_the_reader_to_their_row() {
        // The same contract on the cancel side: esc backs out of the
        // form INTO the reading surface that armed it — the row and the
        // filter ride along (from the board, esc still lands on the
        // view: the key_close family constructs the form with no place).
        // The door reads the STORE truth (the 963 rule on the read side).
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let id_a = crate::ui::direct_mode_tests::seed_letter(
            &ui,
            "local",
            "review",
            "take another look",
            None,
        );
        // The newer letter (position 0); the reader's id_a stays pinned.
        crate::ui::direct_mode_tests::seed_letter(
            &ui,
            "local",
            "review",
            "take another look",
            None,
        );
        let mail = store_mail(ui.store.envelopes(), &[]);
        ui.modal = Some(Modal::Inbox {
            mail,
            cursor: 1, // id_a, the reader's envelope (newest first)
            query: crate::text_editor::TextEditor::new("review", true),
            typing: false,
        });
        feed_key(&mut ui, &plain(KeyCode::Char('s')));
        assert!(matches!(ui.modal, Some(Modal::SendForm { .. })));
        let board = ui.board.blocking_read().clone();
        crate::ui::handle_key(&mut ui, &board, plain(KeyCode::Esc)).unwrap();
        match &ui.modal {
            Some(Modal::Inbox {
                mail,
                cursor,
                query,
                typing,
                ..
            }) => {
                assert_eq!(*cursor, 1, "back on the reader's row");
                assert_eq!(mail[*cursor].id, id_a, "the cursor names THEIR envelope");
                assert_eq!(query.as_str(), "review", "the filter rides along");
                assert!(!*typing, "the filter is applied, not typing");
            }
            other => panic!("esc returns the inbox, got {other:?}"),
        }
    }

    /// The 960 wave — the return doors ride the ENVELOPE, not the row
    /// number: a letter that lands while the form is open shifts every
    /// row (newest first puts it on top), so the saved row names a
    /// DIFFERENT envelope at return time. The id resolves through the
    /// shift; the pre-fix world locked the wrong envelope in (the live
    /// refresh then kept that wrong identity — the 639 contract broken
    /// on the door).
    #[test]
    fn a_letter_landing_under_the_form_does_not_steal_the_readers_row() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let id_a = crate::ui::direct_mode_tests::seed_letter(
            &ui,
            "local",
            "review",
            "take another look",
            None,
        );
        // The newer letter (position 0); the reader's id_a stays pinned.
        crate::ui::direct_mode_tests::seed_letter(
            &ui,
            "local",
            "review",
            "take another look",
            None,
        );
        let mail = store_mail(ui.store.envelopes(), &[]);
        ui.modal = Some(Modal::Inbox {
            mail,
            cursor: 1, // id_a, the reader's envelope (newest first)
            query: crate::text_editor::TextEditor::new("review", true),
            typing: false,
        });
        feed_key(&mut ui, &plain(KeyCode::Char('s')));
        assert!(matches!(ui.modal, Some(Modal::SendForm { .. })));
        // Mid-form, a NEWER matching letter lands — in the STORE (the
        // real world's path): on return the reader's envelope sits at
        // position 2, not 1.
        crate::ui::direct_mode_tests::seed_letter(&ui, "local", "review", "the newcomer", None);
        let board = ui.board.blocking_read().clone();
        crate::ui::handle_key(&mut ui, &board, plain(KeyCode::Esc)).unwrap();
        match &ui.modal {
            Some(Modal::Inbox { mail, cursor, .. }) => {
                assert_eq!(mail.len(), 3, "the mail re-derived from the store");
                assert_eq!(*cursor, 2, "the reader is back on THEIR envelope");
                assert_eq!(
                    mail[*cursor].id, id_a,
                    "the cursor names the envelope the reader came from"
                );
            }
            other => panic!("esc returns the inbox, got {other:?}"),
        }
    }

    /// The submit-side twin: the drift must not survive a send either —
    /// the verdict toast, the queued letter, and the reader's envelope
    /// at its NEW position, not the stale row.
    #[test]
    fn a_letter_landing_under_the_form_does_not_steal_the_submits_return() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let id_a = crate::ui::direct_mode_tests::seed_letter(
            &ui,
            "local",
            "review",
            "take another look",
            None,
        );
        // The newer letter (position 0); the reader's id_a stays pinned.
        crate::ui::direct_mode_tests::seed_letter(
            &ui,
            "local",
            "review",
            "take another look",
            None,
        );
        let mail = store_mail(ui.store.envelopes(), &[]);
        ui.modal = Some(Modal::Inbox {
            mail,
            cursor: 1, // id_a, the reader's envelope (newest first)
            query: crate::text_editor::TextEditor::new("review", true),
            typing: false,
        });
        feed_key(&mut ui, &plain(KeyCode::Char('s')));
        // Mid-form, a NEWER matching letter lands in the STORE.
        crate::ui::direct_mode_tests::seed_letter(&ui, "local", "review", "the newcomer", None);
        let board = ui.board.blocking_read().clone();
        for code in [
            KeyCode::Tab,
            KeyCode::Tab,
            KeyCode::Char('h'),
            KeyCode::Char('i'),
            KeyCode::Enter,
        ] {
            crate::ui::handle_key(&mut ui, &board, plain(code)).unwrap();
        }
        match &ui.modal {
            Some(Modal::Inbox { mail, cursor, .. }) => {
                // The same currency rule: the reader's envelope under the
                // FILTERED view; the "msg" letter rides unfiltered.
                let visible = inbox_filtered(mail, "review");
                assert_eq!(*cursor, 2, "the reader is back on THEIR envelope");
                assert_eq!(visible[*cursor].id, id_a);
            }
            other => panic!("the submit returns the inbox, got {other:?}"),
        }
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("message → local")),
            "the send spoke its verdict"
        );
    }

    /// The detail's esc door: the same identity — the envelope the
    /// operator READ decides the landing row, even when the inbox moved
    /// under the open detail (a reply/letter lands mid-read all the
    /// time; the saved row would name the newcomer).
    #[test]
    fn esc_from_the_envelope_detail_lands_on_the_read_envelope_not_the_stale_row() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        // Three letters in the STORE, the read one (id_a) oldest — the
        // detail was opened when it sat at row 1.
        let id_a = crate::ui::direct_mode_tests::seed_letter(
            &ui,
            "local",
            "review",
            "take another look",
            None,
        );
        ui.store
            .set_envelope_delivered(&id_a, "task-seed-a")
            .expect("delivered");
        // Two newer letters (positions 0 and 1); the read one lands last.
        crate::ui::direct_mode_tests::seed_letter(
            &ui,
            "local",
            "review",
            "take another look",
            None,
        );
        crate::ui::direct_mode_tests::seed_letter(
            &ui,
            "local",
            "review",
            "take another look",
            None,
        );
        let read = store_mail(ui.store.envelopes(), &[])
            .into_iter()
            .find(|e| e.id == id_a)
            .expect("the read envelope is in the store");
        ui.modal = Some(Modal::EnvelopeDetail {
            env: read,
            scroll: 0,
            hx: 0,
            row: 1,
            query: crate::text_editor::TextEditor::new("review", true),
        });
        let board = ui.board.blocking_read().clone();
        crate::ui::handle_key(&mut ui, &board, plain(KeyCode::Esc)).unwrap();
        match &ui.modal {
            Some(Modal::Inbox { mail, cursor, .. }) => {
                assert_eq!(mail.len(), 3, "the store's truth");
                assert_eq!(*cursor, 2, "the read envelope's NEW position");
                assert_eq!(mail[*cursor].id, id_a);
            }
            other => panic!("esc returns the inbox, got {other:?}"),
        }
    }

    /// The pure resolver: the id decides, the saved row is the fallback
    /// for an envelope gone from the view (withdrawn elsewhere) —
    /// clamped the way `refresh` clamps.
    #[test]
    fn the_return_cursor_rides_the_envelope_id_and_falls_back_to_the_row() {
        let list = vec![env("queued", None, 300), env("delivered", None, 100)];
        let back_for = |row: usize, id: Option<&str>| crate::inbox::InboxReturn {
            row,
            id: id.map(str::to_string),
            query: crate::text_editor::TextEditor::default(),
        };
        // Found: the envelope's position, however far the row drifted.
        assert_eq!(
            crate::inbox::cursor_for_return(&list, &back_for(0, Some("e-100"))),
            1,
            "the id wins over the stale row"
        );
        // Gone: the saved row, clamped to the view.
        assert_eq!(
            crate::inbox::cursor_for_return(&list, &back_for(1, Some("e-gone"))),
            1,
            "the fallback row"
        );
        assert_eq!(
            crate::inbox::cursor_for_return(&list, &back_for(9, Some("e-gone"))),
            1,
            "an off-list fallback clamps"
        );
        assert_eq!(
            crate::inbox::cursor_for_return(&list, &back_for(9, None)),
            1,
            "no id — the row fallback, clamped"
        );
        assert_eq!(
            crate::inbox::cursor_for_return(&[], &back_for(3, Some("e-100"))),
            0,
            "an empty view never puts the cursor off-list"
        );
    }

    #[test]
    fn paste_inside_the_inbox_armed_form_keeps_the_return_address() {
        // The paste re-puts the form field by field (paste.rs): the
        // reader's place must ride that rebuild — a paste mid-letter
        // must not strand the submit/esc tails on the board.
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        ui.modal = Some(Modal::SendForm {
            field: 2,
            to: crate::text_editor::TextEditor::new("local", true),
            topic: crate::text_editor::TextEditor::default(),
            payload: crate::text_editor::TextEditor::default(),
            inbox_return: Some(crate::inbox::InboxReturn {
                row: 1,
                id: Some("e-100".into()),
                query: crate::text_editor::TextEditor::new("review", true),
            }),
        });
        crate::paste::paste_text(&mut ui, "line one\nline two").unwrap();
        match &ui.modal {
            Some(Modal::SendForm {
                payload,
                inbox_return,
                ..
            }) => {
                assert_eq!(payload.as_str(), "line one\nline two");
                assert_eq!(
                    inbox_return.as_ref().map(|b| b.row),
                    Some(1),
                    "the paste does not drop the return address"
                );
            }
            other => panic!("the form survives the paste, got {other:?}"),
        }
    }

    /// The 961 live frame: `x` on a queued letter spoke the honest
    /// verdict ("withdrawn — the delivery stops") and the NEXT board
    /// publish stacked a loud `mail → … FAILED` right above it — the
    /// console recasting its own recall as an unheard failure. The
    /// quiet set (`locally_failed_mail`, held until the board's row
    /// agrees) keeps that transition silent — and it survives the
    /// STALE-READ WINDOW: between the press and the engine's tick the
    /// board still says `queued`, the dedup map follows the board (a
    /// failed→queued rewind), so only the set — not any map seed —
    /// keeps the recall quiet. A failure the console only WATCHED
    /// stays loud — the audit contract holds.
    #[test]
    fn the_queued_withdraw_keeps_the_lifecycle_quiet_no_ghost_failed_toast() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let queued = ui
            .store
            .queue_envelope("nosuchhost", "ghostq", "sits queued forever", "me")
            .unwrap();
        assert_eq!(queued.state, "queued");
        // First sight: the letter enters the seen map silently (the
        // boot-quiet contract — no toast for what predates the frame).
        let (_, seen) = crate::notify::envelope_transitions(
            &ui.seen_env,
            std::slice::from_ref(&queued),
            &[],
            true,
        );
        ui.seen_env = seen;
        // The operator withdraws it through the REAL press (the modal's
        // list carries a clone; `queued` stays for the stale-window leg).
        ui.modal = Some(Modal::Inbox {
            mail: vec![queued.clone()],
            cursor: 0,
            query: crate::text_editor::TextEditor::default(),
            typing: false,
        });
        feed_key(&mut ui, &plain(KeyCode::Char('x')));
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("withdrawn — the delivery stops")),
            "the verdict spoke: {:?}",
            ui.toasts
        );
        assert_eq!(
            ui.locally_failed_mail.len(),
            1,
            "the quiet set holds the withdrawn id"
        );
        let id = ui
            .store
            .envelopes()
            .unwrap()
            .iter()
            .find(|e| e.state == "failed")
            .map(|e| e.id.clone())
            .expect("the withdrawn row is failed in the store");
        // THE STALE WINDOW: a console iteration reads the board before
        // the engine's tick landed — still `queued`. No toast, and the
        // map's rewind must not matter (the set decides, not the map).
        let (events, seen) = crate::notify::envelope_transitions(
            &ui.seen_env,
            std::slice::from_ref(&queued),
            &ui.locally_failed_mail,
            false,
        );
        ui.seen_env = seen;
        assert!(
            events.is_empty(),
            "a stale queued read is silent: {events:?}"
        );
        // The tick lands: the board carries the withdraw's failed. The
        // ghost must NOT speak.
        let mut failed = env("failed", None, 100);
        failed.id = id.clone();
        let failed_board = failed.clone();
        let (events, seen) = crate::notify::envelope_transitions(
            &ui.seen_env,
            std::slice::from_ref(&failed),
            &ui.locally_failed_mail,
            false,
        );
        ui.seen_env = seen;
        assert!(
            events.is_empty(),
            "our own recall is not a failure: {events:?}"
        );
        // The board's row agrees: refresh spends the quiet id (the
        // modal's live refresh — wave 743's own mechanism).
        let mut mail = vec![failed.clone()];
        let mut cursor = 0usize;
        refresh(
            &mut mail,
            &mut cursor,
            "",
            &[failed],
            std::slice::from_ref(&failed_board),
            &mut ui.locally_failed_mail,
        );
        assert!(
            ui.locally_failed_mail.is_empty(),
            "the board agreed — spent"
        );
        // Silence from then on is the map's own work: the failed state
        // is the truth both sides share, quiet set or not.
        let mut failed_now = env("failed", None, 100);
        failed_now.id = id;
        let (events, _) = crate::notify::envelope_transitions(
            &ui.seen_env,
            std::slice::from_ref(&failed_now),
            &[],
            false,
        );
        assert!(events.is_empty(), "no re-tell after the set is spent");
        // The honest audit lives: a letter the console only WATCHED
        // (delivered, then failed — no withdraw) still toasts loudly.
        ui.seen_env.insert("e-watched".into(), "delivered".into());
        let mut real = env("failed", None, 200);
        real.id = "e-watched".into();
        let (events, _) = crate::notify::envelope_transitions(
            &ui.seen_env,
            std::slice::from_ref(&real),
            &ui.locally_failed_mail,
            false,
        );
        assert_eq!(events.len(), 1, "a failure we did not cause stays loud");
        assert!(events[0].1, "and loud means the error style");
    }

    /// THE STALE-WINDOW RACE (the live 1319 find, byte-proofed on the
    /// stand): the STORE flips at the press, the BOARD flips on the
    /// engine tick — and render's refresh runs BETWEEN them, every
    /// frame. Keying the quiet-set drop on the store-merged mail spent
    /// the id one frame after the press, so the board's queued → failed
    /// catch-up a tick later read as NEWS: the ghost `mail → … FAILED`
    /// toast AND the out-of-band pulse rang on the operator's own
    /// withdraw (the 961 ghost the branch comments claim is covered).
    /// The drop keys on the BOARD now: refresh in the stale window
    /// holds the id, the diff consumes the transition silently, and
    /// only the board-agreed frame spends it.
    #[test]
    fn refresh_in_the_stale_window_holds_the_quiet_id_until_the_board_agrees() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let queued = ui
            .store
            .queue_envelope("nosuchhost", "race1319", "withdraw me", "me")
            .unwrap();
        // First sight seeds silently (boot history is not news).
        let (_, seen) = crate::notify::envelope_transitions(
            &ui.seen_env,
            std::slice::from_ref(&queued),
            &[],
            true,
        );
        ui.seen_env = seen;
        // The press: the store flipped, the quiet set holds, the board
        // has NOT caught up (the tick is still in flight).
        ui.store
            .set_envelope_failed(&queued.id, drover_core::envelope::WITHDRAWN_BY_OPERATOR)
            .unwrap();
        ui.locally_failed_mail = vec![queued.id.clone()];
        // The BOARD still says queued (the stale window); the store
        // truth is failed — the merged mail the render feeds refresh.
        let mut board_view = queued.clone();
        let mut store_view = queued.clone();
        board_view.state = "queued".into();
        store_view.state = "failed".into();
        let mut mail = vec![board_view.clone()];
        let mut cursor = 0usize;
        let live = crate::inbox::store_mail(Ok(vec![store_view.clone()]), &[board_view.clone()]);
        refresh(
            &mut mail,
            &mut cursor,
            "",
            &live,
            std::slice::from_ref(&board_view),
            &mut ui.locally_failed_mail,
        );
        assert_eq!(
            ui.locally_failed_mail.len(),
            1,
            "the stale window holds the id — the store flip alone spends nothing"
        );
        assert_eq!(
            mail[0].state, "failed",
            "the verdict still shows at once (the store truth paints the row)"
        );
        // The engine tick lands: the board publishes queued → failed.
        // note_envelopes runs BEFORE this frame's refresh in the loop —
        // the quiet set must still hold: no ghost, no pulse.
        let (events, seen) = crate::notify::envelope_transitions(
            &ui.seen_env,
            std::slice::from_ref(&store_view),
            &ui.locally_failed_mail,
            false,
        );
        ui.seen_env = seen;
        assert!(
            events.is_empty(),
            "our own withdraw is not news, even caught up late: {events:?}"
        );
        // Now the board-agreed frame: refresh spends the id.
        let board_failed = store_view.clone();
        let live = crate::inbox::store_mail(
            Ok(vec![store_view.clone()]),
            std::slice::from_ref(&board_failed),
        );
        refresh(
            &mut mail,
            &mut cursor,
            "",
            &live,
            std::slice::from_ref(&board_failed),
            &mut ui.locally_failed_mail,
        );
        assert!(
            ui.locally_failed_mail.is_empty(),
            "the board agreed — spent"
        );
    }

    /// The delivered-branch twin: `x` on a delivered letter (the cancel
    /// detaches, 745) joins the same quiet set — the board's delivered
    /// → failed transition is the withdraw catching up; the cancel's
    /// OWN verdict rides the drain.
    #[test]
    fn the_delivered_withdraw_keeps_the_lifecycle_quiet_too() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let queued = ui
            .store
            .queue_envelope("local", "withdr", "withdraw me", "me")
            .unwrap();
        // The delivered verdict is REAL (the store row carries it — the
        // delivery wrote it, the board mirrors; the 963 press reads the
        // store's truth).
        ui.store
            .set_envelope_delivered(&queued.id, "task-961")
            .unwrap();
        let mut delivered = queued.clone();
        delivered.state = "delivered".into();
        delivered.task_id = Some("task-961".into());
        let (_, seen) = crate::notify::envelope_transitions(
            &ui.seen_env,
            std::slice::from_ref(&delivered),
            &[],
            false,
        );
        ui.seen_env = seen;
        ui.modal = Some(Modal::Inbox {
            mail: vec![delivered],
            cursor: 0,
            query: crate::text_editor::TextEditor::default(),
            typing: false,
        });
        feed_key(&mut ui, &plain(KeyCode::Char('x')));
        assert!(
            !ui.locally_failed_mail.is_empty(),
            "the quiet set holds the withdrawn id"
        );
        let mut failed = queued;
        failed.state = "failed".into();
        let (events, _) = crate::notify::envelope_transitions(
            &ui.seen_env,
            std::slice::from_ref(&failed),
            &ui.locally_failed_mail,
            false,
        );
        assert!(
            events.is_empty(),
            "the delivered withdraw is not a loud failure either: {events:?}"
        );
    }

    /// The stop hand lives where the read happens (the 963 rule's third
    /// verb — the resend refusal's words said "x withdraws it first" to a
    /// reader whose `x` was dead): `x` inside the envelope detail runs
    /// the ONE withdraw arm. A queued letter stops with a verdict, the
    /// quiet set joins at the press (the 961 ghost guard — shared, not
    /// re-spelled), and the DETAIL STANDS: the reader watches the stop
    /// land on the letter they read (the tail re-put carries the modal).
    #[test]
    fn the_detail_reader_stops_a_queued_letter_where_it_is_read() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let queued = ui
            .store
            .queue_envelope("nosuchhost979", "reader979", "stops in the detail", "me")
            .unwrap();
        // First sight is silent (the boot-quiet contract).
        let (_, seen) = crate::notify::envelope_transitions(
            &ui.seen_env,
            std::slice::from_ref(&queued),
            &[],
            true,
        );
        ui.seen_env = seen;
        ui.modal = Some(Modal::EnvelopeDetail {
            env: queued.clone(),
            scroll: 0,
            hx: 0,
            row: 0,
            query: crate::text_editor::TextEditor::default(),
        });
        let board = ui.board.blocking_read().clone();
        crate::ui::handle_key(&mut ui, &board, plain(KeyCode::Char('x'))).unwrap();
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("withdrawn — the delivery stops")),
            "the verdict spoke in the detail: {:?}",
            ui.toasts
        );
        assert_eq!(
            ui.store.envelopes().unwrap()[0].state,
            "failed",
            "the store row carries the withdraw"
        );
        assert_eq!(
            ui.locally_failed_mail.len(),
            1,
            "the quiet set joins at the press — the board's catch-up must not speak"
        );
        assert!(
            matches!(ui.modal, Some(Modal::EnvelopeDetail { .. })),
            "the reader keeps reading: the detail stands after the stop"
        );
    }

    /// The reading place's FOURTH verb (y yanks, x stops, R repeats —
    /// 980's `s` writes): `s` inside the envelope detail composes a NEW
    /// letter to the same host, prefilled like the list's `s` (the 838
    /// shape: to rides, topic/payload empty, typed-over replaces), and
    /// the reader's place rides in the return (the 960 identity — the
    /// row, the envelope's id and the filter).
    #[test]
    fn the_detail_reader_composes_where_it_reads() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let letter = ui
            .store
            .queue_envelope("nosuchhost981", "compose981", "read me, then write", "me")
            .unwrap();
        ui.modal = Some(Modal::EnvelopeDetail {
            env: letter.clone(),
            scroll: 3,
            hx: 1,
            row: 0,
            query: crate::text_editor::TextEditor::new("compose", true),
        });
        let board = ui.board.blocking_read().clone();
        crate::ui::handle_key(&mut ui, &board, plain(KeyCode::Char('s'))).unwrap();
        match &ui.modal {
            Some(Modal::SendForm {
                field,
                to,
                topic,
                payload,
                inbox_return,
            }) => {
                assert_eq!(*field, 0, "the caret starts on the to row");
                assert_eq!(to.as_str(), "nosuchhost981", "the letter's host prefills");
                assert!(
                    topic.as_str().is_empty() && payload.as_str().is_empty(),
                    "a FRESH letter"
                );
                let back = inbox_return.as_ref().expect("the reader's place rides");
                assert_eq!(
                    (back.row, back.id.as_deref(), back.query.as_str()),
                    (0, Some(letter.id.as_str()), "compose"),
                    "the place rides as identity (the 960 contract)"
                );
            }
            other => panic!("the form opens, got {other:?}"),
        }
        // Esc backs out of the form INTO the inbox at the reader's
        // envelope (the doors' contract; the reading surface the form
        // armed hands back the list the reader came from).
        let board = ui.board.blocking_read().clone();
        crate::ui::handle_key(&mut ui, &board, plain(KeyCode::Esc)).unwrap();
        match &ui.modal {
            Some(Modal::Inbox {
                mail,
                cursor,
                query,
                ..
            }) => {
                let visible = inbox_filtered(mail, "compose");
                assert_eq!(visible[*cursor].id, letter.id, "back on THEIR envelope");
                assert_eq!(query.as_str(), "compose", "the filter rides along");
            }
            other => panic!("esc returns the inbox, got {other:?}"),
        }
    }

    /// The submit twin: writing from the detail returns the reader to
    /// THEIR envelope — and the letter just submitted is in the inbox
    /// (the store truth, the 980 wave) riding on top of the list.
    #[test]
    fn the_detail_armed_submit_returns_the_reader_to_their_envelope() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let letter = ui
            .store
            .queue_envelope("local", "compose981", "read me, then write", "me")
            .unwrap();
        ui.modal = Some(Modal::EnvelopeDetail {
            env: letter.clone(),
            scroll: 0,
            hx: 0,
            row: 0,
            query: crate::text_editor::TextEditor::new("compose", true),
        });
        let board = ui.board.blocking_read().clone();
        crate::ui::handle_key(&mut ui, &board, plain(KeyCode::Char('s'))).unwrap();
        assert!(matches!(ui.modal, Some(Modal::SendForm { .. })));
        // Fill the letter and submit through the REAL dispatch (the to
        // is prefilled; Tab skips the topic; the payload is typed).
        for code in [
            KeyCode::Tab,
            KeyCode::Tab,
            KeyCode::Char('h'),
            KeyCode::Char('i'),
            KeyCode::Enter,
        ] {
            crate::ui::handle_key(&mut ui, &board, plain(code)).unwrap();
        }
        match &ui.modal {
            Some(Modal::Inbox {
                mail,
                cursor,
                query,
                ..
            }) => {
                // The cursor's currency is the FILTERED view (the 980
                // lesson): the just-submitted letter (topic "msg") rides
                // the store truth on top of the list without matching.
                let visible = inbox_filtered(mail, "compose");
                assert_eq!(visible[*cursor].id, letter.id, "back on THEIR envelope");
                assert_eq!(query.as_str(), "compose", "the filter rides along");
                assert!(
                    mail.iter().any(|e| e.topic == "msg"),
                    "the letter just submitted is in the inbox"
                );
            }
            other => panic!("the submit returns the inbox, got {other:?}"),
        }
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("message → local")),
            "the send spoke its verdict: {:?}",
            ui.toasts
        );
    }

    /// The refusals keep the reader reading (the 884 rule — the hand
    /// stops at the first verdict): `x` on a REPLIED letter speaks the
    /// shared arm's honest words, the store's verdict stands untouched,
    /// and the detail stays open — the reader never loses their place to
    /// a refusal (the same contract R's refusals keep).
    #[test]
    fn the_detail_refusals_keep_the_reader_reading() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let letter = ui
            .store
            .queue_envelope("local", "read979", "already answered", "me")
            .unwrap();
        // The reply's own rule: only a DELIVERED letter takes a reply.
        ui.store
            .set_envelope_delivered(&letter.id, "task-979")
            .unwrap();
        ui.store
            .set_envelope_replied(&letter.id, "the answer rode home")
            .unwrap();
        let mut replied = letter.clone();
        replied.state = "replied".into();
        replied.reply = Some("the answer rode home".into());
        ui.modal = Some(Modal::EnvelopeDetail {
            env: replied,
            scroll: 0,
            hx: 0,
            row: 0,
            query: crate::text_editor::TextEditor::default(),
        });
        let board = ui.board.blocking_read().clone();
        crate::ui::handle_key(&mut ui, &board, plain(KeyCode::Char('x'))).unwrap();
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("already answered — nothing to withdraw")),
            "the refusal spoke: {:?}",
            ui.toasts
        );
        assert_eq!(
            ui.store.envelopes().unwrap()[0].state,
            "replied",
            "the verdict stands — no lying ✗ over a ✓"
        );
        assert!(
            ui.locally_failed_mail.is_empty(),
            "a refused withdraw never joins the quiet set"
        );
        assert!(
            matches!(ui.modal, Some(Modal::EnvelopeDetail { .. })),
            "the refusal keeps the reading place"
        );
    }

    /// The 963 root pin: the press reads the STORE's verdict, not the
    /// board's 5-s snapshot. A letter delivered while the operator looked
    /// at a `◐ queued` row took the OLD queued branch: the delivered row
    /// was overwritten to failed and the TaskCancel was SKIPPED — the
    /// task kept running while the row claimed "withdrawn — the delivery
    /// stops" (the 744 honesty class, queued twin). Now the delivered
    /// store row routes the press to the CANCEL branch: the words name
    /// the store's real task id (from the drain — the detach's verdict).
    #[test]
    fn the_stale_queued_snapshot_defers_to_a_delivered_store_row() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let stored = ui
            .store
            .queue_envelope("local", "race963", "delivered under a stale row", "me")
            .unwrap();
        ui.store
            .set_envelope_delivered(&stored.id, "task-race-963")
            .unwrap();
        // The DISPLAY row is the stale snapshot: queued, task_id None —
        // exactly what the board shows before its publish catches up.
        let mut stale = stored.clone();
        stale.state = "queued".into();
        stale.task_id = None;
        ui.modal = Some(Modal::Inbox {
            mail: vec![stale],
            cursor: 0,
            query: crate::text_editor::TextEditor::default(),
            typing: false,
        });
        feed_key(&mut ui, &plain(KeyCode::Char('x')));
        assert!(
            !ui.toasts
                .iter()
                .any(|t| t.text().contains("the delivery stops")),
            "the queued branch did NOT run on a delivered letter: {:?}",
            ui.toasts
        );
        // The cancel DETACHES: the verdict speaks from the drain and
        // names the store's task id8 (the 811 currency) — proof the
        // cancel went out for the store's task, not the snapshot's None.
        ui.drain_until_toast("withdrawn — task");
        assert!(
            ui.toasts.iter().any(|t| t.text().contains("task task-rac")),
            "the delivered branch cancelled the store's task: {:?}",
            ui.toasts.iter().map(|t| t.text()).collect::<Vec<_>>()
        );
        let row = ui
            .store
            .envelopes()
            .unwrap()
            .into_iter()
            .find(|e| e.id == stored.id)
            .expect("the row");
        assert_eq!(row.state, "failed", "the delivered withdraw flips the row");
    }

    /// An ANSWERED letter refuses: the arc completed, the task is over,
    /// and a withdraw here would erase the ✓ into a lying ✗ (the old
    /// code overwrote replied→failed from a stale snapshot). The reply
    /// text survives untouched.
    #[test]
    fn the_press_refuses_an_answered_letter() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let stored = ui
            .store
            .queue_envelope("local", "answered963", "already answered", "me")
            .unwrap();
        // The border (964): the seed walks the real arc — the answer took
        // a DELIVERED letter.
        ui.store
            .set_envelope_delivered(&stored.id, "task-answered")
            .unwrap();
        ui.store
            .set_envelope_replied(&stored.id, "the answer rode home")
            .unwrap();
        // The stalest display: the board still shows ◐ queued.
        let mut stale = stored.clone();
        stale.state = "queued".into();
        stale.reply = None;
        ui.modal = Some(Modal::Inbox {
            mail: vec![stale],
            cursor: 0,
            query: crate::text_editor::TextEditor::default(),
            typing: false,
        });
        feed_key(&mut ui, &plain(KeyCode::Char('x')));
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("already answered — nothing to withdraw")),
            "the answered letter refuses honestly: {:?}",
            ui.toasts.iter().map(|t| t.text()).collect::<Vec<_>>()
        );
        let row = ui
            .store
            .envelopes()
            .unwrap()
            .into_iter()
            .find(|e| e.id == stored.id)
            .expect("the row");
        assert_eq!(row.state, "replied", "the ✓ stands");
        assert_eq!(
            row.reply.as_deref(),
            Some("the answer rode home"),
            "the answer text survives"
        );
        assert!(
            ui.locally_failed_mail.is_empty(),
            "a refusal joins no quiet set"
        );
    }

    /// A SPENT verdict refuses: the letter is already failed (a withdraw
    /// or a real failure) — the operator's hand stops at the first
    /// verdict (the 884 rule on the envelope carrier).
    #[test]
    fn the_press_refuses_a_spent_verdict() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let stored = ui
            .store
            .queue_envelope("local", "spent963", "already failed", "me")
            .unwrap();
        ui.store
            .set_envelope_failed(&stored.id, "delivery broke")
            .unwrap();
        let mut stale = stored.clone();
        stale.state = "queued".into(); // the stalest display
        ui.modal = Some(Modal::Inbox {
            mail: vec![stale],
            cursor: 0,
            query: crate::text_editor::TextEditor::default(),
            typing: false,
        });
        feed_key(&mut ui, &plain(KeyCode::Char('x')));
        assert!(
            ui.toasts.iter().any(|t| t
                .text()
                .contains("already withdrawn or failed — the verdict stands")),
            "a spent verdict refuses honestly: {:?}",
            ui.toasts.iter().map(|t| t.text()).collect::<Vec<_>>()
        );
        let row = ui
            .store
            .envelopes()
            .unwrap()
            .into_iter()
            .find(|e| e.id == stored.id)
            .expect("the row");
        assert_eq!(row.state, "failed", "the verdict was not rewritten");
        assert!(
            ui.locally_failed_mail.is_empty(),
            "a refusal joins no quiet set"
        );
    }

    /// A row gone from the store refuses: the press writes nothing about
    /// a letter the store does not know (the confirm's gone-arm wording
    /// family — the verdict words for a missing row).
    #[test]
    fn the_press_refuses_a_letter_gone_from_the_store() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let mut ghost = env("queued", None, 100);
        ghost.id = "never-stored".into();
        ui.modal = Some(Modal::Inbox {
            mail: vec![ghost],
            cursor: 0,
            query: crate::text_editor::TextEditor::default(),
            typing: false,
        });
        feed_key(&mut ui, &plain(KeyCode::Char('x')));
        assert!(
            ui.toasts.iter().any(|t| t
                .text()
                .contains("gone from the store — nothing to withdraw")),
            "a missing row refuses honestly: {:?}",
            ui.toasts.iter().map(|t| t.text()).collect::<Vec<_>>()
        );
        assert!(
            ui.locally_failed_mail.is_empty(),
            "a refusal joins no quiet set"
        );
    }

    // --- R (resend): the spent letter's hand (wave 972) --------------------

    #[test]
    fn r_resends_a_spent_letter_whole() {
        // A failed letter re-opens the form prefilled with the SAME
        // to/topic/payload — rows and all (the payload is a letter; the
        // new_verbatim prefill must not fold it). A fresh envelope, the
        // old verdict untouched.
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        ui.store
            .queue_envelope("local", "review", "line one\nline two", "me")
            .unwrap();
        let id = ui.store.envelopes().unwrap()[0].id.clone();
        ui.store
            .set_envelope_failed(&id, "delivery refused: quota out")
            .unwrap();
        let mail = ui.store.envelopes().unwrap();
        ui.modal = Some(Modal::Inbox {
            mail,
            cursor: 0,
            query: crate::text_editor::TextEditor::default(),
            typing: false,
        });
        feed_key(&mut ui, &plain(KeyCode::Char('R')));
        match &ui.modal {
            Some(Modal::SendForm {
                to,
                topic,
                payload,
                inbox_return,
                ..
            }) => {
                assert_eq!(to.as_str(), "local", "the to rides");
                assert_eq!(topic.as_str(), "review", "the topic rides");
                assert_eq!(
                    payload.as_str(),
                    "line one\nline two",
                    "the payload rides WHOLE — the rows survive the prefill"
                );
                let back = inbox_return.as_ref().expect("the reader's place rides");
                assert_eq!((back.row, back.id.as_deref()), (0, Some(id.as_str())));
            }
            other => panic!("the form opens prefilled, got {other:?}"),
        }
        // The store's verdict is untouched: no second failed row, no
        // phantom write — R arms a form, it does not judge the letter.
        assert_eq!(ui.store.envelopes().unwrap().len(), 1);
    }

    #[test]
    fn r_refuses_a_letter_still_in_flight_and_reads_the_store_truth() {
        // The 963 rule on the new verb: the branch reads the STORE row.
        // (a) a live queued letter refuses (a resend would double-deliver);
        // (b) a STALE FAILED snapshot over a queued store row refuses too —
        // the snapshot is a display, the store is the hand's truth;
        // (c) the mirror: a stale QUEUED snapshot over a failed store row
        // ARMS — the verdict that exists lets the hand through.
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        ui.store
            .queue_envelope("local", "review", "in flight", "me")
            .unwrap();
        let id = ui.store.envelopes().unwrap()[0].id.clone();
        let mut stale_failed = ui.store.envelopes().unwrap().remove(0);
        stale_failed.state = "failed".into();
        ui.modal = Some(Modal::Inbox {
            mail: vec![stale_failed],
            cursor: 0,
            query: crate::text_editor::TextEditor::default(),
            typing: false,
        });
        feed_key(&mut ui, &plain(KeyCode::Char('R')));
        assert!(
            matches!(ui.modal, Some(Modal::Inbox { .. })),
            "the stale ✗ row does not arm a duplicate letter"
        );
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("still in flight")),
            "the refusal speaks: {:?}",
            ui.toasts
        );

        // (c) the mirror stale: the store's failed verdict arms through a
        // stale queued-looking snapshot.
        ui.store
            .set_envelope_failed(&id, "withdrawn by operator")
            .unwrap();
        let mut stale_queued = ui.store.envelopes().unwrap().remove(0);
        stale_queued.state = "queued".into();
        let mut ui2 = ui;
        ui2.modal = Some(Modal::Inbox {
            mail: vec![stale_queued],
            cursor: 0,
            query: crate::text_editor::TextEditor::default(),
            typing: false,
        });
        feed_key(&mut ui2, &plain(KeyCode::Char('R')));
        assert!(
            matches!(ui2.modal, Some(Modal::SendForm { .. })),
            "the store's spent verdict lets the hand through"
        );
    }

    #[test]
    fn r_from_the_detail_arms_and_esc_returns_the_reader_to_their_row() {
        // The verb lives on the detail too (the why is read there); the
        // return rides the id — the inbox is the family's home, the
        // reader lands on THEIR row with the filter intact.
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        ui.store
            .queue_envelope("local", "review", "read me, then resend", "me")
            .unwrap();
        let id = ui.store.envelopes().unwrap()[0].id.clone();
        ui.store
            .set_envelope_failed(&id, "the host is gone")
            .unwrap();
        let mail = ui.store.envelopes().unwrap();
        let env = mail[0].clone();
        ui.board.blocking_write().envelopes = mail;
        ui.modal = Some(Modal::EnvelopeDetail {
            env,
            scroll: 0,
            hx: 0,
            row: 0,
            query: crate::text_editor::TextEditor::new("review", true),
        });
        let board = ui.board.blocking_read().clone();
        crate::ui::handle_key(&mut ui, &board, plain(KeyCode::Char('R'))).unwrap();
        assert!(matches!(ui.modal, Some(Modal::SendForm { .. })));
        let board = ui.board.blocking_read().clone();
        crate::ui::handle_key(&mut ui, &board, plain(KeyCode::Esc)).unwrap();
        match &ui.modal {
            Some(Modal::Inbox { cursor, query, .. }) => {
                assert_eq!(*cursor, 0, "the reader is back on their row");
                assert_eq!(query.as_str(), "review", "the filter rides along");
            }
            other => panic!("esc returns the inbox, got {other:?}"),
        }
    }

    #[test]
    fn r_on_a_gone_letter_refuses() {
        // A snapshot whose letter left the store: nothing to resend.
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        ui.modal = Some(Modal::Inbox {
            mail: vec![env("failed", None, 100)],
            cursor: 0,
            query: crate::text_editor::TextEditor::default(),
            typing: false,
        });
        feed_key(&mut ui, &plain(KeyCode::Char('R')));
        assert!(matches!(ui.modal, Some(Modal::Inbox { .. })));
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("gone from the store")),
            "the refusal is honest: {:?}",
            ui.toasts
        );
    }

    /// Drive one key the way the dispatcher does: take the modal apart,
    /// call `modal_key`, let it put the modal back. The board is the
    /// default roster — these pins are about the mail, not the door's
    /// address (the door's pins live in `ui/mail_screen_tests.rs`, on a
    /// real roster).
    fn feed_key(ui: &mut Ui, key: &KeyEvent) {
        if let Some(Modal::Inbox {
            mail,
            cursor,
            query,
            typing,
        }) = ui.modal.take()
        {
            crate::inbox::modal_key(ui, &Board::default(), mail, cursor, query, typing, key)
                .unwrap();
        } else {
            panic!("the inbox must stay open for the editor pins");
        }
    }

    use crossterm::event::KeyModifiers;

    fn plain(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn the_inbox_filter_edits_mid_line_at_the_caret() {
        // The old push/pop line had no caret: ← was inert while typing, so
        // "fix one letter" meant "retype the query". Now the caret moves
        // and the insert lands AT it; ctrl-chords kill mid-line.
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        ui.modal = Some(Modal::Inbox {
            mail: vec![
                env("replied", Some("INBOXPROOF"), 100),
                env("queued", None, 200),
            ],
            cursor: 0,
            query: crate::text_editor::TextEditor::default(),
            typing: false,
        });
        for k in [
            plain(KeyCode::Char('/')),
            plain(KeyCode::Char('i')),
            plain(KeyCode::Char('n')),
            plain(KeyCode::Char('s')),
        ] {
            feed_key(&mut ui, &k);
        }
        feed_key(&mut ui, &plain(KeyCode::Left)); // the caret, not a no-op
        feed_key(&mut ui, &plain(KeyCode::Char('x'))); // lands AT the caret
        match &ui.modal {
            Some(Modal::Inbox { query, typing, .. }) => {
                assert_eq!(query.as_str(), "inxs", "the insert landed at the caret");
                assert!(*typing, "still typing");
            }
            other => panic!("the inbox stays, got {other:?}"),
        }
        // ctrl+u from the caret kills start→caret, the tail survives
        // (emacs semantics — the 794 lesson: the first instinct was wrong,
        // the semantics are right). Caret sits after 'x'; step one back.
        feed_key(&mut ui, &plain(KeyCode::Left));
        feed_key(
            &mut ui,
            &KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL),
        );
        match &ui.modal {
            Some(Modal::Inbox { query, .. }) => {
                assert_eq!(query.as_str(), "xs", "start→caret is dead, the tail lives");
            }
            other => panic!("the inbox stays, got {other:?}"),
        }
    }

    #[test]
    fn row_verbs_speak_when_their_row_is_missing() {
        // The 841 rule, modal edition: `⏎` opens the detail, `y` yanks, `x`
        // withdraws — and on an empty inbox (or a filter matching nothing)
        // each used to swallow. The inbox STAYS OPEN (the 793 contract: the
        // dispatcher took the modal, so a silent early return would close
        // it invisibly) and the words teach the situation's affordance: an
        // empty inbox teaches `s` (which opens the form even from an empty
        // list), a hiding filter names the filter.
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        ui.modal = Some(Modal::Inbox {
            mail: Vec::new(),
            cursor: 0,
            query: crate::text_editor::TextEditor::default(),
            typing: false,
        });
        for (verb, k) in [
            ("⏎", plain(KeyCode::Enter)),
            ("y", plain(KeyCode::Char('y'))),
            ("x", plain(KeyCode::Char('x'))),
        ] {
            feed_key(&mut ui, &k);
            assert!(
                ui.toasts
                    .iter()
                    .any(|t| t.text().contains("no envelopes — s sends one")),
                "{verb} on an empty inbox speaks the situation's words: {:?}",
                ui.toasts
            );
            assert!(
                matches!(ui.modal, Some(Modal::Inbox { .. })),
                "{verb} keeps the inbox open (the 793 contract)"
            );
        }
        // The filter hides every envelope: the words name the filter.
        ui.modal = Some(Modal::Inbox {
            mail: vec![env("queued", None, 100)],
            cursor: 0,
            query: crate::text_editor::TextEditor::default(),
            typing: false,
        });
        for k in [plain(KeyCode::Char('/')), plain(KeyCode::Char('z'))] {
            feed_key(&mut ui, &k);
        }
        feed_key(&mut ui, &plain(KeyCode::Enter)); // applied: `z` matches nothing
        feed_key(&mut ui, &plain(KeyCode::Char('y')));
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("no envelopes match the filter")),
            "y on a filter-hidden list names the filter: {:?}",
            ui.toasts
        );
        assert!(matches!(ui.modal, Some(Modal::Inbox { .. })));
    }

    #[test]
    fn verb_letters_feed_the_filter_while_typing() {
        // The guard family (726/794): while the inbox filter is typing,
        // y/x are TEXT, not verbs — nothing is yanked, nothing withdrawn.
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        ui.modal = Some(Modal::Inbox {
            mail: vec![env("replied", Some("INBOXPROOF"), 100)],
            cursor: 0,
            query: crate::text_editor::TextEditor::default(),
            typing: true,
        });
        feed_key(&mut ui, &plain(KeyCode::Char('y')));
        feed_key(&mut ui, &plain(KeyCode::Char('x')));
        match &ui.modal {
            Some(Modal::Inbox { query, typing, .. }) => {
                assert_eq!(query.as_str(), "yx", "both letters feed the filter");
                assert!(*typing, "still typing");
            }
            other => panic!("the inbox stays, got {other:?}"),
        }
        let spoken: Vec<String> = ui.toasts.iter().map(|t| t.text().to_string()).collect();
        assert!(
            spoken
                .iter()
                .all(|t| !t.contains("copied") && !t.contains("withdrawn")),
            "no verb fired while typing: {spoken:?}"
        );
    }

    // --- the open DETAIL follows the board (wave 797, the list's 639
    // --- rule reaches the reading surface) ---------------------------------

    #[test]
    fn the_open_detail_follows_the_board_while_it_lives() {
        // The reply lands while you read: the detail must show it without
        // esc+reopen (the old open-time snapshot kept "no reply yet"
        // forever — the reply you opened the detail FOR stayed invisible).
        let mut open = env("delivered", None, 100);
        let replied = env("replied", Some("THE FRESH REPLY"), 100);
        crate::inbox::refresh_detail(&mut open, &[replied]);
        assert_eq!(
            open.reply.as_deref(),
            Some("THE FRESH REPLY"),
            "the reply landed in the open detail"
        );
        assert_eq!(open.state, "replied", "the mark flips too");
    }

    #[test]
    fn a_gone_envelope_keeps_the_last_known_snapshot() {
        // Withdrawn elsewhere while you read: the detail stays (a reading
        // surface never closes itself — the invisible-close class), and a
        // DIFFERENT envelope on the board never leaks into this one
        // (identity by id, not by place).
        let mut open = env("delivered", None, 100);
        crate::inbox::refresh_detail(&mut open, &[]);
        assert_eq!(open.state, "delivered", "the snapshot stays when gone");
        let other = env("failed", None, 500);
        crate::inbox::refresh_detail(&mut open, &[other]);
        assert_eq!(open.state, "delivered", "identity by id");
        assert_eq!(open.id, "e-100");
    }

    #[test]
    fn yankable_prefers_the_reply_then_the_payload() {
        // The reply is the thing you paste — it wins.
        let replied = env("replied", Some("INBOXPROOF"), 100);
        assert_eq!(yankable(&replied).as_deref(), Some("INBOXPROOF"));
        // No reply: the payload is still useful text.
        let delivered = env("delivered", None, 200);
        assert_eq!(yankable(&delivered).as_deref(), Some("take another look"));
        // Both empty: nothing (an empty OSC52 would CLEAR the clipboard).
        let mut blank = env("queued", None, 300);
        blank.payload = String::new();
        assert_eq!(yankable(&blank), None);
    }

    /// The copy exit strips its own (wave 1124): every READING surface
    /// shows clean words — the store borders strip host text at write,
    /// the row preview and the detail render strip again — so the yank,
    /// the LAST border (the exit to other apps), strips too. Otherwise a
    /// piped `--color` payload (the operator's verbatim bytes by design)
    /// renders clean and pastes ANSI garbage while the toast counts the
    /// invisible bytes — the 153/154 class on the mail's copy exit.
    #[test]
    fn the_yank_speaks_what_the_surfaces_show_never_the_store_bytes() {
        // A colored reply (host text that reached an older border-less
        // store): the paste carries what the detail shows.
        let mut ansi_reply = env("replied", None, 100);
        ansi_reply.reply = Some("\u{1b}[31mred answer\u{1b}[0m".into());
        assert_eq!(yankable(&ansi_reply).as_deref(), Some("red answer"));
        // The payload twin: the operator's piped colored tool output.
        let mut ansi_payload = env("delivered", None, 200);
        ansi_payload.payload = "git log --oneline \u{1b}[33mHEAD\u{1b}[0m -1".into();
        assert_eq!(
            yankable(&ansi_payload).as_deref(),
            Some("git log --oneline HEAD -1"),
            "what the reader saw is what the paste carries"
        );
        // The visible count the toast speaks is this text's count.
        assert_eq!(
            yankable(&ansi_payload).map(|t| t.chars().count()),
            Some("git log --oneline HEAD -1".chars().count()),
        );
        // Clean words ride verbatim (the strip is lossless for humans).
        let plain = env("replied", Some("plain answer"), 300);
        assert_eq!(yankable(&plain).as_deref(), Some("plain answer"));
    }

    #[test]
    fn detail_carries_every_field_and_the_reply() {
        let e = env("replied", Some("INBOXPROOF"), 1000);
        let d = inbox_detail(&e);
        assert!(d.contains(&"to     local".to_string()));
        assert!(d.contains(&"from   drover-kkk".to_string()));
        assert!(d.iter().any(|l| l.contains("answered")));
        assert!(d.contains(&"── payload ──".to_string()));
        assert!(d.contains(&"take another look".to_string()));
        assert!(d.contains(&"── reply ──".to_string()));
        assert!(d.contains(&"INBOXPROOF".to_string()));
        // No reply yet: honest, not blank.
        let pending = inbox_detail(&env("delivered", None, 1000));
        assert!(pending.contains(&"(no reply yet)".to_string()));
    }

    /// The withdraw toast's short task id used to byte-slice
    /// (`&task[..8.min(len)]`), which panics on a multi-byte id the moment
    /// byte 8 lands mid-char — the renderer-must-not-panic class BACKLOG
    /// #22 hunts. Guarded through the REAL handler (`modal_key` with `x`),
    /// not a copy of the slice.
    #[test]
    fn withdrawing_a_delivered_envelope_with_a_multibyte_task_id_does_not_panic() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        // One ASCII byte shifts the following 2-byte chars onto odd
        // offsets: byte 8 is mid-char, the old slice panicked in the toast.
        let task = "-идентификатор".to_string();
        assert!(!task.is_char_boundary(8));
        // The STORE row carries the delivered verdict and the task id (the
        // 963 press reads the store's truth — a display-only row refuses as
        // gone; the id8 slice lives on the cancel path's real words).
        let seed = env("queued", None, 500);
        let stored = ui
            .store
            .queue_envelope(&seed.to_agent, &seed.topic, &seed.payload, &seed.from)
            .expect("queued");
        ui.store.set_envelope_delivered(&stored.id, &task).unwrap();
        let mut e = env("delivered", None, 500);
        e.id = stored.id.clone();
        e.task_id = Some(task.clone());
        let mail = vec![e];
        ui.modal = Some(Modal::Inbox {
            mail,
            cursor: 0,
            query: crate::text_editor::TextEditor::default(),
            typing: false,
        });
        let key = KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE);
        if let Some(Modal::Inbox { mail, .. }) = ui.modal.take() {
            modal_key(
                &mut ui,
                &Board::default(),
                mail,
                0,
                crate::text_editor::TextEditor::default(),
                false,
                &key,
            )
            .unwrap();
        }
        // The cancel DETACHES (wave 745): the flip is immediate, the
        // outcome words speak from the drain.
        ui.drain_until_toast("cancelled");
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("-идентиф") && t.text().contains("cancelled")),
            "the toast carries the first 8 CHARS of the id: {:?}",
            ui.toasts.iter().map(|t| t.text()).collect::<Vec<_>>()
        );
        match ui.modal {
            Some(Modal::Inbox { mail, .. }) => {
                assert_eq!(mail[0].state, "failed", "the row flips to ✗ in place");
            }
            other => panic!("the inbox stays open, got {other:?}"),
        }
    }
}

#[cfg(test)]
mod reading_family_tests {
    //! The envelope detail joined the READING FAMILY (the wave-19/862
    //! contract): window by logical lines, slice the wide ones at ←/→, no
    //! re-wrap, the title names the place only where it acts. The old
    //! render handed a pre-windowed list to a wrapping Paragraph — wrapped
    //! logical lines ate display rows, so at the max scroll the tail of
    //! the letter (usually the reply) sat below the fold, unreachable.

    use super::*;
    use ratatui::layout::Rect;

    fn frame_string(w: u16, h: u16, draw: impl FnOnce(&mut ratatui::Frame, Rect)) -> String {
        let backend = ratatui::backend::TestBackend::new(w, h);
        let mut term = ratatui::Terminal::new(backend).unwrap();
        term.draw(|f| draw(f, Rect::new(0, 0, w, h))).unwrap();
        let buf = term.backend().buffer();
        (0..h)
            .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// A letter whose tail cannot fit unwrapped: sixteen short payload
    /// lines plus one wide line (unique head, filler, unique tail), reply
    /// at the end — the thing the reader opened the letter for.
    fn long_letter() -> Envelope {
        let mut payload = String::new();
        for i in 1..=16 {
            payload.push_str(&format!("строка-{i:02}\n"));
        }
        payload.push_str("ГОЛОВА-НЕ-ВИДНА");
        payload.push_str(&"n".repeat(180));
        payload.push_str("ХВОСТ-СТРОКИ-ЗДЕСЬ");
        Envelope {
            id: "e-long".into(),
            to_agent: "local".into(),
            topic: "w865".into(),
            payload,
            from: "drover-kkk".into(),
            state: "delivered".into(),
            task_id: None,
            reply: Some("хвост-письма-виден".into()),
            created_at: 0,
            delivered_at: None,
            delivery_note: None,
        }
    }

    // --- the title (the 773 rule — a hint only where it acts) -------------

    #[test]
    fn envelope_title_names_the_place_only_where_it_acts() {
        let mut e = long_letter();
        e.payload = "p".into();
        e.reply = None;
        // A fitting letter keeps the quiet line: no scroll words, no x0+ —
        // a `1/9` on a fitting page is a lie about needing to scroll.
        let t = envelope_title(&e, false, false, 0, 9, 0, 92);
        assert!(!t.contains("scroll"), "fits: the title stays quiet: {t}");
        assert!(!t.contains("x0+"), "fits: no slice words: {t}");
        assert!(
            t.contains("y yank · o screen · esc inbox"),
            "the verbs stay, the door sells before the way out: {t}"
        );
        assert!(
            t.contains("R resend · y yank"),
            "the resend verb is advertised where it acts (the 773 rule): {t}"
        );
        assert!(
            t.contains("x withdraw · R resend"),
            "the stop hand is advertised where it acts (the 773 rule): {t}"
        );
        assert!(
            t.contains("s send · x withdraw"),
            "the compose verb is advertised where it acts (the 773 rule): {t}"
        );
        assert!(
            t.contains("drover-kkk → local · w865"),
            "identity first: {t}"
        );
        // Vertical overflow names the position; horizontal names the
        // window (`x0+` = at the head, more to the right).
        let t = envelope_title(&e, true, false, 4, 18, 0, 92);
        assert!(t.contains("↑↓ scroll 5/18"), "{t}");
        assert!(!t.contains("x0+"), "no horizontal words without a cut: {t}");
        let t = envelope_title(&e, false, true, 0, 5, 0, 92);
        assert!(t.contains("x0+"), "{t}");
        assert!(
            !t.contains("scroll"),
            "no vertical words without overflow: {t}"
        );
        let t = envelope_title(&e, true, true, 0, 18, 5, 92);
        assert!(t.contains("↑↓ scroll 1/18"), "{t}");
        assert!(t.contains("x5+"), "{t}");
    }

    // --- the vertical window: the tail is reachable at the max scroll -----

    #[test]
    fn the_letter_reads_whole_where_wrap_hid_the_tail() {
        let e = long_letter();
        let total = inbox_detail(&e).len();
        // 60×16: inner 14 rows. G leaves usize::MAX — the render clamps.
        let mut scroll = usize::MAX;
        let mut hx = 0usize;
        let s = frame_string(60, 16, |f, a| {
            render_envelope_detail(f, a, &e, &mut scroll, &mut hx);
        });
        assert!(
            s.contains("хвост-письма-виден"),
            "the reply tail is IN FRAME at the max scroll: {s}"
        );
        assert!(
            s.contains("ГОЛОВА-НЕ-ВИДНА"),
            "the wide line's head row renders (sliced, one row): {s}"
        );
        // The title names the place (the window is real): 26 logical
        // lines over 14 rows → max scroll 12, the window sits at 13/26.
        assert_eq!(total, 26, "the letter's logical height");
        assert!(s.contains("↑↓ scroll 13/26"), "the title names it: {s}");
    }

    #[test]
    fn a_fitting_letter_keeps_the_title_quiet_and_shows_the_reply() {
        let mut e = long_letter();
        e.payload = "say pong".into();
        let mut scroll = 0usize;
        let mut hx = 0usize;
        let s = frame_string(60, 16, |f, a| {
            render_envelope_detail(f, a, &e, &mut scroll, &mut hx);
        });
        assert!(s.contains("хвост-письма-виден"), "the reply renders: {s}");
        assert!(
            !s.contains("↑↓ scroll"),
            "fits: the title stays quiet (no scroll lie): {s}"
        );
    }

    // --- the horizontal slice: the wide line reads whole -------------------

    #[test]
    fn the_slice_moves_the_line_and_names_itself() {
        let e = long_letter();
        // Wide frame: the title must fit whole so the slice word is
        // visible (the narrow frame clips the trailing verbs — the 741
        // priority — and would hide the word this pin reads).
        let mut scroll = 0usize;
        let mut hx = 5usize;
        let s = frame_string(150, 44, |f, a| {
            render_envelope_detail(f, a, &e, &mut scroll, &mut hx);
        });
        assert!(s.contains("x5+"), "the title names the window: {s}");
        assert!(
            !s.contains("ГОЛОВА-НЕ"),
            "the head is sliced off (char-safe, cyrillic): {s}"
        );
        // Clamp to the last full screen: the line's TAIL comes into frame.
        let mut hx = usize::MAX;
        let s = frame_string(150, 44, |f, a| {
            render_envelope_detail(f, a, &e, &mut scroll, &mut hx);
        });
        assert!(
            s.contains("ХВОСТ-СТРОКИ-ЗДЕСЬ"),
            "the wide line's tail is reachable: {s}"
        );
    }

    /// The wave-871 column discipline, the live repro as fixture: the
    /// letter of w871 carried 88 CJK chars + an ASCII marker — 100 chars
    /// (≤ the viewport's char count) painting 188 columns. The char-counted
    /// overflow check called it a fit: the title stayed quiet, the clamp
    /// pinned hx at 0 and three → presses were dead — the marker was
    /// unreachable FOREVER. The column measure names the cut and the clamp
    /// reaches the tail.
    #[test]
    fn a_wide_glyph_line_names_the_cut_and_the_clamp_reaches_its_tail() {
        let mut e = long_letter();
        e.payload = format!("{}TAIL-marker", "中文测试".repeat(22));
        // At the head: the title names the horizontal cut (x0+ — more to
        // the right); the marker is out of frame (the paint clips at the
        // popup edge — a cut nobody was warned about, pre-fix).
        let mut scroll = 0usize;
        let mut hx = 0usize;
        let s = frame_string(150, 44, |f, a| {
            render_envelope_detail(f, a, &e, &mut scroll, &mut hx);
        });
        assert!(
            s.contains("x0+"),
            "188 columns in a 148-cell popup: the title names the cut: {s}"
        );
        assert!(
            !s.contains("TAIL-marker"),
            "the marker is beyond the popup edge at the head: {s}"
        );
        // At the max offset the render clamps to: the marker IN FRAME.
        let mut hx = usize::MAX;
        let s = frame_string(150, 44, |f, a| {
            render_envelope_detail(f, a, &e, &mut scroll, &mut hx);
        });
        assert!(
            s.contains("TAIL-marker"),
            "the wide-glyph tail is reachable at the clamped max: {s}"
        );
        assert!(
            s.contains("x40+"),
            "the title names the reached window: {s}"
        );
    }

    // --- the inline preview in the LIST is bounded and honest --------------

    #[test]
    fn the_inline_preview_caps_and_names_the_open_verb() {
        let e = long_letter();
        let mail = vec![e];
        let q = crate::text_editor::TextEditor::default();
        let s = frame_string(60, 16, |f, a| {
            render_inbox(f, a, &mail, 0, &q, false);
        });
        assert!(
            s.contains("… ⏎ reads the whole letter"),
            "the preview names the verb that reads the rest: {s}"
        );
        assert!(
            s.contains("◐") || s.contains("→") || s.contains("✓"),
            "the row itself stays in frame: {s}"
        );
    }
}
