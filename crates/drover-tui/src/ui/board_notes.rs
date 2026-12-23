//! The board's changes speak (0.12 slice 3): workflow transitions and inbox
//! envelopes become toasts — a run that needs you is never missed while you
//! are in another view.

use super::*;

impl Ui {
    /// Turn workflow state transitions into toasts — a run that needs you or
    /// ends must not go unnoticed because you were in another view.
    pub(super) fn note_changes(&mut self, b: &Board) {
        let now: std::collections::HashMap<String, String> = b
            .workflows
            .iter()
            .map(|w| (w.id.clone(), w.state.clone()))
            .collect();

        // P1.3: terminal notification (OSC 9 / BEL) on the transition INTO
        // needs_human — once per transition; the pure edge detection lives
        // in core now (one detector, two fronts — the app notifies too).
        let cur_views: Vec<drover_core::needs_you::WfSnapshot> = b
            .workflows
            .iter()
            .map(|w| drover_core::needs_you::WfSnapshot {
                id: &w.id,
                name: &w.name,
                state: &w.state,
            })
            .collect();
        let edges =
            drover_core::needs_you::needs_you_transitions(self.notif_prev.as_ref(), &cur_views);
        for n in &edges {
            // The pulse speaks the toast's sentence (the 978 share: one
            // builder, every mouth — the pointer rides the longest-lived
            // channel too; the 975 law the needs-you bell now keeps).
            emit_terminal_notification(
                self.notify_mode,
                self.term_caps,
                &format!(
                    "drover: {}",
                    drover_core::needs_you::needs_you_words(&n.name)
                ),
            );
        }
        self.notif_prev = Some(now.clone());

        if !self.wf_boot_seeded {
            // First snapshot: seed. History is not news. The flag, not
            // `seen_wf.is_empty()`, decides (the 983 law, the mail's
            // twin): a console that booted into an EMPTY room must not
            // re-seed forever — its first live arrival is news, judged
            // by the seed truth table below, not swallowed as boot
            // history (found live, wave 1188: the arm's row never
            // toasted because the empty map kept routing it here).
            self.wf_boot_seeded = true;
            self.seen_wf = now;
            return;
        }
        let mut events: Vec<(String, bool)> = Vec::new();
        for w in &b.workflows {
            let Some(prev) = self.seen_wf.get(&w.id) else {
                // New to us. Usually that is just an arm (no news), but two
                // shapes of "new" are news:
                // - a workflow ALREADY parked on a human between two
                //   snapshots is news — say it (the hand is required);
                // - a workflow that armed and DIED before the board ever
                //   saw it alive (arm → fired → refused → failed inside
                //   one tick) used to seed silently too — but the loop
                //   broke while the operator was elsewhere, which is the
                //   break family's own law (the 973 grammar: the toast
                //   fades, the pulse reaches them; R re-arm is the hand).
                //   The 1118 sweep found the hole, the owner's queue
                //   carries it as #57. done/cancelled stay silent:
                //   forward progress, or a verdict a human already spoke.
                if w.is_needs_human() {
                    events.push((drover_core::needs_you::needs_you_words(&w.name), true));
                } else if let Some(WfState::Ended { ending }) = w.state_of() {
                    if ending.is_break() {
                        let words = format!(
                            "{} ended: {} (armed and died before the board saw it)",
                            w.name,
                            ending.as_str()
                        );
                        events.push((words.clone(), true));
                        // The same mouth the seen-transition break rings:
                        // the pulse is the out-of-band carrier of "the
                        // loop broke while you were elsewhere" — here the
                        // operator may have never had the row on screen
                        // at all (a CLI/script arm and a same-tick death).
                        emit_terminal_notification(
                            self.notify_mode,
                            self.term_caps,
                            &format!("drover: {words}"),
                        );
                    }
                }
                continue;
            };
            if *prev == w.state {
                continue;
            }
            if w.is_needs_human() {
                events.push((drover_core::needs_you::needs_you_words(&w.name), true));
            } else if let Some(state) = w.state_of() {
                match state {
                    WfState::Ended { ending } => {
                        // The operator's OWN cancel catching up (the 962
                        // quiet set, the envelope's 961 rule): the verdict
                        // spoke at the press (`cancelled {name}`), the
                        // board's arrival of that same verdict is not news
                        // — no RED re-announcement. The machine's word
                        // decides the ending (the 1359 law's reader half):
                        // an exact-byte compare missed a machine-legal
                        // spelling and resurrected the ghost the press
                        // already buried. A cancel the console only
                        // watched (a CLI twin's store write) is not in the
                        // set and stays loud.
                        if ending == drover_core::workflow::Ending::Cancelled
                            && self.locally_cancelled_wf.contains(&w.id)
                        {
                            continue;
                        }
                        // The toast's colour follows the core's own
                        // verdict: `no-op` is a calm end (`is_success`),
                        // not a failure wearing red (the 153/154 display
                        // honesty).
                        let ok = ending.is_success();
                        // The signpost rides the words ONLY where a hand
                        // exists (the needs-you toast's grammar): a break
                        // says "[2] then R to re-arm" — the bell and the
                        // desktop notification carry the verb too, so the
                        // words survive the toast's 5 s life. Done/no-op/
                        // cancelled have no hand → no arrow (one meaning
                        // per signal: the signpost names a hand).
                        let words = if ending.is_break() {
                            format!(
                                "{} ended: {} — [2] then R to re-arm",
                                w.name,
                                ending.as_str()
                            )
                        } else {
                            format!("{} ended: {}", w.name, ending.as_str())
                        };
                        events.push((words.clone(), !ok));
                        // The break rings the bell (the 973 family's
                        // fourth carrier): failed/exhausted/blocked/
                        // stalled mean the loop broke while the operator
                        // was elsewhere — the toast fades, the pulse
                        // reaches them in the other window, and the hand
                        // (R re-arm) exists. Forward progress (done) and
                        // verdicts a human already spoke (cancelled)
                        // stay in-band — one meaning per signal: the
                        // pulse says "the hand is required". The seed
                        // above never reaches this arm (history is not
                        // news), so this is once per transition.
                        if ending.is_break() {
                            emit_terminal_notification(
                                self.notify_mode,
                                self.term_caps,
                                &format!("drover: {words}"),
                            );
                        }
                    }
                    WfState::Verifying => {
                        events.push((format!("{} fired → verifying", w.name), false));
                    }
                    _ => {}
                }
            }
        }
        // Spend the quieted ids the board has CONFIRMED (or whose row is
        // gone) — after the loop consumed the transition, so the caught-up
        // frame is quieted BY THE SET first. A stale frame (the row still
        // `fired`/`running` between the press and the tick) must NOT spend:
        // the set, not the map, is what survives the staleness window (the
        // 961 lesson). After the spend, a re-ending (the engine's own
        // newest-wins race: `ended:cancelled` → `ended:done`) speaks again
        // — the audit lives past the set.
        self.locally_cancelled_wf.retain(|id| {
            b.workflows.iter().any(|w| {
                &w.id == id
                    && !matches!(
                        w.state_of(),
                        Some(drover_core::workflow::WfState::Ended {
                            ending: drover_core::workflow::Ending::Cancelled,
                        })
                    )
            })
        });
        for (text, err) in events {
            toast(self, text, err);
        }
        self.seen_wf = now;
    }

    /// The mail lifecycle (queued → delivered → replied | failed) toasts
    /// once per transition — the FAILED one is loud (audit: envelope
    /// failures were silent; the operator's message could vanish unheard)
    /// — EXCEPT the transitions the operator caused themselves: a
    /// withdrawn letter's `failed` is the withdraw catching up, its
    /// verdict already spoke at the press (the 961 ghost).
    pub(super) fn note_envelopes(&mut self, b: &Board) {
        let first_snapshot = !self.mail_boot_seeded;
        let (events, seen) = crate::notify::envelope_transitions(
            &self.seen_env,
            &b.envelopes,
            // The quiet set: transitions the operator's own withdraw
            // caused (the 961 wiring pin guards this pass-through —
            // dropping it resurrects the ghost FAILED toast).
            &self.locally_failed_mail,
            first_snapshot,
        );
        self.mail_boot_seeded = true;
        self.seen_env = seen;
        for (text, err) in events {
            // The mail's LOUD transition is out-of-band news too: a FAILED
            // letter means the loop broke while the operator was elsewhere
            // (the answer they waited for is dead) and needs the hand —
            // R resend (wave 972) is its verb. Same family as NEEDS YOU
            // and the pane's death pulse; delivered/replied stay in-band
            // toasts (forward progress — one meaning per signal: the
            // out-of-band pulse says "the hand is required"). The quiet
            // set filters BEFORE this arm: the operator's own withdraw
            // never rings the bell (the 961 ghost rides the same event
            // list, so no event = no toast AND no pulse).
            if err {
                emit_terminal_notification(
                    self.notify_mode,
                    self.term_caps,
                    &format!("drover: {text}"),
                );
            }
            toast(self, text, err);
        }
    }
}
